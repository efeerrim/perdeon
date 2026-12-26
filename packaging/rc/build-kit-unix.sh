#!/usr/bin/env bash
# Build one release-candidate test kit for Linux or macOS from the current checkout.
#
#   Linux (any distribution, through the Debian 11 container):
#     packaging/linux/run-in-glibc231.sh packaging/rc/build-kit-unix.sh linux-x86_64
#   macOS:
#     packaging/rc/build-kit-unix.sh macos-arm64
#     packaging/rc/build-kit-unix.sh macos-x86_64
#
# Output: dist/rc/Perdeon-<label>-test-<platform>.{tar.gz,zip} and its .sha256 file.
set -euo pipefail

PLATFORM="${1:-}"
case "$PLATFORM" in
    linux-x86_64) TARGET=x86_64-unknown-linux-gnu; HOST_OS=Linux ;;
    macos-arm64) TARGET=aarch64-apple-darwin; HOST_OS=Darwin; ARCH=arm64 ;;
    macos-x86_64) TARGET=x86_64-apple-darwin; HOST_OS=Darwin; ARCH=x86_64 ;;
    *)
        echo "Usage: $0 linux-x86_64 | macos-arm64 | macos-x86_64" >&2
        exit 2
        ;;
esac
if [[ "$(uname -s)" != "$HOST_OS" ]]; then
    echo "Error: the $PLATFORM kit can only be built on $HOST_OS." >&2
    exit 2
fi

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
BIN_DIR="$TARGET_DIR/$TARGET/release"

cd "$REPO_ROOT"
# shellcheck source=packaging/lib/release-env.sh
source packaging/lib/release-env.sh
perdeon_release_env "$REPO_ROOT" "$TARGET_DIR"
if [[ "$HOST_OS" == Darwin ]]; then
    perdeon_macos_deployment_target "$REPO_ROOT"
fi

cargo build --release --locked --target "$TARGET" -p perdeon --bin perdeon
cargo build --release --locked --target "$TARGET" -p perdeon-qa

if [[ "$HOST_OS" == Linux ]]; then
    perdeon_check_glibc "$BIN_DIR/perdeon"
    perdeon_check_glibc "$BIN_DIR/perdeon-qa"
    python3 packaging/rc/kit.py assemble --platform "$PLATFORM" --target "$TARGET" --bin-dir "$BIN_DIR"
    exit
fi

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT
perdeon_check_macho "$BIN_DIR/perdeon" "$ARCH"
perdeon_check_macho "$BIN_DIR/perdeon-qa" "$ARCH"
packaging/macos/make-app.sh "$BIN_DIR/perdeon" "$STAGE_DIR"
codesign --force --sign - "$BIN_DIR/perdeon-qa"
python3 packaging/rc/kit.py assemble --platform "$PLATFORM" --target "$TARGET" --bin-dir "$BIN_DIR" \
    --app "$STAGE_DIR/Perdeon.app"
