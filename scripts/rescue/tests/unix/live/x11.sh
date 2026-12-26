#!/usr/bin/env bash
# X11 backend against a real Xorg with several RandR outputs. Runs inside Dockerfile.x11 only: it
# starts its own server on a private display number and never looks at DISPLAY from outside.
# The oracle is the raw `xrandr --verbose` text, not the tool's own verify.
cd "$(dirname "$0")" || exit 1
# shellcheck source=../lib.sh
. ../lib.sh
# shellcheck source=watch-scenarios.sh
. ./watch-scenarios.sh

SCRATCH=$(mktemp -d)
export HOME=$SCRATCH/home XDG_STATE_HOME=$SCRATCH/state DISPLAY=:97
unset WAYLAND_DISPLAY XDG_SESSION_TYPE DBUS_SESSION_BUS_ADDRESS XAUTHORITY
mkdir -p "$HOME"

Xorg "$DISPLAY" -config "$PWD/xorg-dummy.conf" -noreset -logfile "$SCRATCH/xorg.log" >/dev/null 2>&1 &
XORG=$!
trap 'kill $XORG; rm -rf "$SCRATCH"' EXIT
wait_for 15 xrandr --query || { tail -n 20 "$SCRATCH/xorg.log"; exit 1; }

layout_now() { xrandr --query --verbose | grep -v '^[[:space:]]*Timestamp:'; }

xrandr --newmode P1080 148.50 1920 2008 2052 2200 1080 1084 1089 1125 +hsync +vsync
xrandr --newmode P1080-50 148.50 1920 2448 2492 2640 1080 1084 1089 1125 +hsync +vsync
xrandr --newmode P720 74.25 1280 1390 1430 1650 720 725 730 750 +hsync +vsync
for output in DUMMY0 DUMMY1 DUMMY2 DUMMY3; do
    for mode in P1080 P1080-50 P720; do xrandr --addmode $output $mode; done
done

# Every property the tool promises to keep, spread over four outputs (DUMMY3 is connected but off).
# 1.41 is a scale xrandr prints rounded down, which drifts by one step when it is fed back naively.
baseline() {
    xrandr --output DUMMY0 --mode P1080-50 --pos 0x120 --rotate normal --reflect normal --transform none --panning 0x0 --primary \
        --output DUMMY1 --mode P720 --pos 1920x0 --rotate left --reflect x --scale 1.41x1.41 --panning 0x0 \
        --output DUMMY2 --mode P1080 --pos 2880x64 --rotate inverted --reflect y --transform none --panning 0x0 \
        --output DUMMY3 --mode P720 --pos 0x0 --rotate normal --reflect normal --transform none --panning 0x0
    xrandr --output DUMMY3 --off --fb 5000x2000
}

section "selftest"
baseline
BASELINE=$(layout_now)
expect_exit 0 "selftest passes" "$RESCUE" selftest
expect_contains "selftest names the backend" "backend: x11-xrandr" "$OUTPUT"
expect_equal "selftest changes nothing" "$BASELINE" "$(layout_now)"
expect_exit 0 "selftest --apply passes" "$RESCUE" selftest --apply
expect_equal "re-applying is exact" "$BASELINE" "$(layout_now)"

section "exact restore"
restores_after() { # NAME XRANDR_ARGUMENTS...
    local name=$1 dir=$SCRATCH/exact-$1
    shift
    expect_exit 0 "$name: snapshot" "$RESCUE" snapshot --dir "$dir"
    xrandr "$@" || fail "$name: the test change itself was refused"
    if [ "$BASELINE" = "$(layout_now)" ]; then fail "$name: the change had no effect"; fi
    expect_exit 4 "$name: verify reports the difference" "$RESCUE" verify --dir "$dir"
    expect_exit 0 "$name: restore" "$RESCUE" restore --dir "$dir"
    expect_equal "$name: native layout is identical" "$BASELINE" "$(layout_now)"
    expect_exit 0 "$name: verify" "$RESCUE" verify --dir "$dir"
}
restores_after mirror --output DUMMY1 --mode P1080-50 --pos 0x120 --rotate normal --reflect normal --transform none \
    --output DUMMY2 --mode P1080-50 --pos 0x120 --rotate normal --reflect normal
restores_after secondary-off --output DUMMY1 --off
restores_after primary-off --output DUMMY0 --off --output DUMMY1 --primary --output DUMMY2 --off
restores_after everything-off-but-spare --output DUMMY0 --off --output DUMMY1 --off --output DUMMY2 --off --output DUMMY3 --mode P720 --pos 0x0
restores_after refresh-only --output DUMMY0 --mode P1080
restores_after position-only --output DUMMY2 --pos 2900x64
restores_after rotation --output DUMMY1 --rotate right --reflect normal --output DUMMY2 --rotate normal --reflect xy
restores_after scale --output DUMMY1 --transform none --output DUMMY0 --scale 0.75x0.75
restores_after no-primary --noprimary
restores_after panning --output DUMMY0 --panning 2400x1400+0+120
restores_after framebuffer --fb 6000x3000

section "layouts with panning and without a primary"
xrandr --noprimary --output DUMMY0 --panning 2200x1200+0+120/2200x1200+0+120/10/20/30/40
BASELINE=$(layout_now)
restores_after panning-back --output DUMMY0 --panning 0x0 --primary
baseline
BASELINE=$(layout_now)

section "driver refuses the combined change"
mkdir -p "$SCRATCH/picky"
cat >"$SCRATCH/picky/xrandr" <<PICKY
#!/bin/sh
count=0
for argument; do [ "\$argument" = --output ] && count=\$((count + 1)); done
if [ \$count -gt 1 ]; then echo "xrandr: Configure crtc 1 failed" >&2; exit 1; fi
exec $(command -v xrandr) "\$@"
PICKY
chmod +x "$SCRATCH/picky/xrandr"
expect_exit 0 "snapshot" "$RESCUE" snapshot --dir "$SCRATCH/picky-run"
xrandr --output DUMMY1 --off --output DUMMY2 --pos 0x0 --rotate normal --reflect normal
expect_exit 0 "restore falls back to one display at a time" env PATH="$SCRATCH/picky:$PATH" "$RESCUE" restore --dir "$SCRATCH/picky-run"
expect_contains "fallback was used" "one display at a time" "$OUTPUT"
expect_equal "native layout is identical" "$BASELINE" "$(layout_now)"

section "display unplugged since the snapshot"
# The dummy driver cannot unplug, so the snapshot is given a display that is not there any more.
"$RESCUE" snapshot --dir "$SCRATCH/unplugged" >/dev/null
state=$SCRATCH/unplugged/snapshot.native.state
sed "s/^DUMMY0	/DUMMY9	/" "$state" >"$state.new" && mv "$state.new" "$state"
xrandr --output DUMMY0 --off --output DUMMY1 --off
expect_exit 0 "restore succeeds with the remaining displays" "$RESCUE" restore --dir "$SCRATCH/unplugged"
expect_contains "says which display is missing" "DUMMY9: unplugged since the snapshot" "$OUTPUT"
expect_exit 4 "verify still reports it" "$RESCUE" verify --dir "$SCRATCH/unplugged"
expect_contains "remaining display moved to the origin and became primary" "DUMMY1 connected primary 1016x1805+0+0" "$(xrandr)"
expect_contains "relative position is kept" "DUMMY2 connected 1920x1080+960+64" "$(xrandr)"
baseline

section "snapshot rules"
expect_exit 1 "an existing snapshot is never overwritten" "$RESCUE" snapshot --dir "$SCRATCH/unplugged"
expect_exit 0 "default directory" "$RESCUE" snapshot
newest=$(ls -d "$XDG_STATE_HOME"/perdeon-test/*/)
xrandr --output DUMMY1 --off
expect_exit 4 "verify without --dir uses the newest snapshot" "$RESCUE" verify
expect_exit 0 "restore from a text console finds the recorded session" env -u DISPLAY "$RESCUE" restore
expect_equal "native layout is identical" "$BASELINE" "$(layout_now)"
expect_exit 1 "missing snapshot" "$RESCUE" restore --dir "$SCRATCH/nowhere"
expect_exit 3 "a Wayland session never falls back to xrandr" env WAYLAND_DISPLAY=wayland-9 "$RESCUE" verify --dir "$newest"

section "emergency"
rm -r "$XDG_STATE_HOME/perdeon-test"
everything_visible() { xrandr | awk '/ connected/ && !/[0-9]x[0-9]+\+/ { off = 1 } END { exit off }'; }
xrandr --output DUMMY0 --off --output DUMMY1 --off --output DUMMY3 --off --output DUMMY2 --mode P720 --pos 100x100 --rotate left
expect_exit 0 "dark displays, no snapshot" "$RESCUE" emergency
if everything_visible; then pass "every display is on"; else fail "a display is still off" "$(xrandr)"; fi
xrandr --output DUMMY1 --mode P1080 --pos 0x0 --output DUMMY2 --mode P1080 --pos 0x0 --output DUMMY0 --mode P1080 --pos 0x0
expect_exit 0 "mirrored displays, no snapshot" "$RESCUE" emergency
before=$(layout_now)
expect_exit 0 "healthy layout" "$RESCUE" emergency
expect_contains "says nothing was changed" "nothing was changed" "$OUTPUT"
expect_equal "healthy layout is left alone" "$before" "$(layout_now)"
expect_exit 0 "speaks Turkish when asked" env PERDEON_RESCUE_LANG=tr "$RESCUE" emergency
expect_contains "Turkish outcome" "hiçbir şey değiştirilmedi" "$OUTPUT"
baseline
"$RESCUE" snapshot >/dev/null
RUN=$(echo "$XDG_STATE_HOME"/perdeon-test/*)
start_fake_daemon stubborn
xrandr --output DUMMY1 --off --output DUMMY2 --off
expect_exit 0 "unfinished test: restores its snapshot" "$RESCUE" emergency
expect_equal "native layout is identical" "$BASELINE" "$(layout_now)"
if process_is_gone "$DAEMON"; then pass "leftover test daemon stopped"; else fail "leftover test daemon still running"; fi

section "processes that must survive"
sleep 300 &
BYSTANDER=$!
echo $BYSTANDER >"$RUN/daemon.pid"
"$RESCUE" emergency >/dev/null
if process_is_gone $BYSTANDER; then fail "a process that is not perdeon was killed"; else pass "a process that is not perdeon is left alone"; fi
start_fake_daemon polite
touch -d '2 hours ago' "$RUN/daemon.pid"
"$RESCUE" emergency >/dev/null
if process_is_gone "$DAEMON"; then fail "a perdeon with a recycled PID was killed"; else pass "a perdeon with a recycled PID is left alone"; fi
kill -9 $BYSTANDER "$DAEMON"

break_layout() {
    xrandr --output DUMMY1 --off --output DUMMY2 --mode P1080-50 --pos 0x120 --rotate normal --reflect normal
}
baseline
watch_scenarios

summary "x11 live"
