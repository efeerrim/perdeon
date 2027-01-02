#!/usr/bin/env bash
# Build a portable Linux AppImage for Perdeon (requires appimagetool in PATH).
# For widest GLIBC compatibility (e.g. Debian 11 / Ubuntu 20.04+), run this inside an older
# glibc container (such as ubuntu:20.04 or manylinux_2_28).
set -euo pipefail

VERSION="${1:-0.4.0-beta.1}"
ARCH="${2:-x86_64}"
BIN_PATH="${3:-target/release/perdeon}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="${PERDEON_DIST_DIR:-$REPO_ROOT/dist/linux}"
APPDIR="$DIST_DIR/Perdeon.AppDir"
OUT_NAME="Perdeon-${VERSION}-${ARCH}.AppImage"
OUT_IMAGE="$DIST_DIR/$OUT_NAME"

cd "$REPO_ROOT"
if [[ ! -x "$BIN_PATH" ]]; then
    # shellcheck source=packaging/lib/release-env.sh
    source packaging/lib/release-env.sh
    perdeon_release_env "$REPO_ROOT"
    cargo build --release --locked --bin perdeon
fi

rm -rf "$APPDIR"
mkdir -p \
    "$APPDIR/usr/bin" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/icons/hicolor/128x128/apps" \
    "$APPDIR/usr/share/doc/perdeon"

install -m 0755 "$BIN_PATH" "$APPDIR/usr/bin/perdeon"
if [[ -n "${PERDEON_MEDIA_DIR:-}" ]]; then
    mkdir -p "$APPDIR/usr/bin/media"
    for tool in ffmpeg ffprobe ffplay; do
        install -m 0755 "$PERDEON_MEDIA_DIR/$tool" "$APPDIR/usr/bin/media/"
    done
    for notice in NOTICE.txt FFmpeg-LGPL.txt SDL2-LICENSE.txt; do
        install -m 0644 "$PERDEON_MEDIA_DIR/$notice" "$APPDIR/usr/bin/media/"
    done
else
    PERDEON_MEDIA_SOURCE_ARCHIVE="$DIST_DIR/media-source.tar.gz" \
        packaging/media/build.sh "$APPDIR/usr/bin/media" "${PERDEON_MEDIA_SOURCE_DIR:-}"
fi
sed 's|@PERDEON_BIN@|perdeon|g' contrib/perdeon.desktop > "$APPDIR/perdeon.desktop"
cp "$APPDIR/perdeon.desktop" "$APPDIR/usr/share/applications/perdeon.desktop"
install -m 0644 contrib/ekran-modu-simgesi.png "$APPDIR/perdeon.png"
install -m 0644 contrib/ekran-modu-simgesi.png "$APPDIR/usr/share/icons/hicolor/128x128/apps/perdeon.png"
install -m 0644 LICENSE THIRD_PARTY_LICENSES.md "$APPDIR/usr/share/doc/perdeon/"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/perdeon" "$@"
EOF
chmod +x "$APPDIR/AppRun"

if command -v appimagetool >/dev/null 2>&1; then
    ARCH="$ARCH" appimagetool "$APPDIR" "$OUT_IMAGE"
    (cd "$DIST_DIR" && sha256sum "$OUT_NAME" > "${OUT_NAME}.sha256")
    echo "Built: $OUT_IMAGE"
else
    echo "AppDir prepared cleanly at $APPDIR (install appimagetool to pack .AppImage)."
fi
