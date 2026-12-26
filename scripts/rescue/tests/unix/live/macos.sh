#!/usr/bin/env bash
# macOS backend against a real WindowServer.
#
# MUTATING: switches the main display to another mode for this login session and expects the rescue
# tool to bring the original one back. Meant for disposable CI machines, so it refuses to start
# elsewhere unless --allow-display-changes is given. Needs clang and python3.
#
# Exit codes: 0 all checks passed, 1 a check failed, 2 refused, 3 nothing proven because the
# display offers a single mode. Never treat 3 as success.

LIVE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=../lib.sh
. "$LIVE/../lib.sh"
# shellcheck source=watch-scenarios.sh
. "$LIVE/watch-scenarios.sh"

if [ "${CI:-}" != true ] && [ "${1:-}" != --allow-display-changes ]; then
    echo "Refused: this test changes the display mode. Run it on a CI machine." >&2
    exit 2
fi

SCRATCH=$(mktemp -d "${TMPDIR:-/tmp}/perdeon-rescue-live.XXXXXX")
ORIGINAL=""
clean_up() {
    [ -z "$ORIGINAL" ] || [ "$ORIGINAL" = "$(layout_now)" ] || "$RESCUE" restore --dir "$SCRATCH/basic"
    rm -rf "$SCRATCH"
}
trap clean_up EXIT
export PERDEON_RESCUE_LANG=en
mkdir -p "$SCRATCH/bin"

# The mode is changed and read by a program of its own: the rescue tool must not grade itself.
export DISPLAY_MODE=$SCRATCH/bin/display-mode
clang -Wall -Wextra -Werror -framework CoreGraphics -framework CoreFoundation -x c -o "$DISPLAY_MODE" - <<'C' || exit 1
#include <CoreGraphics/CoreGraphics.h>
#include <stdio.h>
#include <string.h>

static void print_mode(CGDisplayModeRef mode) {
    printf("%zux%zu %zux%zu px %.2f Hz mode %d\n", CGDisplayModeGetWidth(mode), CGDisplayModeGetHeight(mode),
           CGDisplayModeGetPixelWidth(mode), CGDisplayModeGetPixelHeight(mode), CGDisplayModeGetRefreshRate(mode),
           CGDisplayModeGetIODisplayModeID(mode));
}

static int apply(CGDirectDisplayID display, CGDisplayModeRef mode) {
    CGDisplayConfigRef change;
    if (CGBeginDisplayConfiguration(&change) != kCGErrorSuccess) return 0;
    if (CGConfigureDisplayWithDisplayMode(change, display, mode, NULL) != kCGErrorSuccess) {
        CGCancelDisplayConfiguration(change);
        return 0;
    }
    return CGCompleteDisplayConfiguration(change, kCGConfigureForSession) == kCGErrorSuccess;
}

int main(int argc, char **argv) {
    CGDirectDisplayID display = CGMainDisplayID();
    CGDisplayModeRef current = CGDisplayCopyDisplayMode(display);
    if (!current) return 1;
    if (argc < 2 || strcmp(argv[1], "other") != 0) {
        print_mode(current);
        return 0;
    }
    CFArrayRef modes = CGDisplayCopyAllDisplayModes(display, NULL);
    for (CFIndex i = 0; modes && i < CFArrayGetCount(modes); i++) {
        CGDisplayModeRef mode = (CGDisplayModeRef)CFArrayGetValueAtIndex(modes, i);
        if (!CGDisplayModeIsUsableForDesktopGUI(mode)) continue;
        if (CGDisplayModeGetWidth(mode) < 800 || CGDisplayModeGetHeight(mode) < 600) continue;
        if (CGDisplayModeGetWidth(mode) == CGDisplayModeGetWidth(current) &&
            CGDisplayModeGetHeight(mode) == CGDisplayModeGetHeight(current)) continue;
        if (apply(display, mode)) {
            print_mode(mode);
            return 0;
        }
    }
    return 3;
}
C

# Stands in for the test daemon. A copied bash does that job on Linux; macOS may refuse to run
# copies of its own binaries.
clang -Wall -Wextra -Werror -x c -o "$SCRATCH/bin/perdeon" - <<'C' || exit 1
#include <signal.h>
#include <unistd.h>

int main(int argc, char **argv) {
    (void)argv;
    if (argc > 1) signal(SIGTERM, SIG_IGN);
    for (;;) pause();
}
C

start_fake_daemon() { # stubborn|polite
    if [ "$1" = stubborn ]; then "$SCRATCH/bin/perdeon" stubborn & else "$SCRATCH/bin/perdeon" & fi
    DAEMON=$!
    echo "$DAEMON" >"$RUN/daemon.pid"
}

process_is_gone() { ! kill -0 "$1" 2>/dev/null || ps -o stat= -p "$1" | grep -q '^Z'; }

layout_now() { "$DISPLAY_MODE"; }
break_layout() { "$DISPLAY_MODE" other; }

ORIGINAL=$(layout_now)
section "snapshot, verify, restore (starting mode: $ORIGINAL)"
RUN=$SCRATCH/basic
expect_exit 0 "selftest, current layout re-applied" "$RESCUE" selftest --apply
expect_exit 0 "snapshot" "$RESCUE" snapshot --dir "$RUN"
expect_exit 0 "verify right after the snapshot" "$RESCUE" verify --dir "$RUN"

CHANGED=$(break_layout)
case $? in
    0) printf '  the mode is now %s\n' "$CHANGED" ;;
    3) echo "NOT EXECUTED: this display offers no second usable mode, nothing was proven."; exit 3 ;;
    *) fail "the display mode could not be changed"; summary macos; exit 1 ;;
esac
if [ "$ORIGINAL" = "$(layout_now)" ]; then fail "the display really changed"; else pass "the display really changed"; fi
expect_exit 4 "verify notices the changed mode" "$RESCUE" verify --dir "$RUN"
expect_exit 0 "restore" "$RESCUE" restore --dir "$RUN"
expect_equal "the original mode is back" "$ORIGINAL" "$(layout_now)"
expect_exit 0 "verify after the restore" "$RESCUE" verify --dir "$RUN"

watch_scenarios

expect_equal "the original mode is active at the end" "$ORIGINAL" "$(layout_now)"
summary "macos (real WindowServer)"
