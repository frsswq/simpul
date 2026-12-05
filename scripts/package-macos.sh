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
VERSION="${4:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)}"
VERSION="${VERSION:-0.1.0}"

if [[ ! -f "$BINARY_PATH" ]]; then
    echo "Missing binary: $BINARY_PATH" >&2
    exit 1
fi

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

APP_DIR="$STAGE_DIR/Simpul.app"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources" "$OUT_DIR"

cp "$BINARY_PATH" "$APP_DIR/Contents/MacOS/simpul"
chmod +x "$APP_DIR/Contents/MacOS/simpul"

if [[ -f "$ROOT/crates/flow-app/assets/fonts/LICENSE.txt" ]]; then
    cp "$ROOT/crates/flow-app/assets/fonts/LICENSE.txt" "$APP_DIR/Contents/Resources/Inter-LICENSE.txt"
fi

cat <<PLIST > "$APP_DIR/Contents/Info.plist"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>simpul</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.frsswq.simpul</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Simpul</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$APP_DIR"
codesign --verify --deep --strict "$APP_DIR"

ZIP_PATH="$OUT_DIR/Simpul-macos-${ARCH}.zip"
DMG_PATH="$OUT_DIR/Simpul-macos-${ARCH}.dmg"
rm -f "$ZIP_PATH" "$DMG_PATH"

/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$ZIP_PATH"

DMG_STAGE="$STAGE_DIR/dmg"
mkdir -p "$DMG_STAGE"
cp -R "$APP_DIR" "$DMG_STAGE/Simpul.app"
ln -s /Applications "$DMG_STAGE/Applications"
hdiutil create -volname "Simpul" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_PATH"

(
    cd "$OUT_DIR"
    shasum -a 256 "Simpul-macos-${ARCH}.zip" "Simpul-macos-${ARCH}.dmg" > "SHA256SUMS-macos-${ARCH}.txt"
)
