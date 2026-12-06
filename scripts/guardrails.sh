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
ui_crates = {"gpui", "gpui-pre", "gpui-pre-platform", "gpui-component", "gpui-kit-assets"}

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

sys.exit(fail)
PY
    then
        fail=1
    fi
else
    if grep -qE '\b(gpui|gpui-pre|gpui-component|gpui-kit-assets)\b' crates/flow-core/Cargo.toml crates/simpul-kernel/Cargo.toml; then
        echo "FAIL: pure crates must not depend on GPUI crates." >&2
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
    echo "[8/12] Running everystate formal verification on specs/*.tla..."
    spec_count=0
    for tla in specs/*.tla; do
        cfg="${tla%.tla}.cfg"
        if [[ ! -f "$cfg" ]]; then
            echo "FAIL: Missing config $cfg for $tla." >&2
            fail=1
            continue
        fi
        spec_count=$((spec_count + 1))
        echo "  -> checking $tla"
        if ! npx --yes everystate "$tla" -config "$cfg" -workers 2; then
            echo "FAIL: everystate failed on $tla." >&2
            fail=1
        fi
    done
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

    echo "[10/12] Checking that docs/statechart.md matches the state machines in the source..."
    if ! cargo run -q -p simpul-statechart -- --check; then
        echo "FAIL: docs/statechart.md is stale. Run: cargo run -p simpul-statechart" >&2
        fail=1
    fi

    echo "[11/12] Running live kernel, flow-core, and desktop state-machine verification..."
    if ! cargo run -p simpul-kernel --example verify_kernel; then
        echo "FAIL: simpul-kernel verify_kernel failed." >&2
        fail=1
    fi
    tmp_out="$(mktemp -d)"
    trap 'rm -rf "$tmp_out"' EXIT
    traces_dir="$tmp_out/traces"
    if ! cargo run -p flow-core --example verify_core -- "$tmp_out" --traces "$traces_dir"; then
        echo "FAIL: flow-core verify_core failed." >&2
        fail=1
    fi
    if ! cargo run -p simpul-desktop --example verify_desktop -- --traces "$traces_dir"; then
        echo "FAIL: simpul-desktop verify_desktop failed." >&2
        fail=1
    fi

    if (( SKIP_TLA == 0 )); then
        echo "[12/12] Running everystate trace conformance on specs/*.tla..."
        for tla in specs/*.tla; do
            spec_name="$(basename "$tla" .tla)"
            cfg="${tla%.tla}.cfg"
            trace="$traces_dir/${spec_name}.jsonl"
            if [[ ! -s "$trace" ]]; then
                echo "FAIL: Missing conformance trace $trace for $tla." >&2
                fail=1
                continue
            fi
            echo "  -> conforming $spec_name against $tla"
            if ! npx --yes everystate conform -noconstraints -trace "$trace" "$tla" -config "$cfg"; then
                echo "FAIL: everystate conform failed on $tla." >&2
                fail=1
            fi
        done
    else
        echo "[12/12] Skipping everystate trace conformance (--skip-tla)."
    fi

    if (( RUN_VISIO == 1 && fail == 0 )); then
        echo "[Visio] Running Microsoft Visio COM verification on exported .vsdx files..."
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
            for fixture in sample stress large large_workbook multilane; do
                win_vsdx="$(wslpath -w "$tmp_out/${fixture}.vsdx")"
                ps_args=(-VsdxPath "$win_vsdx" -MinShapes 12 -MinConnects 12)
                if [[ "$fixture" == "multilane" ]]; then
                    ps_args=(-VsdxPath "$win_vsdx" -MinShapes 12 -MinConnects 8)
                fi
                if [[ "$fixture" == "large" || "$fixture" == "large_workbook" ]]; then
                    ps_args=(-VsdxPath "$win_vsdx" -MinShapes 60 -MinConnects 60)
                fi
                if [[ "$fixture" == "large_workbook" ]]; then
                    ps_args+=(-MinPages 2)
                fi
                if [[ -n "$png_dir" ]]; then
                    win_png="$(wslpath -w "$png_dir/${fixture}_visio.png")"
                    ps_args+=(-ExportPngPath "$win_png")
                fi
                before_pids="$(powershell.exe -NoProfile -NonInteractive -Command "(Get-Process VISIO -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id) -join ','" < /dev/null | tr -d '\r\n' || true)"
                if ! timeout 45 powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$win_script" "${ps_args[@]}" < /dev/null; then
                    echo "FAIL: Visio COM check failed or timed out for ${fixture}.vsdx." >&2
                    powershell.exe -NoProfile -NonInteractive -Command "
                        \$before = @('$before_pids'.Split(',') | Where-Object { \$_ -ne '' })
                        Get-Process VISIO -ErrorAction SilentlyContinue | Where-Object { \$before -notcontains \"\$(\$_.Id)\" } | ForEach-Object {
                            Stop-Process -Id \$_.Id -Force -ErrorAction SilentlyContinue
                        }
                    " < /dev/null || true
                    fail=1
                fi
            done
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
