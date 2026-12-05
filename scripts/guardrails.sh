#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MAX_LINES=800
SKIP_TLA=0
SKIP_CARGO=0
RUN_VISIO=0
VISIO_OUT=""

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
        -h|--help)
            echo "Usage: scripts/guardrails.sh [--skip-tla] [--skip-cargo] [--visio] [--visio-out <dir>]"
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
    shift
done

fail=0

echo "[1/9] Checking no-test policy..."
test_dirs="$(find crates -type d -name tests || true)"
test_files="$(find crates -type f \( -name '*_test.rs' -o -name '*_tests.rs' -o -name 'tests.rs' \) || true)"
test_attrs="$(grep -rnE '^\s*#\[(cfg\(test\)|test)\]' crates || true)"
if [[ -n "$test_dirs" || -n "$test_files" || -n "$test_attrs" ]]; then
    echo "FAIL: Test code found in crates/ (no-test policy; verify with everystate and live checks)." >&2
    [[ -n "$test_dirs" ]] && echo "$test_dirs" >&2
    [[ -n "$test_files" ]] && echo "$test_files" >&2
    [[ -n "$test_attrs" ]] && echo "$test_attrs" >&2
    fail=1
fi

echo "[2/9] Checking Rust file size limit (<= ${MAX_LINES} lines)..."
while IFS= read -r -d '' file; do
    lines="$(wc -l < "$file")"
    if (( lines > MAX_LINES )); then
        echo "FAIL: $file has $lines lines (limit: $MAX_LINES)." >&2
        fail=1
    fi
done < <(find crates -name '*.rs' -print0)

echo "[3/9] Checking zero .unwrap(), .expect(), or panic macros in crates/..."
panic_hits="$(grep -rnE '\.(unwrap|expect)\(|(^|[^a-zA-Z0-9_])(panic|unimplemented|todo)!\(' crates --include='*.rs' || true)"
if [[ -n "$panic_hits" ]]; then
    echo "FAIL: Disallowed panic/unwrap/expect call found in crates/:" >&2
    echo "$panic_hits" >&2
    fail=1
fi

echo "[4/9] Checking unsafe_code = \"forbid\" and zero unsafe blocks..."
if ! grep -q 'unsafe_code = "forbid"' Cargo.toml; then
    echo "FAIL: Root Cargo.toml must forbid unsafe_code." >&2
    fail=1
fi
unsafe_hits="$(grep -rnE '\bunsafe\b' crates --include='*.rs' || true)"
if [[ -n "$unsafe_hits" ]]; then
    echo "FAIL: unsafe keyword found in crates/:" >&2
    echo "$unsafe_hits" >&2
    fail=1
fi

echo "[5/9] Checking flow-core isolation (no UI dependencies)..."
if grep -qE '\b(gpui|gpui-pre|gpui-component|gpui-kit-assets)\b' crates/flow-core/Cargo.toml; then
    echo "FAIL: crates/flow-core must not depend on GPUI crates." >&2
    fail=1
fi

if (( SKIP_TLA == 0 )); then
    echo "[6/9] Running everystate formal verification on specs/*.tla..."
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
    echo "[6/9] Skipping everystate (--skip-tla)."
fi

if (( SKIP_CARGO == 0 )); then
    echo "[7/9] Running cargo fmt --check..."
    if ! cargo fmt --check; then
        echo "FAIL: cargo fmt --check failed." >&2
        fail=1
    fi

    echo "[8/9] Running cargo clippy --workspace --all-targets -- -D warnings..."
    if ! cargo clippy --workspace --all-targets -- -D warnings; then
        echo "FAIL: cargo clippy failed." >&2
        fail=1
    fi

    echo "[9/9] Running live flow-core export, artifact, and layout verification..."
    tmp_out="$(mktemp -d)"
    trap 'rm -rf "$tmp_out"' EXIT
    if ! cargo run -p flow-core --example verify_core -- "$tmp_out"; then
        echo "FAIL: flow-core verify_core failed." >&2
        fail=1
    fi

    if (( RUN_VISIO == 1 && fail == 0 )); then
        echo "[Visio] Running Microsoft Visio COM verification on exported .vsdx files..."
        if ! command -v powershell.exe >/dev/null 2>&1 || ! command -v wslpath >/dev/null 2>&1; then
            echo "FAIL: --visio requires WSL with powershell.exe and wslpath." >&2
            fail=1
        else
            win_script="$(wslpath -w "$ROOT/scripts/verify_vsdx_visio.ps1")"
            png_dir="$VISIO_OUT"
            if [[ -n "$png_dir" ]]; then
                mkdir -p "$png_dir"
            fi
            for fixture in sample stress; do
                win_vsdx="$(wslpath -w "$tmp_out/${fixture}.vsdx")"
                ps_args=(-VsdxPath "$win_vsdx" -MinShapes 12 -MinConnects 12)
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
else
    echo "[7/9] Skipping cargo fmt, clippy, and verify_core (--skip-cargo)."
fi

if (( fail != 0 )); then
    echo "Guardrails FAILED." >&2
    exit 1
fi

echo "All guardrails PASSED."
