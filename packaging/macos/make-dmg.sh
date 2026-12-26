#!/usr/bin/env bash
# Put a finished Perdeon.app into a disk image that opens as an installation window: drag Perdeon
# onto Applications. Runs on macOS only and does not touch Finder.
#
#   packaging/macos/make-dmg.sh PERDEON_APP OUTPUT_DMG
set -euo pipefail

APP="$(cd "${1:?usage: make-dmg.sh PERDEON_APP OUTPUT_DMG}" && pwd)"
DMG="${2:?usage: make-dmg.sh PERDEON_APP OUTPUT_DMG}"
HERE="$(cd "$(dirname "$0")" && pwd)/dmg"
VENV="$(mktemp -d)"
trap 'rm -rf "$VENV"' EXIT

python3 -m venv "$VENV"
"$VENV/bin/pip" install --quiet --disable-pip-version-check --no-deps --require-hashes \
    -r "$HERE/requirements.txt"
rm -f "$DMG"
"$VENV/bin/dmgbuild" -s "$HERE/settings.py" -D app="$APP" -D here="$HERE" "Perdeon" "$DMG"
hdiutil verify -quiet "$DMG"
echo "Built: $DMG"
