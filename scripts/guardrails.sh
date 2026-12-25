#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MAX_LINES=800
SKIP_TLA=0
SKIP_CARGO=0
RUN_VISIO=0
VISIO_OUT=""
RUN_DRAWIO=0
DRAWIO_OUT=""
RUN_PARITY=0
PARITY_OUT=""

while (( $# > 0 )); do
    case "$1" in
        --skip-tla) SKIP_TLA=1 ;;
        --skip-cargo) SKIP_CARGO=1 ;;
        --visio) RUN_VISIO=1 ;;
        --visio-out)
            shift
            if (( $# == 0 )); then
                echo "Missing directory argument for --visio-out" >&2
                exit 2
            fi
            VISIO_OUT="$1"
            RUN_VISIO=1
            ;;
        --drawio) RUN_DRAWIO=1 ;;
        --drawio-out)
            shift
            if (( $# == 0 )); then
                echo "Missing directory argument for --drawio-out" >&2
                exit 2
            fi
            DRAWIO_OUT="$1"
            RUN_DRAWIO=1
            ;;
        --parity)
            RUN_PARITY=1
            RUN_VISIO=1
            RUN_DRAWIO=1
            ;;
        --parity-out)
            shift
            if (( $# == 0 )); then
                echo "Missing directory argument for --parity-out" >&2
                exit 2
            fi
            PARITY_OUT="$1"
            RUN_PARITY=1
            RUN_VISIO=1
            RUN_DRAWIO=1
            ;;
        -h|--help)
            echo "Usage: scripts/guardrails.sh [--skip-tla] [--skip-cargo] [--visio] [--visio-out <dir>] [--drawio] [--drawio-out <dir>] [--parity] [--parity-out <dir>]"
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
    shift
done

SRC_DIRS=(crates apps)
fail=0

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

detect_max_jobs() {
    local cpus=2
    if command -v nproc >/dev/null 2>&1; then
        cpus="$(nproc)"
    elif command -v sysctl >/dev/null 2>&1; then
        cpus="$(sysctl -n hw.ncpu 2>/dev/null || echo 2)"
    fi
    local half=$(( cpus / 2 ))
    if (( half < 1 )); then
        half=1
    fi
    if (( half > 4 )); then
        half=4
    fi
    printf '%d\n' "$half"
}

detect_tla_workers() {
    local cpus=2
    if command -v nproc >/dev/null 2>&1; then
        cpus="$(nproc)"
    elif command -v sysctl >/dev/null 2>&1; then
        cpus="$(sysctl -n hw.ncpu 2>/dev/null || echo 2)"
    fi
    if (( cpus >= 4 )); then
        echo 2
    else
        echo 1
    fi
}

MAX_JOBS="$(detect_max_jobs)"
TLA_WORKERS="$(detect_tla_workers)"
HAS_WAIT_N=0
if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 3) )); then
    HAS_WAIT_N=1
fi

EVERYSTATE_CMD=()
resolve_everystate() {
    if (( ${#EVERYSTATE_CMD[@]} > 0 )); then
        return 0
    fi
    if [[ -n "${EVERYSTATE_BINARY:-}" && -x "${EVERYSTATE_BINARY}" ]]; then
        EVERYSTATE_CMD=("$EVERYSTATE_BINARY")
        return 0
    fi
    if command -v everystate >/dev/null 2>&1; then
        EVERYSTATE_CMD=("$(command -v everystate)")
        return 0
    fi

    local npm_cache="${npm_config_cache:-${NPM_CONFIG_CACHE:-$HOME/.npm}}"
    local os_name arch_name plat_arch
    os_name="$(uname -s)"
    arch_name="$(uname -m)"
    case "$os_name" in
        Linux) os_name="linux" ;;
        Darwin) os_name="darwin" ;;
        *) os_name="" ;;
    esac
    case "$arch_name" in
        x86_64|amd64) arch_name="x64" ;;
        aarch64|arm64) arch_name="arm64" ;;
        *) arch_name="" ;;
    esac
    plat_arch=""
    if [[ -n "$os_name" && -n "$arch_name" ]]; then
        plat_arch="${os_name}-${arch_name}"
    fi

    find_cached_everystate() {
        local candidate=""
        if [[ -n "$plat_arch" ]]; then
            candidate="$(ls -t "$npm_cache"/_npx/*/node_modules/everystate/native/"$plat_arch"/everystate 2>/dev/null | head -n 1 || true)"
            if [[ -n "$candidate" && -f "$candidate" ]]; then
                [[ -x "$candidate" ]] || chmod +x "$candidate" 2>/dev/null || true
                if [[ -x "$candidate" ]]; then
                    printf '%s\n' "$candidate"
                    return 0
                fi
            fi
        fi
        candidate="$(ls -t "$npm_cache"/_npx/*/node_modules/.bin/everystate 2>/dev/null | head -n 1 || true)"
        if [[ -n "$candidate" && -x "$candidate" ]]; then
            printf '%s\n' "$candidate"
            return 0
        fi
        return 1
    }

    local found=""
    if found="$(find_cached_everystate)"; then
        EVERYSTATE_CMD=("$found")
        return 0
    fi

    # Warm the npx cache once (e.g. on a fresh CI runner) so subsequent parallel
    # invocations run the native binary directly instead of spawning npx repeatedly.
    if command -v npx >/dev/null 2>&1; then
        npx --yes everystate --version >/dev/null 2>&1 || true
        if found="$(find_cached_everystate)"; then
            EVERYSTATE_CMD=("$found")
            return 0
        fi
    fi

    EVERYSTATE_CMD=(npx --yes everystate)
}

# Bounded-concurrency parallel job helpers (bash 3.2+ compatible, zero interleaved output).
JOB_ACTIVE_RCS=()
JOB_LABELS=()
JOB_FAIL_MSGS=()
JOB_LOGS=()
JOB_RCS=()

reset_job_batch() {
    JOB_ACTIVE_RCS=()
    JOB_LABELS=()
    JOB_FAIL_MSGS=()
    JOB_LOGS=()
    JOB_RCS=()
}

prune_active_jobs() {
    local remaining=()
    local rc_path
    if (( ${#JOB_ACTIVE_RCS[@]} > 0 )); then
        for rc_path in "${JOB_ACTIVE_RCS[@]}"; do
            if [[ ! -f "$rc_path" ]]; then
                remaining+=("$rc_path")
            fi
        done
    fi
    if (( ${#remaining[@]} > 0 )); then
        JOB_ACTIVE_RCS=("${remaining[@]}")
    else
        JOB_ACTIVE_RCS=()
    fi
}

wait_for_job_slot() {
    local limit="$1"
    prune_active_jobs
    while (( ${#JOB_ACTIVE_RCS[@]} >= limit )); do
        if (( HAS_WAIT_N == 1 )); then
            wait -n 2>/dev/null || true
        else
            sleep 0.05
        fi
        prune_active_jobs
    done
}

launch_parallel_job() {
    local batch_dir="$1"
    local label="$2"
    local fail_msg="$3"
    shift 3

    wait_for_job_slot "$MAX_JOBS"

    local idx="${#JOB_LABELS[@]}"
    local log_file="$batch_dir/job_${idx}.log"
    local rc_file="$batch_dir/job_${idx}.rc"

    JOB_LABELS+=("$label")
    JOB_FAIL_MSGS+=("$fail_msg")
    JOB_LOGS+=("$log_file")
    JOB_RCS+=("$rc_file")
    JOB_ACTIVE_RCS+=("$rc_file")

    (
        set +e
        "$@" >"$log_file" 2>&1
        rc=$?
        printf '%d\n' "$rc" >"$rc_file.tmp"
        mv "$rc_file.tmp" "$rc_file"
        exit "$rc"
    ) &
}

finish_job_batch() {
    wait || true
    local i rc
    for (( i = 0; i < ${#JOB_LABELS[@]}; i++ )); do
        if [[ -n "${JOB_LABELS[$i]}" ]]; then
            echo "${JOB_LABELS[$i]}"
        fi
        if [[ -s "${JOB_LOGS[$i]}" ]]; then
            cat "${JOB_LOGS[$i]}"
        fi
        rc="$(cat "${JOB_RCS[$i]}" 2>/dev/null || echo 1)"
        if (( rc != 0 )); then
            echo "${JOB_FAIL_MSGS[$i]}" >&2
            fail=1
        fi
    done
}

echo "[1/12] Checking no-test policy..."
test_dirs="$(find "${SRC_DIRS[@]}" -type d -name tests || true)"
test_files="$(find "${SRC_DIRS[@]}" -type f \( -name '*_test.rs' -o -name '*_tests.rs' -o -name 'tests.rs' \) || true)"
test_attrs="$(grep -rnE '^\s*#\[(cfg\(test\)|test)\]' "${SRC_DIRS[@]}" || true)"
if [[ -n "$test_dirs" || -n "$test_files" || -n "$test_attrs" ]]; then
    echo "FAIL: Test code found in crates/ or apps/ (no-test policy; verify with everystate and live checks)." >&2
    [[ -n "$test_dirs" ]] && echo "$test_dirs" >&2
    [[ -n "$test_files" ]] && echo "$test_files" >&2
    [[ -n "$test_attrs" ]] && echo "$test_attrs" >&2
    fail=1
fi

echo "[2/12] Checking Rust file size limit (<= ${MAX_LINES} lines)..."
while IFS= read -r -d '' file; do
    lines="$(wc -l < "$file")"
    if (( lines > MAX_LINES )); then
        echo "FAIL: $file has $lines lines (limit: $MAX_LINES)." >&2
        fail=1
    fi
done < <(find "${SRC_DIRS[@]}" -name '*.rs' -print0)

echo "[3/12] Checking folder shape (prefix families and breadth)..."
if command -v python3 >/dev/null 2>&1; then
    if ! python3 - <<'PY'
import os, sys
from collections import defaultdict

fail = 0
for root_dir in ("crates", "apps"):
    for dirpath, dirnames, filenames in os.walk(root_dir):
        if os.path.basename(dirpath) in ("examples", "benches", "bin", "target"):
            dirnames[:] = []
            continue
        rs_files = [f for f in filenames if f.endswith(".rs")]
        if len(rs_files) > 60:
            print(f"FAIL: {dirpath} has {len(rs_files)} .rs files (limit: 60).", file=sys.stderr)
            fail = 1
        elif len(rs_files) > 40:
            print(f"WARN: {dirpath} has {len(rs_files)} .rs files (consider splitting).", file=sys.stderr)

        stems = {f[:-3] for f in rs_files}
        subdirs = set(dirnames)
        prefixed = defaultdict(list)
        for stem in stems:
            if "_" in stem:
                prefix = stem.split("_", 1)[0]
                prefixed[prefix].append(stem)

        for prefix, siblings in sorted(prefixed.items()):
            has_anchor = prefix in stems or prefix in subdirs
            if (has_anchor and len(siblings) >= 2) or len(siblings) >= 3:
                print(
                    f"FAIL: {dirpath} has prefix family '{prefix}_*' ({sorted(siblings)}); move into {dirpath}/{prefix}/.",
                    file=sys.stderr,
                )
                fail = 1

sys.exit(fail)
PY
    then
        fail=1
    fi
fi

echo "[4/12] Checking zero .unwrap(), .expect(), or panic macros in crates/ and apps/..."
panic_hits="$(grep -rnE '\.(unwrap|expect)\(|(^|[^a-zA-Z0-9_])(panic|unimplemented|todo)!\(' "${SRC_DIRS[@]}" --include='*.rs' || true)"
if [[ -n "$panic_hits" ]]; then
    echo "FAIL: Disallowed panic/unwrap/expect call found:" >&2
    echo "$panic_hits" >&2
    fail=1
fi

echo "[5/12] Checking unsafe_code = \"forbid\" and zero unsafe blocks..."
if ! grep -q 'unsafe_code = "forbid"' Cargo.toml; then
    echo "FAIL: Root Cargo.toml must forbid unsafe_code." >&2
    fail=1
fi
unsafe_hits="$(grep -rnE '\bunsafe\b' "${SRC_DIRS[@]}" --include='*.rs' || true)"
if [[ -n "$unsafe_hits" ]]; then
    echo "FAIL: unsafe keyword found in crates/ or apps/:" >&2
    echo "$unsafe_hits" >&2
    fail=1
fi

echo "[6/12] Checking resolved crate dependency layers, isolation, and acyclicity..."
if command -v python3 >/dev/null 2>&1; then
    if ! python3 - <<'PY'
import json, os, subprocess, sys

res = subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--all-features"],
    capture_output=True,
    text=True,
)
if res.returncode != 0:
    print("FAIL: cargo metadata failed:", res.stderr, file=sys.stderr)
    sys.exit(1)

meta = json.loads(res.stdout)
root = os.path.realpath(meta["workspace_root"])
workspace_ids = set(meta["workspace_members"])
pkg_by_id = {p["id"]: p for p in meta["packages"]}
nodes_by_id = {n["id"]: n for n in meta["resolve"]["nodes"]}

def rel_manifest(pkg):
    return os.path.relpath(os.path.realpath(pkg["manifest_path"]), root).replace("\\", "/")

def transitive_deps(start_id):
    seen = set()
    stack = list(nodes_by_id[start_id]["deps"])
    while stack:
        dep = stack.pop()
        dep_id = dep["pkg"]
        kinds = [dk.get("kind") for dk in dep.get("dep_kinds", [])]
        if kinds and all(k == "dev" for k in kinds):
            continue
        if dep_id not in seen:
            seen.add(dep_id)
            stack.extend(nodes_by_id[dep_id]["deps"])
    return seen

fail = 0
ui_crates = {
    "gpui",
    "gpui-pre",
    "gpui-pre-platform",
    "gpui-component",
    "gpui-kit-assets",
    "rune",
    "rune-core",
    "rune-el",
    "rune-host",
    "rune-gpu",
    "rune-window",
}

for pid in workspace_ids:
    pkg = pkg_by_id[pid]
    rel = rel_manifest(pkg)
    name = pkg["name"]
    tdeps = transitive_deps(pid)
    tdep_names = {pkg_by_id[d]["name"] for d in tdeps}

    # Strict downward layering: crates/* must never depend on apps/*.
    if rel.startswith("crates/"):
        for d in tdeps:
            if d in workspace_ids and rel_manifest(pkg_by_id[d]).startswith("apps/"):
                print(
                    f"FAIL: crate '{name}' ({rel}) depends on app '{pkg_by_id[d]['name']}'.",
                    file=sys.stderr,
                )
                fail = 1

    # Pure crates must stay free of UI dependencies transitively.
    if name in ("flow-core", "simpul-kernel"):
        bad_ui = sorted(ui_crates & tdep_names)
        if bad_ui:
            print(
                f"FAIL: pure crate '{name}' transitively depends on UI crates: {bad_ui}.",
                file=sys.stderr,
            )
            fail = 1

    # simpul-kernel stays a zero-dependency foundation crate.
    if name == "simpul-kernel":
        normal_deps = [d["name"] for d in pkg["dependencies"] if d.get("kind") is None]
        if normal_deps:
            print(
                f"FAIL: simpul-kernel must have zero normal dependencies, found: {normal_deps}.",
                file=sys.stderr,
            )
            fail = 1

# Cycle check across workspace members.
WHITE, GRAY, BLACK = 0, 1, 2
color = {pid: WHITE for pid in workspace_ids}
def dfs(u):
    global fail
    color[u] = GRAY
    for dep in nodes_by_id[u]["deps"]:
        v = dep["pkg"]
        if v not in workspace_ids:
            continue
        if color[v] == GRAY:
            print(f"FAIL: dependency cycle detected involving {pkg_by_id[u]['name']} -> {pkg_by_id[v]['name']}.", file=sys.stderr)
            fail = 1
        elif color[v] == WHITE:
            dfs(v)
    color[u] = BLACK

for pid in workspace_ids:
    if color[pid] == WHITE:
        dfs(pid)

# Verify Rune UI runtime resolves cleanly for simpul-desktop across desktop targets.
platform_feature_checks = [
    ("aarch64-apple-darwin", "rune", "full-runtime"),
    ("aarch64-apple-darwin", "rune", "native-file-dialog"),
    ("x86_64-apple-darwin", "rune", "full-runtime"),
    ("x86_64-unknown-linux-gnu", "rune", "wayland-csd-frame"),
    ("x86_64-unknown-linux-gnu", "rune", "x11"),
    ("x86_64-unknown-linux-gnu", "rune", "headless"),
    ("x86_64-pc-windows-msvc", "rune", "full-runtime"),
    ("x86_64-pc-windows-msvc", "rune", "native-file-dialog"),
]
for target_triple, dep_crate, required_feature in platform_feature_checks:
    tree_res = subprocess.run(
        [
            "cargo",
            "tree",
            "--locked",
            "--target",
            target_triple,
            "-p",
            "simpul-desktop",
            "-i",
            dep_crate,
            "--depth",
            "0",
            "-f",
            "{f}",
        ],
        capture_output=True,
        text=True,
    )
    if tree_res.returncode != 0:
        print(
            f"FAIL: cargo tree failed for {target_triple} ({dep_crate}): {tree_res.stderr.strip()}",
            file=sys.stderr,
        )
        fail = 1
        continue
    resolved_features = {
        feat.strip()
        for line in tree_res.stdout.splitlines()
        for feat in line.split(",")
        if feat.strip()
    }
    if required_feature not in resolved_features:
        print(
            f"FAIL: simpul-desktop on {target_triple} resolves {dep_crate} without required feature '{required_feature}' (got: {sorted(resolved_features)}).",
            file=sys.stderr,
        )
        fail = 1

sys.exit(fail)
PY
    then
        fail=1
    fi
else
    if grep -qE '\b(gpui|gpui-pre|gpui-component|gpui-kit-assets|rune|rune-host|rune-el|rune-core)\b' crates/flow-core/Cargo.toml crates/simpul-kernel/Cargo.toml; then
        echo "FAIL: pure crates must not depend on UI crates." >&2
        fail=1
    fi
fi

echo "[7/12] Checking public-repo hygiene on git diff HEAD..."
if git rev-parse --verify HEAD >/dev/null 2>&1; then
    hygiene_re='[/]Users[/]|[/]private[/]var[/]|\.ts\.net'
    hygiene_hits="$(
        git -c core.quotepath=false diff --no-color --no-ext-diff -U0 HEAD -- \
            | awk '
                /^\+\+\+ b\// { file = substr($0, 7); sub(/\r$/, "", file); next }
                /^\+/ && !/^\+\+\+/ {
                    body = substr($0, 2)
                    gsub(/host\.example\.ts\.net/, "", body)
                    printf "%s: %s\n", file, body
                }
            ' \
            | grep -E -- "$hygiene_re" || true
    )"
    if [[ -n "$hygiene_hits" ]]; then
        echo "FAIL: Public-repo hygiene check found disallowed local paths or hostnames in diff:" >&2
        echo "$hygiene_hits" >&2
        fail=1
    fi
fi

if (( SKIP_TLA == 0 )); then
    resolve_everystate
    echo "[8/12] Running everystate formal verification on specs/*.tla (jobs=${MAX_JOBS}, workers=${TLA_WORKERS})..."
    tla_batch_dir="$WORK_DIR/tla_check"
    mkdir -p "$tla_batch_dir"
    reset_job_batch
    spec_count=0
    while IFS= read -r tla; do
        [[ -f "$tla" ]] || continue
        cfg="${tla%.tla}.cfg"
        if [[ ! -f "$cfg" ]]; then
            echo "FAIL: Missing config $cfg for $tla." >&2
            fail=1
            continue
        fi
        spec_count=$((spec_count + 1))
        launch_parallel_job "$tla_batch_dir" \
            "  -> checking $tla" \
            "FAIL: everystate failed on $tla." \
            "${EVERYSTATE_CMD[@]}" "$tla" -config "$cfg" -workers "$TLA_WORKERS"
    done < <(ls -S specs/*.tla 2>/dev/null || true)
    finish_job_batch
    if (( spec_count == 0 )); then
        echo "FAIL: No specs/*.tla files found." >&2
        fail=1
    fi
else
    echo "[8/12] Skipping everystate (--skip-tla)."
fi

if (( SKIP_CARGO == 0 )); then
    echo "[9/12] Running cargo fmt --check..."
    if ! cargo fmt --check; then
        echo "FAIL: cargo fmt --check failed." >&2
        fail=1
    fi

    echo "[10/12] Running cargo clippy --workspace --all-targets -- -D warnings..."
    if ! cargo clippy --workspace --all-targets -- -D warnings; then
        echo "FAIL: cargo clippy failed." >&2
        fail=1
    fi

    echo "[11/12] Building and running statechart, kernel, flow-core, and desktop verification (jobs=${MAX_JOBS})..."
    target_dir="${CARGO_TARGET_DIR:-$ROOT/target}"
    tmp_out="$WORK_DIR/out"
    traces_dir="$tmp_out/traces"
    mkdir -p "$traces_dir"
    if ! cargo build \
        -p simpul-statechart --bin statechart \
        -p simpul-kernel --example verify_kernel \
        -p flow-core --example verify_core \
        -p simpul-desktop --example verify_desktop; then
        echo "FAIL: cargo build of verification binaries failed." >&2
        fail=1
    else
        verify_batch_dir="$WORK_DIR/verify_jobs"
        mkdir -p "$verify_batch_dir"
        reset_job_batch
        launch_parallel_job "$verify_batch_dir" \
            "  -> running verify_core" \
            "FAIL: flow-core verify_core failed." \
            "$target_dir/debug/examples/verify_core" "$tmp_out" --traces "$traces_dir"
        launch_parallel_job "$verify_batch_dir" \
            "  -> running verify_desktop" \
            "FAIL: simpul-desktop verify_desktop failed." \
            "$target_dir/debug/examples/verify_desktop" --traces "$traces_dir"
        launch_parallel_job "$verify_batch_dir" \
            "  -> checking docs/statechart.md" \
            "FAIL: docs/statechart.md is stale. Run: cargo run -p simpul-statechart" \
            "$target_dir/debug/statechart" --check
        launch_parallel_job "$verify_batch_dir" \
            "  -> checking workspace pub crate exports for dead code" \
            "FAIL: Unused or stale pub crate exports detected." \
            "$target_dir/debug/statechart" --check-exports
        launch_parallel_job "$verify_batch_dir" \
            "  -> running verify_kernel" \
            "FAIL: simpul-kernel verify_kernel failed." \
            "$target_dir/debug/examples/verify_kernel"
        finish_job_batch
    fi

    if (( SKIP_TLA == 0 )); then
        resolve_everystate
        echo "[12/12] Running everystate trace conformance on specs/*.tla (jobs=${MAX_JOBS})..."
        conform_batch_dir="$WORK_DIR/tla_conform"
        mkdir -p "$conform_batch_dir"
        reset_job_batch
        for tla in specs/*.tla; do
            [[ -f "$tla" ]] || continue
            spec_name="$(basename "$tla" .tla)"
            cfg="${tla%.tla}.cfg"
            trace="$traces_dir/${spec_name}.jsonl"
            if [[ ! -s "$trace" ]]; then
                echo "FAIL: Missing conformance trace $trace for $tla." >&2
                fail=1
                continue
            fi
            launch_parallel_job "$conform_batch_dir" \
                "  -> conforming $spec_name against $tla" \
                "FAIL: everystate conform failed on $tla." \
                "${EVERYSTATE_CMD[@]}" conform -noconstraints -trace "$trace" "$tla" -config "$cfg"
        done
        finish_job_batch
    else
        echo "[12/12] Skipping everystate trace conformance (--skip-tla)."
    fi

    if (( RUN_VISIO == 1 && fail == 0 )); then
        echo "[Visio] Running Microsoft Visio COM verification on exported .vsdx files (single COM session)..."
        if ! command -v powershell.exe >/dev/null 2>&1 || ! command -v wslpath >/dev/null 2>&1; then
            echo "FAIL: --visio requires WSL with powershell.exe and wslpath." >&2
            fail=1
        else
            win_script="$(wslpath -w "$ROOT/scripts/verify_vsdx_visio.ps1")"
            png_dir="$VISIO_OUT"
            if [[ -z "$png_dir" && "$RUN_PARITY" == "1" ]]; then
                png_dir="$tmp_out/parity-visio"
            fi
            if [[ -n "$png_dir" ]]; then
                mkdir -p "$png_dir"
            fi

            json_escape() {
                local s="$1"
                s="${s//\\/\\\\}"
                s="${s//\"/\\\"}"
                printf '%s' "$s"
            }

            batch_json="$WORK_DIR/visio_batch.json"
            {
                echo "["
                first_item=1
                for fixture in sample stress large large_workbook multilane split_pages worst_case; do
                    win_vsdx="$(wslpath -w "$tmp_out/${fixture}.vsdx")"
                    min_shapes=12
                    min_connects=12
                    min_pages=1
                    if [[ "$fixture" == "multilane" ]]; then
                        min_connects=8
                    fi
                    if [[ "$fixture" == "large" || "$fixture" == "large_workbook" ]]; then
                        min_shapes=60
                        min_connects=60
                    fi
                    if [[ "$fixture" == "large_workbook" ]]; then
                        min_pages=2
                    fi
                    if [[ "$fixture" == "split_pages" ]]; then
                        min_pages=3
                    fi
                    if [[ "$fixture" == "worst_case" ]]; then
                        min_shapes=4
                        min_connects=0
                        min_pages=17
                    fi
                    win_png=""
                    if [[ -n "$png_dir" ]]; then
                        win_png="$(wslpath -w "$png_dir/${fixture}_visio.png")"
                    fi
                    if (( first_item == 0 )); then
                        echo ","
                    fi
                    first_item=0
                    printf '  {"vsdxPath":"%s","exportPngPath":"%s","minShapes":%d,"minConnects":%d,"minPages":%d}' \
                        "$(json_escape "$win_vsdx")" \
                        "$(json_escape "$win_png")" \
                        "$min_shapes" \
                        "$min_connects" \
                        "$min_pages"
                done
                echo ""
                echo "]"
            } >"$batch_json"

            win_batch="$(wslpath -w "$batch_json")"
            before_pids="$(powershell.exe -NoProfile -NonInteractive -Command "(Get-Process VISIO -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id) -join ','" < /dev/null | tr -d '\r\n' || true)"
            if ! timeout 120 powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$win_script" -BatchJsonPath "$win_batch" < /dev/null; then
                echo "FAIL: Visio COM batch check failed or timed out." >&2
                powershell.exe -NoProfile -NonInteractive -Command "
                    \$before = @('$before_pids'.Split(',') | Where-Object { \$_ -ne '' })
                    Get-Process VISIO -ErrorAction SilentlyContinue | Where-Object { \$before -notcontains \"\$(\$_.Id)\" } | ForEach-Object {
                        Stop-Process -Id \$_.Id -Force -ErrorAction SilentlyContinue
                    }
                " < /dev/null || true
                fail=1
            fi
        fi
    fi

    if (( RUN_DRAWIO == 1 && fail == 0 )); then
        echo "[draw.io] Running draw.io CLI SVG verification on exported .drawio files..."
        if ! command -v python3 >/dev/null 2>&1; then
            echo "FAIL: --drawio requires python3." >&2
            fail=1
        else
            drawio_png_dir="$DRAWIO_OUT"
            if [[ -z "$drawio_png_dir" && "$RUN_PARITY" == "1" ]]; then
                drawio_png_dir="$tmp_out/parity-drawio"
            fi
            if [[ -n "$drawio_png_dir" ]]; then
                mkdir -p "$drawio_png_dir"
            fi
            for fixture in sample stress large; do
                drawio_args=("$tmp_out/${fixture}.drawio")
                if [[ "$fixture" == "stress" || "$fixture" == "large" ]]; then
                    drawio_args+=(--expect-jump-arc)
                fi
                if [[ -n "$drawio_png_dir" ]]; then
                    drawio_args+=(--export-png "$drawio_png_dir/${fixture}_drawio.png")
                fi
                if ! python3 "$ROOT/scripts/verify_drawio.py" "${drawio_args[@]}"; then
                    echo "FAIL: draw.io CLI check failed for ${fixture}.drawio." >&2
                    fail=1
                fi
            done
        fi
    fi

    if (( RUN_PARITY == 1 && fail == 0 )); then
        echo "[Parity] Running cross-renderer visual parity check (Simpul vs Visio vs draw.io)..."
        visio_png_dir="${VISIO_OUT:-$tmp_out/parity-visio}"
        drawio_png_dir="${DRAWIO_OUT:-$tmp_out/parity-drawio}"
        parity_args=(
            --visio "$visio_png_dir/sample_visio.png"
            --drawio "$drawio_png_dir/sample_drawio.png"
        )
        if [[ -n "$PARITY_OUT" ]]; then
            mkdir -p "$PARITY_OUT"
            parity_args+=(--diff-dir "$PARITY_OUT")
        fi
        simpul_png="$tmp_out/sample_simpul_ui.png"
        if "$ROOT/scripts/capture_ui.sh" "$simpul_png"; then
            parity_args+=(--simpul-ui "$simpul_png")
        else
            echo "WARN: Simpul UI capture unavailable; checking Visio vs draw.io parity only." >&2
        fi
        if ! python3 "$ROOT/scripts/verify_visual_parity.py" "${parity_args[@]}"; then
            echo "FAIL: Cross-renderer visual parity check failed." >&2
            fail=1
        fi
    fi
else
    echo "[9/12] Skipping cargo fmt, clippy, live verification, and trace conformance (--skip-cargo)."
fi

if (( fail != 0 )); then
    echo "Guardrails FAILED." >&2
    exit 1
fi

echo "All guardrails PASSED."
