#!/usr/bin/env bash
# Smoke-test a finished Linux or macOS kit exactly as a tester receives it: unpack the archive into
# a folder with a space and Turkish letters in its name, then use the launchers.
#
#   packaging/rc/smoke-kit.sh KIT_ARCHIVE [REPORT_DIR]
#
# CHANGES THE DISPLAY LAYOUT of the current session. It therefore refuses to run outside CI or a
# container unless PERDEON_SMOKE_ALLOW_LAYOUT_CHANGE=1 is set.
# A stage that refuses to start because the machine has too few displays (exit code 3) is reported
# as "refused", never as passed. Exit codes: 0 ok, 1 a check failed, 2 usage or refused.
set -euo pipefail

ARCHIVE="${1:-}"
REPORT_DIR="${2:-}"
if [[ ! -f "$ARCHIVE" ]]; then
    echo "Usage: $0 KIT_ARCHIVE [REPORT_DIR]" >&2
    exit 2
fi
if [[ "${CI:-}" != true && ! -f /.dockerenv && ! -f /run/.containerenv &&
    "${PERDEON_SMOKE_ALLOW_LAYOUT_CHANGE:-}" != 1 ]]; then
    echo "Refused: this test changes the display layout. Run it in CI or in a container." >&2
    exit 2
fi

HERE="$(cd "$(dirname "$0")" && pwd)"
ARCHIVE="$(cd "$(dirname "$ARCHIVE")" && pwd)/$(basename "$ARCHIVE")"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
FAILED=0
export PERDEON_KIT_NO_PAUSE=1

# step NAME ALLOWED_CODES COMMAND... — run a command and judge its exit code.
step() {
    local name="$1" allowed="$2" code=0
    shift 2
    echo "::group::$name"
    "$@" </dev/null || code=$?
    echo "::endgroup::"
    if [[ " $allowed " != *" $code "* ]]; then
        echo "::error::$name: exit code $code (expected: $allowed)"
        FAILED=1
    elif [[ $code -eq 3 ]]; then
        echo "::warning::$name: refused on this machine (exit code 3); nothing was proven"
    else
        echo "ok: $name (exit code $code)"
    fi
}

# stage KIND NAME ALLOWED_CODES LAUNCHER [ARGS...] — run a launcher, then tell from its report how
# much was really checked: a virtual machine with one display skips most of the layout checks.
stage() {
    local kind="$1" report
    shift
    step "$@"
    report="$(find "$KIT/raporlar" -type f -name "perdeon-qa-$kind-*.json")"
    if [[ ! -f "$report" ]]; then
        echo "::error::$1: no report in raporlar/"
        FAILED=1
        return
    fi
    count() { grep -c "\"status\": \"$1\"" "$report" || true; }
    echo "checks ($kind): $(count pass) passed, $(count fail) failed, $(count skip) skipped"
}

UNPACKED="$WORK/Perdeon Deneme Şİğ"
mkdir "$UNPACKED"
case "$ARCHIVE" in
    *.tar.gz) tar -xzf "$ARCHIVE" -C "$UNPACKED" ;;
    # ditto is what Finder uses for a double-clicked ZIP file.
    *.zip) ditto -x -k "$ARCHIVE" "$UNPACKED" ;;
esac
KIT="$(find "$UNPACKED" -mindepth 1 -maxdepth 1 -type d)"
EXT="sh"
[[ -d "$KIT/Perdeon.app" ]] && EXT="command"

# A kit needs no Python; only this check of the packaging does.
if command -v python3 >/dev/null 2>&1; then
    step "kit matches its manifest" 0 python3 "$HERE/kit.py" verify "$KIT"
fi
if [[ "$EXT" == command ]]; then
    step "app signature is valid after unpacking" 0 codesign --verify --deep --strict "$KIT/Perdeon.app"
    step "perdeon-qa signature is valid after unpacking" 0 codesign --verify --strict "$KIT/bin/perdeon-qa"
fi
step "rescue tool self-test" "0 3" bash "$KIT/rescue/perdeon-rescue.sh" selftest
stage readonly "stage 1, read-only" 0 "$KIT/1-SALT-OKUNUR-TEST.$EXT"
stage layout "stage 2, display layout" "0 3" "$KIT/2-EKRAN-DUZENI-TESTI.$EXT" --non-interactive --yes-change-layout
stage pointer "stage 3, pointer" "0 3" "$KIT/3-IMLEC-TESTI.$EXT" --non-interactive --yes-change-layout

if [[ -n "$REPORT_DIR" ]]; then
    mkdir -p "$REPORT_DIR"
    find "$KIT/raporlar" -type f -exec cp {} "$REPORT_DIR/" \;
fi

# The rescue launcher has to work when nothing else in the kit does.
rm -rf "${KIT:?}/bin" "$KIT/Perdeon.app"
step "stage 1 explains missing files" 1 "$KIT/1-SALT-OKUNUR-TEST.$EXT"
step "rescue launcher without bin/" "0 3" "$KIT/0-KURTARMA.$EXT"
rm -rf "$KIT/rescue"
step "rescue launcher explains missing files" 1 "$KIT/0-KURTARMA.$EXT"

exit "$FAILED"
