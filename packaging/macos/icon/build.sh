#!/usr/bin/env bash
# Draw Perdeon.icns and the menu bar symbols from the SVG files beside this script.
#
#   packaging/macos/icon/build.sh symbols          crates/perdeon-native/assets/menubar-*.pdf
#   packaging/macos/icon/build.sh iconset DIR      DIR/Perdeon.iconset, anywhere with rsvg-convert
#   packaging/macos/icon/build.sh icns DIR         packaging/macos/Perdeon.icns from it, on macOS
#
# The results are part of the repository, so a normal build needs none of these tools.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$HERE/../../.." && pwd)"

case "${1:-}" in
    symbols)
        export SOURCE_DATE_EPOCH=315619200
        for state in poster shared; do
            rsvg-convert --format=pdf --dpi-x=72 --dpi-y=72 "$HERE/menubar-$state.svg" \
                -o "$REPO_ROOT/crates/perdeon-native/assets/menubar-$state.pdf"
        done
        ;;
    iconset)
        SET="${2:?usage: build.sh iconset DIR}/Perdeon.iconset"
        mkdir -p "$SET"
        draw() { rsvg-convert -w "$1" -h "$1" "$HERE/perdeon.svg" -o "$SET/icon_$2.png"; }
        # No pictures for 16 and 32 pixels: macOS 27 puts those on a grey plate, whatever their
        # outline is, and draws a clean small icon from the 64 pixel picture when they are missing.
        draw 64 32x32@2x
        draw 128 128x128
        draw 256 128x128@2x
        draw 256 256x256
        draw 512 256x256@2x
        draw 512 512x512
        draw 1024 512x512@2x
        ;;
    icns)
        iconutil --convert icns "${2:?usage: build.sh icns DIR}/Perdeon.iconset" \
            --output "$REPO_ROOT/packaging/macos/Perdeon.icns"
        # iconutil adds an Exif block to every picture; images here carry no metadata.
        python3 - "$REPO_ROOT/packaging/macos/Perdeon.icns" <<'PY'
import pathlib, struct, sys

def chunks(data, start, size_first):
    while start < len(data):
        if size_first:  # PNG: length of the content, name, content, checksum
            size, name = struct.unpack(">I4s", data[start:start + 8])
            size += 12
        else:  # icns: name, length of the whole entry, content
            name, size = struct.unpack(">4sI", data[start:start + 8])
        yield name, data[start:start + size]
        start += size

path = pathlib.Path(sys.argv[1])
body = b""
for name, entry in chunks(path.read_bytes(), 8, False):
    content = entry[8:]
    if content.startswith(b"\x89PNG"):
        content = content[:8] + b"".join(c for n, c in chunks(content, 8, True) if n != b"eXIf")
    body += name + struct.pack(">I", len(content) + 8) + content
path.write_bytes(b"icns" + struct.pack(">I", len(body) + 8) + body)
PY
        ;;
    *)
        sed -n '2,8p' "$0" >&2
        exit 2
        ;;
esac
