#!/usr/bin/env bash
set -euo pipefail

if (( $# < 3 || $# > 4 )); then
    echo "Usage: $0 <binary-path> <out-dir> <arch> [version]" >&2
    exit 2
fi

BINARY_PATH="$1"
OUT_DIR="$2"
ARCH="$3"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BASE_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
BASE_VERSION="${BASE_VERSION:-0.1.0}"

if (( $# == 4 )) && [[ -n "$4" ]]; then
    VERSION="$4"
else
    TAG="$(git -C "$ROOT" describe --tags --exact-match HEAD 2>/dev/null || true)"
    if [[ "$TAG" == v* ]]; then
        VERSION="${TAG#v}"
    else
        COUNT="$(git -C "$ROOT" rev-list --count HEAD 2>/dev/null || true)"
        SHA="$(git -C "$ROOT" rev-parse --short=7 HEAD 2>/dev/null || true)"
        if [[ -n "$COUNT" && -n "$SHA" ]]; then
            VERSION="${BASE_VERSION}-b${COUNT}-${SHA}"
        else
            VERSION="$BASE_VERSION"
        fi
    fi
fi

if [[ ! -f "$BINARY_PATH" ]]; then
    echo "Missing binary: $BINARY_PATH" >&2
    exit 1
fi

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

PKG_DIR="$STAGE_DIR/Simpul-${VERSION}-linux-${ARCH}"
mkdir -p "$PKG_DIR" "$OUT_DIR"

cp "$BINARY_PATH" "$PKG_DIR/simpul"
chmod +x "$PKG_DIR/simpul"
cp "$ROOT/apps/desktop/assets/io.github.frsswq.simpul.desktop" "$PKG_DIR/io.github.frsswq.simpul.desktop"
cp "$ROOT/apps/desktop/assets/icons/simpul.svg" "$PKG_DIR/simpul.svg"
if [[ -f "$ROOT/apps/desktop/assets/fonts/LICENSE.txt" ]]; then
    cp "$ROOT/apps/desktop/assets/fonts/LICENSE.txt" "$PKG_DIR/Inter-LICENSE.txt"
fi

cat <<'INSTALL' > "$PKG_DIR/install.sh"
#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/scalable/apps"
cp "$HERE/simpul" "$HOME/.local/bin/simpul"
chmod +x "$HOME/.local/bin/simpul"
cp "$HERE/simpul.svg" "$HOME/.local/share/icons/hicolor/scalable/apps/simpul.svg"
sed "s|^Exec=simpul|Exec=$HOME/.local/bin/simpul|" "$HERE/io.github.frsswq.simpul.desktop" \
    > "$HOME/.local/share/applications/io.github.frsswq.simpul.desktop"
echo "Installed Simpul to $HOME/.local/bin/simpul"
INSTALL
chmod +x "$PKG_DIR/install.sh"

TAR_NAME="Simpul-${VERSION}-linux-${ARCH}.tar.gz"
TAR_PATH="$OUT_DIR/$TAR_NAME"
rm -f "$TAR_PATH"
tar -czf "$TAR_PATH" -C "$STAGE_DIR" "Simpul-${VERSION}-linux-${ARCH}"

(
    cd "$OUT_DIR"
    sha256sum "$TAR_NAME" > "SHA256SUMS-linux-${ARCH}.txt"
)
