#!/usr/bin/env bash
# Build universal (Apple Silicon + Intel) macOS Perdeon.app and .dmg on macOS.
#
# Signing & notarization are opt-in via environment variables — this script NEVER assumes an
# Apple Developer certificate is present:
#   CODESIGN_IDENTITY="Developer ID Application: ..." (optional)
#   NOTARY_PROFILE="perdeon-notary"                   (optional; requires xcrun notarytool profile)
set -euo pipefail

if [[ -n "${NOTARY_PROFILE:-}" && -z "${CODESIGN_IDENTITY:-}" ]]; then
    echo "NOTARY_PROFILE requires a Developer ID Application signing identity." >&2
    exit 2
fi

VERSION="${1:-0.4.0-beta.1}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
DIST_DIR="$REPO_ROOT/dist/macos"
DMG_NAME="Perdeon-${VERSION}-macos-universal.dmg"
DMG_PATH="$DIST_DIR/$DMG_NAME"
STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

cd "$REPO_ROOT"
# shellcheck source=packaging/lib/release-env.sh
source packaging/lib/release-env.sh
perdeon_release_env "$REPO_ROOT" "$TARGET_DIR"
perdeon_macos_deployment_target "$REPO_ROOT"
mkdir -p "$DIST_DIR"

SLICES=()
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release --locked --bin perdeon --target "$target"
    SLICES+=("$TARGET_DIR/$target/release/perdeon")
done
lipo -create "${SLICES[@]}" -output "$STAGE_DIR/perdeon"
perdeon_check_macho "$STAGE_DIR/perdeon" arm64 x86_64

VOLUME_DIR="$STAGE_DIR/volume"
mkdir "$VOLUME_DIR"
packaging/media/build.sh "$STAGE_DIR/media" "${PERDEON_MEDIA_SOURCE_DIR:-}"
packaging/macos/make-app.sh "$STAGE_DIR/perdeon" "$VOLUME_DIR" "$VERSION" "$STAGE_DIR/media"
packaging/macos/make-dmg.sh "$VOLUME_DIR/Perdeon.app" "$DMG_PATH"

if [[ -n "${CODESIGN_IDENTITY:-}" ]]; then
    codesign --force --timestamp --sign "$CODESIGN_IDENTITY" "$DMG_PATH"
    codesign --verify --strict "$DMG_PATH"
fi
if [[ -n "${CODESIGN_IDENTITY:-}" && -n "${NOTARY_PROFILE:-}" ]]; then
    xcrun notarytool submit "$DMG_PATH" --keychain-profile "$NOTARY_PROFILE" --wait
    xcrun stapler staple "$DMG_PATH"
    xcrun stapler validate "$DMG_PATH"
    spctl --assess --type open --context context:primary-signature "$DMG_PATH"
fi
hdiutil verify -quiet "$DMG_PATH"

(cd "$DIST_DIR" && shasum -a 256 "$DMG_NAME" > "${DMG_NAME}.sha256")
echo "Built: $DMG_PATH"
