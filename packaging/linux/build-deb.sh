#!/usr/bin/env bash
# Build a Debian/Ubuntu/Linux Mint .deb package + SHA-256 checksum.
# Preserves all user configs under ~/.config/perdeon on install, upgrade, and removal.
set -euo pipefail
umask 022

VERSION="${1:-0.3.0-beta.1}"
ARCH="${2:-amd64}"
# "~" sorts a pre-release before the final version: 0.3.0 upgrades 0.3.0~beta.1. The file name keeps
# the "-", because GitHub replaces "~" in the names of downloads.
DEB_VERSION="${VERSION/-/\~}"
FILE_VERSION="${VERSION//\~/-}"
BIN_PATH="${3:-target/release/perdeon}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="${PERDEON_DIST_DIR:-$REPO_ROOT/dist/linux}"
STAGE="$DIST_DIR/perdeon_${FILE_VERSION}_${ARCH}"
DEB_NAME="perdeon_${FILE_VERSION}_${ARCH}.deb"
DEB_PATH="$DIST_DIR/$DEB_NAME"

cd "$REPO_ROOT"
if [[ ! -x "$BIN_PATH" ]]; then
    echo "Binary not found at $BIN_PATH; building release binary..."
    # shellcheck source=packaging/lib/release-env.sh
    source packaging/lib/release-env.sh
    perdeon_release_env "$REPO_ROOT"
    cargo build --release --locked --bin perdeon
fi

rm -rf "$STAGE"
mkdir -p \
    "$STAGE/DEBIAN" \
    "$STAGE/usr/bin" \
    "$STAGE/usr/lib/systemd/user" \
    "$STAGE/usr/share/applications" \
    "$STAGE/usr/share/metainfo" \
    "$STAGE/usr/share/icons/hicolor/128x128/apps" \
    "$STAGE/usr/share/doc/perdeon"

install -m 0755 "$BIN_PATH" "$STAGE/usr/bin/perdeon"
sed 's|@PERDEON_BIN@|/usr/bin/perdeon|g' contrib/perdeon.service > "$STAGE/usr/lib/systemd/user/perdeon.service"
sed 's|@PERDEON_BIN@|/usr/bin/perdeon|g' contrib/perdeon.desktop > "$STAGE/usr/share/applications/perdeon.desktop"
install -m 0644 contrib/io.github.efeerrim.perdeon.metainfo.xml "$STAGE/usr/share/metainfo/"
install -m 0644 contrib/ekran-modu-simgesi.png "$STAGE/usr/share/icons/hicolor/128x128/apps/perdeon.png"
install -m 0644 contrib/config.example.toml "$STAGE/usr/share/doc/perdeon/config.example.toml"
install -m 0644 LICENSE "$STAGE/usr/share/doc/perdeon/copyright"
install -m 0644 LICENSE-MIT "$STAGE/usr/share/doc/perdeon/LICENSE-MIT"
install -m 0644 LICENSE-APACHE "$STAGE/usr/share/doc/perdeon/LICENSE-APACHE"
install -m 0644 THIRD_PARTY_LICENSES.md "$STAGE/usr/share/doc/perdeon/THIRD_PARTY_LICENSES.md"

# Detect actual highest GLIBC_* symbol version required by the linked binary so Depends matches reality.
MIN_GLIBC="$(
    objdump -T "$STAGE/usr/bin/perdeon" 2>/dev/null \
    | grep -oE 'GLIBC_[0-9]+\.[0-9]+' \
    | sed 's/GLIBC_//' \
    | sort -V \
    | tail -n 1 || true
)"
MIN_GLIBC="${MIN_GLIBC:-2.31}"

# The settings window loads its graphics libraries at run time, so the linker does not reveal them.
# They are recommended, not required: daemon, CLI and MCP server work on machines without them.
INSTALLED_KB=$(du -sk "$STAGE/usr" | awk '{print $1}')
cat > "$STAGE/DEBIAN/control" <<EOF
Package: perdeon
Version: ${DEB_VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_KB}
Depends: libc6 (>= ${MIN_GLIBC}), libgcc-s1
Recommends: libegl1, libgl1, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Maintainer: Perdeon Contributors <noreply@github.com>
Homepage: https://github.com/efeerrim/perdeon
Description: show a poster on your second screen
 Perdeon shows a poster on the screen that faces other people and shares your
 own screen only when you want it to, by hand or while a chosen program is open.
 It comes with a window, a command line and a local MCP server.
EOF

# Removing the package ends the running service, so no poster stays on the screen without a program.
# Settings and posters in the home folders are never touched, not even by "purge".
cat > "$STAGE/DEBIAN/prerm" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = remove ] && [ -d /run/systemd/system ] && command -v deb-systemd-invoke >/dev/null; then
    deb-systemd-invoke --user stop perdeon.service >/dev/null 2>&1 || true
fi
EOF
chmod 0755 "$STAGE/DEBIAN/prerm"

# xz on purpose: Ubuntu's default (zstd) cannot be installed on Debian 11.
dpkg-deb --root-owner-group -Zxz --build "$STAGE" "$DEB_PATH"
rm -rf "$STAGE"
(cd "$DIST_DIR" && sha256sum "$DEB_NAME" > "${DEB_NAME}.sha256")
echo "Built: $DEB_PATH (libc6 >= ${MIN_GLIBC})"
