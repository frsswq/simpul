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
BUILD_NUMBER=""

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
            BUILD_NUMBER="$COUNT"
            VERSION="${BASE_VERSION}-b${COUNT}-${SHA}"
        else
            VERSION="$BASE_VERSION"
        fi
    fi
fi

SHORT_VERSION="${VERSION%%-*}"
BUNDLE_VERSION="${BUILD_NUMBER:-$SHORT_VERSION}"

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

ICON_ICNS="$ROOT/apps/desktop/assets/icons/simpul.icns"
if [[ ! -f "$ICON_ICNS" ]]; then
    echo "Missing macOS icon bundle: $ICON_ICNS" >&2
    exit 1
fi
cp "$ICON_ICNS" "$APP_DIR/Contents/Resources/simpul.icns"

if [[ -f "$ROOT/apps/desktop/assets/fonts/LICENSE.txt" ]]; then
    cp "$ROOT/apps/desktop/assets/fonts/LICENSE.txt" "$APP_DIR/Contents/Resources/Inter-LICENSE.txt"
fi

if [[ "$ARCH" == "universal" ]]; then
    lipo "$APP_DIR/Contents/MacOS/simpul" -verify_arch arm64 x86_64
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
  <key>CFBundleIconFile</key>
  <string>simpul.icns</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.frsswq.simpul</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Simpul</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${SHORT_VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${BUNDLE_VERSION}</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>Microsoft Visio Drawing</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>vsdx</string>
      </array>
    </dict>
    <dict>
      <key>CFBundleTypeName</key>
      <string>draw.io Diagram</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>drawio</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST

# Signing modes:
# - adhoc:     no APPLE_SIGNING_IDENTITY. Local use only. Gatekeeper blocks a downloaded copy.
# - signed:    Developer ID signature without notarization. Gatekeeper still blocks a downloaded copy.
# - notarized: Developer ID signature, notarized and stapled. Opens normally after download.
SIGN_IDENTITY="${APPLE_SIGNING_IDENTITY:-}"
if [[ -z "$SIGN_IDENTITY" ]]; then
    SIGN_MODE="adhoc"
elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_PASSWORD:-}" ]]; then
    SIGN_MODE="notarized"
else
    SIGN_MODE="signed"
fi

warn() {
    if [[ -n "${GITHUB_ACTIONS:-}" ]]; then
        echo "::warning title=macOS packaging::$1"
    else
        echo "WARNING: $1" >&2
    fi
}

# Submit one file to the Apple notary service and fail when Apple does not accept it.
notarize() {
    local target="$1"
    local result_json submission_id status
    result_json="$(xcrun notarytool submit "$target" \
        --apple-id "$APPLE_ID" \
        --team-id "$APPLE_TEAM_ID" \
        --password "$APPLE_APP_PASSWORD" \
        --output-format json \
        --wait)"
    submission_id="$(plutil -extract id raw -o - - <<< "$result_json")"
    status="$(plutil -extract status raw -o - - <<< "$result_json")"
    if [[ "$status" != "Accepted" ]]; then
        echo "Notarization of $(basename "$target") ended with status: $status" >&2
        xcrun notarytool log "$submission_id" \
            --apple-id "$APPLE_ID" \
            --team-id "$APPLE_TEAM_ID" \
            --password "$APPLE_APP_PASSWORD" >&2 || true
        exit 1
    fi
}

case "$SIGN_MODE" in
    adhoc)
        warn "APPLE_SIGNING_IDENTITY is not set. The app has an ad-hoc signature and Gatekeeper blocks it after download."
        codesign --force --sign - "$APP_DIR"
        ;;
    signed | notarized)
        if [[ "$SIGN_MODE" == "signed" ]]; then
            warn "APPLE_ID, APPLE_TEAM_ID, or APPLE_APP_PASSWORD is not set. The app is signed but not notarized, and Gatekeeper blocks it after download."
        fi
        codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$APP_DIR"
        ;;
esac
codesign --verify --deep --strict --verbose=2 "$APP_DIR"

# Notarize and staple the app itself, so the zip download also opens offline on first launch.
if [[ "$SIGN_MODE" == "notarized" ]]; then
    APP_SUBMIT_ZIP="$STAGE_DIR/Simpul-notarize.zip"
    /usr/bin/ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$APP_SUBMIT_ZIP"
    notarize "$APP_SUBMIT_ZIP"
    xcrun stapler staple "$APP_DIR"
    xcrun stapler validate "$APP_DIR"
    spctl --assess --type execute --verbose=2 "$APP_DIR"
fi

ZIP_NAME="Simpul-${VERSION}-macos-${ARCH}.zip"
DMG_NAME="Simpul-${VERSION}-macos-${ARCH}.dmg"
ZIP_PATH="$OUT_DIR/$ZIP_NAME"
DMG_PATH="$OUT_DIR/$DMG_NAME"
rm -f "$ZIP_PATH" "$DMG_PATH"

/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$ZIP_PATH"

DMG_STAGE="$STAGE_DIR/dmg"
mkdir -p "$DMG_STAGE"
/usr/bin/ditto "$APP_DIR" "$DMG_STAGE/Simpul.app"
ln -s /Applications "$DMG_STAGE/Applications"
hdiutil create -volname "Simpul ${VERSION}" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_PATH"

if [[ "$SIGN_MODE" != "adhoc" ]]; then
    codesign --force --timestamp --sign "$SIGN_IDENTITY" "$DMG_PATH"
fi
if [[ "$SIGN_MODE" == "notarized" ]]; then
    notarize "$DMG_PATH"
    xcrun stapler staple "$DMG_PATH"
    xcrun stapler validate "$DMG_PATH"
    spctl --assess --type open --context context:primary-signature --verbose=2 "$DMG_PATH"
fi

(
    cd "$OUT_DIR"
    shasum -a 256 "$ZIP_NAME" "$DMG_NAME" > "SHA256SUMS-macos-${ARCH}.txt"
)
