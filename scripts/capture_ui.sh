#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

OUT_PATH="/tmp/simpul-ui.png"
BUILD=1
SCREEN_W=1440
SCREEN_H=900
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
            if [[ "$WIN_SIZE" =~ ^([0-9]+)[xX]([0-9]+)$ ]]; then
                SCREEN_W="${BASH_REMATCH[1]}"
                SCREEN_H="${BASH_REMATCH[2]}"
                # Ensure the virtual Xvfb framebuffer is at least as big as the window.
                (( SCREEN_W < 900 )) && SCREEN_W=900
                (( SCREEN_H < 650 )) && SCREEN_H=650
            else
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
        -h|--help)
            echo "Usage: scripts/capture_ui.sh [--no-build] [--worst-case] [--window-size WxH] [--sheet N] [--select-all|--select-first] [--open-overlay export|font|palette|outline] [output.png]"
            echo "Captures a cropped headless screenshot of Simpul outside the git repository."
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

for tool in xvfb-run ffmpeg xwininfo; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "Missing required tool: $tool" >&2
        exit 1
    fi
done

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

# Pad virtual screen slightly so window positioning stays completely inside Xvfb bounds.
XVFB_W=$(( SCREEN_W + 80 ))
XVFB_H=$(( SCREEN_H + 80 ))

xvfb-run -a -s "-screen 0 ${XVFB_W}x${XVFB_H}x24" bash -c '
    set -euo pipefail
    app_bin="$1"
    out_png="$2"
    log_dir="$3"
    shift 3
    unset WAYLAND_DISPLAY
    export XDG_DATA_HOME="$log_dir/xdg"

    "$app_bin" "$@" > "$log_dir/app.log" 2>&1 &
    app_pid=$!
    trap "kill $app_pid 2>/dev/null || true; wait $app_pid 2>/dev/null || true" EXIT

    geom=""
    for _ in $(seq 1 40); do
        sleep 0.25
        line="$(xwininfo -root -tree 2>/dev/null | grep -E "Simpul\"" | head -n 1 || true)"
        if [[ -n "$line" ]]; then
            geom="$(echo "$line" | grep -oE "[0-9]+x[0-9]+\+[0-9]+\+[0-9]+" | head -n 1 || true)"
            if [[ -n "$geom" ]]; then
                break
            fi
        fi
    done

    if [[ -z "$geom" ]]; then
        echo "FAIL: Simpul window did not appear under Xvfb." >&2
        cat "$log_dir/app.log" >&2 || true
        exit 1
    fi

    # Allow GPUI initial fit_view + frame paint to settle
    sleep 1.4

    size_part="${geom%%+*}"
    rest="${geom#*+}"
    off_x="${rest%%+*}"
    off_y="${rest#*+}"

    ffmpeg -y -draw_mouse 0 -f x11grab -video_size "$size_part" \
        -i "${DISPLAY}+${off_x},${off_y}" -frames:v 1 "$out_png" \
        > "$log_dir/ffmpeg.log" 2>&1
' _ "$ROOT/target/debug/simpul" "$OUT_PATH" "$tmp_dir" "${APP_ARGS[@]}"

echo "Captured UI screenshot (${OUT_PATH})"
