#!/usr/bin/env bash
# Assemble and sign Perdeon.app around a finished binary. Runs on macOS only.
#
#   packaging/macos/make-app.sh BINARY OUTPUT_DIR [VERSION [UNIVERSAL_MEDIA_DIR]]
#
# Signs ad hoc unless CODESIGN_IDENTITY names a certificate; a certificate is never assumed.
set -euo pipefail

BINARY="${1:?usage: make-app.sh BINARY OUTPUT_DIR [VERSION]}"
OUTPUT_DIR="${2:?usage: make-app.sh BINARY OUTPUT_DIR [VERSION]}"
VERSION="${3:-0.4.0-beta.1}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
APP_DIR="$OUTPUT_DIR/Perdeon.app"
PLIST="$APP_DIR/Contents/Info.plist"
# shellcheck source=packaging/lib/release-env.sh
source "$REPO_ROOT/packaging/lib/release-env.sh"
BUILD="$(perdeon_macos_build_number "$VERSION")"

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
install -m 0755 "$BINARY" "$APP_DIR/Contents/MacOS/perdeon"
install -m 0644 "$REPO_ROOT/packaging/macos/Info.plist" "$PLIST"
# Keep the marketing version numeric and distinguish prerelease builds in the bundle.
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString ${VERSION%%-*}" "$PLIST"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $BUILD" "$PLIST"
for resource in packaging/macos/Perdeon.icns contrib/config.example.toml LICENSE THIRD_PARTY_LICENSES.md; do
    install -m 0644 "$REPO_ROOT/$resource" "$APP_DIR/Contents/Resources/"
done

if [[ -n "${4:-}" ]]; then
    perdeon_macos_deployment_target "$REPO_ROOT"
    mkdir -p "$APP_DIR/Contents/Helpers" "$APP_DIR/Contents/Resources/media"
    for tool in ffmpeg ffprobe ffplay; do
        perdeon_check_macho "$4/$tool" arm64 x86_64
        install -m 0755 "$4/$tool" "$APP_DIR/Contents/Helpers/"
    done
    install -m 0644 "$4"/{NOTICE.txt,FFmpeg-LGPL.txt,SDL2-LICENSE.txt} "$APP_DIR/Contents/Resources/media/"
fi

# Extended attributes (Finder info, download marks) break signatures and end up in archives.
xattr -cr "$APP_DIR"
for helper in "$APP_DIR/Contents/Helpers/"*; do
    [[ -f "$helper" ]] || continue
    if [[ -n "${CODESIGN_IDENTITY:-}" ]]; then
        codesign --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$helper"
    else
        codesign --force --sign - "$helper"
    fi
done
if [[ -n "${CODESIGN_IDENTITY:-}" ]]; then
    codesign --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$APP_DIR"
else
    echo "NOTE: CODESIGN_IDENTITY unset — ad-hoc signature, not notarized."
    codesign --force --sign - "$APP_DIR"
fi
codesign --verify --deep --strict "$APP_DIR"
echo "Built: $APP_DIR"
