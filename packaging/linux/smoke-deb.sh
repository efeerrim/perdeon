#!/usr/bin/env bash
# Prove the .deb life cycle on a clean Debian/Ubuntu: install, GUI start, upgrade, remove, purge.
# User files must survive every step. Runs as root inside a throwaway container only; needs Xvfb.
#
#   packaging/linux/smoke-deb.sh PACKAGE.deb
set -euo pipefail

DEB="${1:-}"
if [[ ! -f "$DEB" ]]; then
    echo "Usage: $0 PACKAGE.deb" >&2
    exit 2
fi
if [[ ! -f /.dockerenv && ! -f /run/.containerenv ]]; then
    echo "Refused: this test installs and removes system packages. Run it in a container." >&2
    exit 2
fi

export HOME=/root DEBIAN_FRONTEND=noninteractive
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

fail() { echo "FAILED: $*" >&2; exit 1; }
ok() { echo "ok: $*"; }

mkdir -p "$HOME/.config/perdeon" "$HOME/.local/state/perdeon" "$HOME/.local/share/perdeon"
echo '# written by the user before installation' > "$HOME/.config/perdeon/config.toml"
echo 'user state' > "$HOME/.local/state/perdeon/state.json"
echo 'user artwork' > "$HOME/.local/share/perdeon/poster.dat"
user_files() { find "$HOME/.config/perdeon" "$HOME/.local" -type f -exec sha256sum {} + | sort; }
BEFORE="$(user_files)"
check_user_files() {
    [[ "$(user_files)" == "$BEFORE" ]] || fail "user files changed after $1"
    ok "user files unchanged after $1"
}

apt-get install -y "$(realpath "$DEB")" >"$WORK/apt.log" 2>&1 || { tail -20 "$WORK/apt.log"; fail "install"; }
[[ "$(perdeon --version)" == "perdeon $(dpkg-query -W -f '${Version}' perdeon | sed 's/[-~+].*//')" ]] ||
    fail "perdeon --version does not match the package"
ok "installed $(dpkg-query -W -f '${Version}' perdeon)"
check_user_files "install"

# The settings window loads its graphics libraries at run time, so only starting it proves that the
# package pulls in everything it needs.
Xvfb :77 -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
mkdir "$WORK/gui"
code=0
env HOME="$WORK/gui" DISPLAY=:77 LIBGL_ALWAYS_SOFTWARE=1 \
    timeout 8 perdeon --config "$WORK/gui/config.toml" settings >"$WORK/gui.log" 2>&1 || code=$?
kill "$XVFB"
[[ $code -eq 124 ]] || { tail -5 "$WORK/gui.log"; fail "settings window did not stay open (exit code $code)"; }
ok "settings window opens"

# Same content, higher version: what a user gets from the next release.
dpkg-deb --raw-extract "$DEB" "$WORK/next"
sed -i 's/^Version: .*/&+upgrade1/' "$WORK/next/DEBIAN/control"
dpkg-deb --root-owner-group --build "$WORK/next" "$WORK/next.deb" >/dev/null
dpkg --install "$WORK/next.deb" >"$WORK/dpkg.log" 2>&1 || { cat "$WORK/dpkg.log"; fail "upgrade"; }
[[ "$(dpkg-query -W -f '${Version}' perdeon)" == *+upgrade1 ]] || fail "upgrade did not replace the version"
check_user_files "upgrade"

dpkg --remove perdeon >/dev/null
[[ ! -e /usr/bin/perdeon ]] || fail "the program is still there after removal"
check_user_files "remove"
dpkg --purge perdeon >/dev/null 2>&1
[[ -z "$(find /usr -path '*perdeon*' -print -quit)" ]] || fail "files left in /usr after purge"
check_user_files "purge"
echo "Debian package smoke test PASSED."
