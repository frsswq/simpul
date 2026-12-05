#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
STAMP="$(date +%Y%m%d-%H%M%S)"
DEST_DIR="${1:-/tmp/visio-ref/session-${STAMP}}"
shift || true

if ! command -v powershell.exe >/dev/null 2>&1 || ! command -v wslpath >/dev/null 2>&1; then
    echo "Error: scripts/record_visio.sh requires WSL with powershell.exe and wslpath." >&2
    exit 1
fi

WIN_SCRIPT="$(wslpath -w "$ROOT/scripts/record_visio_session.ps1")"
WIN_TMP="$(powershell.exe -NoProfile -NonInteractive -Command "[System.IO.Path]::GetTempPath().TrimEnd('\\')" < /dev/null | tr -d '\r\n')"
WIN_OUT="${WIN_TMP}\\visio-ref\\session-${STAMP}"

echo "Starting Visio session recorder..."
echo "  Windows temp dir: ${WIN_OUT}"
echo "  WSL output dir  : ${DEST_DIR}"
echo ""

set +e
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$WIN_SCRIPT" -OutDir "$WIN_OUT" "$@"
PS_EXIT=$?
set -e

WSL_TMP_OUT="$(wslpath -u "$WIN_OUT")"
if [[ -d "$WSL_TMP_OUT" ]]; then
    mkdir -p "$DEST_DIR"
    cp -a "$WSL_TMP_OUT/." "$DEST_DIR/"
    rm -rf "$WSL_TMP_OUT"
    echo ""
    echo "Copied recording bundle to: $DEST_DIR"
    ls -lh "$DEST_DIR"
fi

exit "$PS_EXIT"
