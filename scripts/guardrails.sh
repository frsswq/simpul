#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MAX_LINES=800
SKIP_TLA=0

for arg in "$@"; do
    case "$arg" in
        --skip-tla) SKIP_TLA=1 ;;
        -h|--help)
            echo "Usage: scripts/guardrails.sh [--skip-tla]"
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 2
            ;;
    esac
done

fail=0

echo "[1/6] Checking no-test policy..."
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

echo "[2/6] Checking Rust file size limit (<= ${MAX_LINES} lines)..."
while IFS= read -r -d '' file; do
    lines="$(wc -l < "$file")"
    if (( lines > MAX_LINES )); then
        echo "FAIL: $file has $lines lines (limit: $MAX_LINES)." >&2
        fail=1
    fi
done < <(find crates -name '*.rs' -print0)

echo "[3/6] Checking zero .unwrap() in crates/..."
unwraps="$(grep -rn '\.unwrap()' crates --include='*.rs' || true)"
if [[ -n "$unwraps" ]]; then
    echo "FAIL: .unwrap() found in crates/:" >&2
    echo "$unwraps" >&2
    fail=1
fi

echo "[4/6] Checking unsafe_code = \"forbid\" and zero unsafe blocks..."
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

echo "[5/6] Checking flow-core isolation (no UI dependencies)..."
if grep -qE '\b(gpui|gpui-pre|gpui-component|gpui-kit-assets)\b' crates/flow-core/Cargo.toml; then
    echo "FAIL: crates/flow-core must not depend on GPUI crates." >&2
    fail=1
fi

if (( SKIP_TLA == 0 )); then
    echo "[6/6] Running everystate formal verification on specs/*.tla..."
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
    echo "[6/6] Skipping everystate (--skip-tla)."
fi

if (( fail != 0 )); then
    echo "Guardrails FAILED." >&2
    exit 1
fi

echo "All guardrails PASSED."
