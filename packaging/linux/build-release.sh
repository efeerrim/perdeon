#!/usr/bin/env bash
# Build the Linux release files in the CURRENT environment: .deb, GUI .tar.gz, headless .tar.gz and
# their SHA-256 files. Must run on GLIBC <= 2.31 (Debian 11); elsewhere the GLIBC check stops it.
# Normally started by build-glibc-compat.sh, which provides that environment.
set -euo pipefail

VERSION="${1:-0.4.0-beta.1}"
ARCH="${2:-amd64}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
DIST_DIR="${PERDEON_DIST_DIR:-$REPO_ROOT/dist/linux}"
BIN_PATH="$TARGET_DIR/release/perdeon"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

cd "$REPO_ROOT"
# shellcheck source=packaging/lib/release-env.sh
source packaging/lib/release-env.sh
perdeon_release_env "$REPO_ROOT" "$TARGET_DIR"
mkdir -p "$DIST_DIR"
PERDEON_MEDIA_SOURCE_ARCHIVE="$DIST_DIR/media-source.tar.gz" \
    packaging/media/build.sh "$STAGE/media" "${PERDEON_MEDIA_SOURCE_DIR:-}"
(cd "$DIST_DIR" && sha256sum media-source.tar.gz > media-source.tar.gz.sha256)
for tool in ffmpeg ffprobe ffplay; do
    perdeon_check_glibc "$STAGE/media/$tool"
done

# pack_tarball SUFFIX — archive the binary built last together with licenses and docs.
pack_tarball() {
    local name="perdeon-${VERSION}-linux-x86_64$1"
    mkdir "$STAGE/$name"
    install -m 0755 "$BIN_PATH" "$STAGE/$name/perdeon"
    cp -R "$STAGE/media" "$STAGE/$name/"
    install -m 0644 LICENSE THIRD_PARTY_LICENSES.md README.md \
        contrib/config.example.toml "$STAGE/$name/"
    perdeon_tar_gz "$DIST_DIR/$name.tar.gz" "$STAGE" "$name"
    (cd "$DIST_DIR" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
    echo "Built: $DIST_DIR/$name.tar.gz"
}

cargo build --release --locked --bin perdeon
perdeon_check_glibc "$BIN_PATH"
./packaging/linux/build-deb.sh "$VERSION" "$ARCH" "$BIN_PATH"
pack_tarball ""

cargo build --release --locked --no-default-features --bin perdeon
perdeon_check_glibc "$BIN_PATH"
pack_tarball "-headless"
