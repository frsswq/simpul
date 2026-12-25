#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

OUT_PATH="/tmp/simpul-ui.png"
TREE_PATH=""
SCRIPT_PATH=""
AT_SECS="0.05"
BUILD=1
WIN_SIZE=""
APP_ARGS=(--sample)
USE_WORST_CASE=0

while (( $# > 0 )); do
    case "$1" in
        --no-build) BUILD=0 ;;
        --worst-case)
            USE_WORST_CASE=1
            ;;
        --window-size)
            shift
            WIN_SIZE="${1:-}"
            if [[ ! "$WIN_SIZE" =~ ^([0-9]+)[xX]([0-9]+)$ ]]; then
                echo "Invalid --window-size (expected WxH): $WIN_SIZE" >&2
                exit 2
            fi
            ;;
        --sheet)
            shift
            APP_ARGS+=(--sheet "${1:-1}")
            ;;
        --select-all)
            APP_ARGS+=(--select-all)
            ;;
        --select-first)
            APP_ARGS+=(--select-first)
            ;;
        --open-overlay)
            shift
            APP_ARGS+=(--open-overlay "${1:-}")
            ;;
        --tree)
            shift
            TREE_PATH="${1:-}"
            ;;
        --script)
            shift
            SCRIPT_PATH="${1:-}"
            ;;
        --at)
            shift
            AT_SECS="${1:-0.05}"
            ;;
        -h|--help)
            echo "Usage: scripts/capture_ui.sh [--no-build] [--worst-case] [--window-size WxH] [--sheet N] [--select-all|--select-first] [--open-overlay export|font|palette|outline] [--tree out.json] [--script gesture.json] [--at secs] [output.png]"
            echo "Captures a deterministic headless Rune screenshot of Simpul outside the git repository."
            exit 0
            ;;
        -*)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
        *)
            OUT_PATH="$1"
            ;;
    esac
    shift
done

if (( USE_WORST_CASE == 1 )); then
    APP_ARGS[0]="--worst-case"
fi
if [[ -n "$WIN_SIZE" ]]; then
    APP_ARGS+=(--window-size "$WIN_SIZE")
fi

mkdir -p "$(dirname "$OUT_PATH")"

if (( BUILD == 1 )); then
    cargo build -p simpul-desktop --bin simpul
fi

if [[ ! -x "$ROOT/target/debug/simpul" ]]; then
    echo "Binary target/debug/simpul not found. Run without --no-build." >&2
    exit 1
fi

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

RUNE_FLAGS=(--snap "$OUT_PATH" --at "$AT_SECS")
if [[ -n "$TREE_PATH" ]]; then
    mkdir -p "$(dirname "$TREE_PATH")"
    RUNE_FLAGS+=(--tree "$TREE_PATH")
fi
if [[ -n "$SCRIPT_PATH" ]]; then
    RUNE_FLAGS+=(--script "$SCRIPT_PATH")
fi

XDG_DATA_HOME="$tmp_dir/xdg" "$ROOT/target/debug/simpul" "${APP_ARGS[@]}" "${RUNE_FLAGS[@]}"

echo "Captured UI screenshot (${OUT_PATH})"
