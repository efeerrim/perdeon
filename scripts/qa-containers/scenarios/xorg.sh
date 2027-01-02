#!/usr/bin/env bash
# Real Xorg with the dummy driver: several connected RandR outputs and a real window manager.
# shellcheck source=scripts/qa-containers/scenarios/lib.sh
. "$(dirname "$0")/lib.sh"

XORG_PID=

xorg_start() {
    cat >/tmp/xorg.conf <<'EOF'
Section "ServerFlags"
  Option "AutoAddDevices" "false"
  Option "AutoAddGPU" "false"
EndSection
Section "Device"
  Identifier "dummy"
  Driver "dummy"
  VideoRam 256000
EndSection
Section "Screen"
  Identifier "screen"
  Device "dummy"
  DefaultDepth 24
EndSection
EOF
    Xorg :20 -config /tmp/xorg.conf -logfile "$OUT/xorg.log" -noreset -nolisten tcp \
        >/dev/null 2>&1 &
    XORG_PID=$!
    export DISPLAY=:20
    wait_for 10 xrandr --current || { echo "Xorg did not start" >&2; exit 1; }
    local mode output
    xrandr --newmode 1920x1080_60 148.50 1920 2008 2052 2200 1080 1084 1089 1125
    xrandr --newmode 1920x1080_30 74.25 1920 2008 2052 2200 1080 1084 1089 1125
    xrandr --newmode 1280x720_60 74.25 1280 1390 1430 1650 720 725 730 750
    xrandr --newmode 1280x720_50 74.25 1280 1720 1760 1980 720 725 730 750
    for output in DUMMY0 DUMMY1 DUMMY2; do
        for mode in 1920x1080_60 1920x1080_30 1280x720_60 1280x720_50; do
            xrandr --addmode "$output" "$mode"
        done
    done
    case ${TARGET:-xorg} in
        *xfwm4) xfwm4 >"$OUT/xfwm4.log" 2>&1 & WM=Xfwm4 ;;
        *muffin) LIBGL_ALWAYS_SOFTWARE=1 muffin >"$OUT/muffin.log" 2>&1 & WM=Muffin ;;
        *) openbox --sm-disable >/dev/null 2>&1 & WM=Openbox ;;
    esac
    wait_for 15 wm_ready || { echo "$WM did not start" >&2; exit 1; }
    sleep "${SETTLE:-2}"
}

xorg_kill() {
    kill -9 "$XORG_PID"
    wait "$XORG_PID" 2>/dev/null
    rm -f /tmp/.X20-lock /tmp/.X11-unix/X20
}

wm_ready() {
    xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id'
}

# Normalised native layout: every connected output with mode, exact rate, position and rotation.
layout() {
    xrandr --verbose --current | awk '
        / connected/ {
            sub(/ [0-9]+mm x [0-9]+mm.*/, ""); gsub(/\(0x[0-9a-f]+\) ?/, "")
            sub(/ \(normal left.*/, ""); print; next
        }
        / disconnected/ { exit }
        /\*current/ { print "  mode " $1; rate = 2; next }
        rate && --rate == 0 { print "  rate " $NF }
    '
}

shot() { import -silent -window root "$OUT/$1.png"; }
poster_windows() { xwininfo -root -tree | grep -c '"[^"]*[Pp]erdeon[^"]*"'; }
poster_window_id() { xwininfo -root -tree | grep '"[^"]*[Pp]erdeon[^"]*"' | awk '{print $1; exit}'; }
no_poster_windows() { [ "$(poster_windows)" = 0 ]; }
pointer() { xdotool getmouselocation --shell | awk -F= '/^[XY]=/{printf "%s ", $2}'; }
inside() { # X0 Y0 X1 Y1 : pointer is inside the half-open rectangle
    local x y
    read -r x y <<<"$(pointer)"
    [ "$x" -ge "$1" ] && [ "$y" -ge "$2" ] && [ "$x" -lt "$3" ] && [ "$y" -lt "$4" ]
}

# The dummy driver marks an output as connected once it has a mode, but only a full (non --current)
# query makes the server publish that, just like a hotplug event would on real hardware.
probe_outputs() { xrandr >/dev/null; }

two_outputs() {
    set_outputs xrandr --output DUMMY2 --off --output DUMMY0 --primary --mode 1920x1080_60 \
        --pos 0x0 --rotate normal --output DUMMY1 --mode 1280x720_50 --pos 1920x200 --rotate normal
}
three_outputs() {
    set_outputs xrandr --output DUMMY0 --primary --mode 1920x1080_60 --pos 1280x0 --rotate normal \
        --output DUMMY1 --mode 1280x720_50 --pos 0x100 --rotate normal \
        --output DUMMY2 --mode 1280x720_60 --pos 3200x300 --rotate normal
}
set_outputs() {
    "$@"
    probe_outputs
    # Muffin answers every newly connected output with a layout of its own; what is set after
    # that stays, like a choice made in the display settings.
    if [ "$WM" = Muffin ]; then
        sleep 1.5
        "$@"
        sleep 1
    fi
}

xterm_x() { xwininfo -id "$(xdotool search --class xterm | tail -1)" | awk '/Absolute upper-left X/{print $4}'; }
xterm_on_primary() { [ "$(xterm_x)" -lt 1920 ]; }
# --sync waits for the move to show, which never happens when Perdeon moves the window back at once.
xterm_move() { timeout 2 xdotool search --class xterm windowmove --sync %@ "$1" "$2" 2>/dev/null; sleep 0.3; }

geometry_of() { xrandr --current | grep "^$1 " | grep -oE '[0-9]+x[0-9]+\+[0-9]+\+[0-9]+' | head -n 1; }
mode() { pd mode "$1" >"$OUT/mode.out" 2>&1; }
mirrored() { [ "$(xrandr --current | grep -c 'DUMMY[01] .*1920x1080+0+0')" = 2 ]; }
poster_painted() { shot wait && shows_poster "$OUT/wait.png" "$@"; }

sandbox
export XDG_SESSION_TYPE=x11
xorg_start
note "display server" "$(Xorg -version 2>&1 | awk '/X.Org X Server/{print $4; exit}'), WM $WM"

begin discovery
two_outputs
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]'
pd --json displays >"$OUT/displays.json"
pd --json capabilities >"$OUT/capabilities.json"
equal "displays agree with xrandr" \
    "DUMMY0 true 1920x1080+0+0 60;DUMMY1 false 1280x720+1920+200 50" \
    "$(jq -r '[.data.outputs[] | select(.connected and .geometry != null) |
        "\(.name) \(.is_primary) \(.geometry.width)x\(.geometry.height)+\(.geometry.x)+\(.geometry.y) \(.current_mode.refresh_hz | round)"]
        | join(";")' "$OUT/displays.json")"

begin poster
record_layout start
check "daemon starts" daemon_start poster
wait_for 10 poster_painted 1920 200 1280 720 a
shot poster
check_poster "poster pixels cover the secondary output" "$OUT/poster.png" 1920 200 1280 720 a
check_no_poster "primary output is not covered" "$OUT/poster.png" 0 0 1920 1080 a
record_layout poster
same_layout "starting does not change the layout" start poster
win=$(poster_window_id)
win=${win:-0x0}
xwininfo -id "$win" >"$OUT/poster-window.txt"
xprop -id "$win" >>"$OUT/poster-window.txt"
equal "poster window geometry is the output rectangle" "1280x720+1920+200" \
    "$(awk '/Absolute upper-left X/{x=$4} /Absolute upper-left Y/{y=$4} /^  Width/{w=$2}
        /^  Height/{h=$2} END{print w "x" h "+" x "+" y}' "$OUT/poster-window.txt")"
equal "poster never takes the focus" 0 \
    "$(xdotool getwindowfocus getwindowname 2>/dev/null | grep -ci perdeon)"
xterm -geometry 40x10+2100+300 -bg '#123456' -fg '#123456' -e sleep 600 &
XTERM_PID=$!
wait_for 5 xdotool search --class xterm
sleep 1
shot standard
equal "standard protection keeps applications usable above the poster" 123456 \
    "$(pixel "$OUT/standard.png" 2150 360)"

begin strict
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]' protection=strict
check "reload succeeds" pd reload
sleep 2
shot strict
check_poster "strict poster still covers the output" "$OUT/strict.png" 1920 200 1280 720 a
equal "strict protection covers the application" d02020 "$(pixel "$OUT/strict.png" 2150 360)"
xdotool windowactivate "$(xdotool search --class xterm | tail -1)" 2>/dev/null
sleep 1
shot strict-raised
equal "raising the application does not uncover it" d02020 \
    "$(pixel "$OUT/strict-raised.png" 2150 360)"
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]' protection=strict evacuate=true
pd reload >/dev/null
check "enabling evacuation alone also moves existing windows" wait_for 3 xterm_on_primary
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]'
pd reload >/dev/null
xterm_move 2200 400
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]' protection=strict evacuate=true
pd reload >/dev/null
check "switching to strict moves existing windows to the primary" wait_for 5 xterm_on_primary
sleep 1
xterm_move 2200 400
check "a window dragged onto the poster is moved back" wait_for 5 xterm_on_primary
kill "$XTERM_PID"
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]'
pd reload >/dev/null

begin pointer
equal "status reports active XFixes barriers" "true xfixes" \
    "$(status '"\(.data.jail.active) \(.data.jail.backend)"' | tr '[:upper:]' '[:lower:]' | sed 's/_.*//')"
xdotool mousemove 1800 500
for _ in 1 2 3 4 5 6 7 8; do xdotool mousemove_relative 100 0; done
sleep 0.3
check "relative motion stops at the poster output" inside 0 0 1920 1080
note "pointer after pushing right" "$(pointer)"
xdotool mousemove 2500 500
sleep 0.5
check "an absolute jump onto the poster returns to the primary" inside 0 0 1920 1080

begin mirror
check "mode mirror succeeds" mode mirror
check "secondary shows the primary area" wait_for 5 mirrored
record_layout mirror
wait_for 5 no_poster_windows
equal "poster window is gone in mirror mode" 0 "$(poster_windows)"
check "mode poster succeeds" mode poster
wait_for 10 poster_painted 1920 200 1280 720 a
record_layout returned
same_layout "return restores mode, rate, position, rotation and primary" start returned
shot returned
check_poster "poster is painted again" "$OUT/returned.png" 1920 200 1280 720 a

begin reload
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]' background=/tmp/poster-b.png
kill -HUP "$DAEMON_PID"
wait_for 10 poster_painted 1920 200 1280 720 b
shot sighup
check "daemon survives SIGHUP" daemon_alive
check_poster "SIGHUP repaints the new artwork" "$OUT/sighup.png" 1920 200 1280 720 b
echo 'not = [valid' >"$CFG"
kill -HUP "$DAEMON_PID"
sleep 1
check "a broken configuration does not stop the daemon" daemon_ready
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]'

begin double-start
timeout 10 "$PERDEON" daemon --config "$CFG" >"$OUT/second-daemon.log" 2>&1
second=$?
check "second daemon refuses to start" [ "$second" -ne 0 -a "$second" -ne 124 ]
check "first daemon keeps working" daemon_ready
check "refusal names the running instance" grep -qiE 'zaten|already' "$OUT/second-daemon.log"
isolation_case

begin quit
check "quit succeeds" pd quit
daemon_reap
equal "daemon exits with 0" 0 "$DAEMON_RC"
wait_for 5 no_poster_windows
equal "no window is left behind" 0 "$(poster_windows)"
check "IPC socket is removed" [ ! -e "$PERDEON_IPC_ENDPOINT" ]
record_layout quit
same_layout "quit leaves the original layout" start quit
xdotool mousemove 1800 500
for _ in 1 2 3 4 5 6 7 8; do xdotool mousemove_relative 100 0; done
check "pointer is free after quit" inside 1920 200 3200 920

for sig in TERM INT; do
    begin "signal-$sig"
    daemon_reset
    two_outputs
    daemon_start "sig$sig"
    mode mirror
    wait_for 5 mirrored
    daemon_signal "$sig"
    equal "SIG$sig exits with 0" 0 "$DAEMON_RC"
    record_layout "sig$sig"
    same_layout "SIG$sig in mirror mode restores the layout" start "sig$sig"
done

begin watchdog
daemon_reset
two_outputs
write_config protection=strict
unset PERDEON_EXTERNAL_SUPERVISOR
daemon_start watchdog
check "strict poster is visible before a crash" wait_for 10 poster_painted 1920 200 1280 720 a
guard=$(pgrep -P "$DAEMON_PID" -x perdeon | head -1)
if [ -n "$guard" ]; then
    # Freeze takeover to distinguish an already mapped background from a quick restart.
    kill -STOP "$guard"
    kill -KILL "$DAEMON_PID"
    wait "$DAEMON_PID" 2>/dev/null
    sleep .3
    shot watchdog
    kill -CONT "$guard"
    equal "black fallback covers the entire poster" 0 \
        "$(magick "$OUT/watchdog.png" -crop 1280x720+1920+200 -format '%[fx:maxima]' info:)"
    check "watchdog takes over IPC" wait_for 10 daemon_ready
    equal "automation stays off after a crash" false "$(status .data.auto)"
    check "poster returns" wait_for 10 poster_painted 1920 200 1280 720 a
    check "clean quit after takeover" pd quit
    DAEMON_PID=
else
    fail "no independent watchdog"
    pd quit
fi
export PERDEON_EXTERNAL_SUPERVISOR=1

begin crash
daemon_reset
two_outputs
daemon_start crash-before
mode mirror
wait_for 5 mirrored
kill -9 "$DAEMON_PID"
wait "$DAEMON_PID" 2>/dev/null
check "layout is still mirrored after kill -9" mirrored
check "daemon starts again" daemon_start crash-after
sleep 1
record_layout crash
same_layout "restart restores the layout from the snapshot" start crash
equal "restart returns to poster mode" poster "$(status .data.mode)"

begin server-death
xorg_kill
daemon_reap
check "daemon exits by itself with an error" [ "$DAEMON_RC" -ne 0 -a "$DAEMON_RC" -ne 124 ]
note "exit status after X server death" "$DAEMON_RC"
daemon_reset

begin rotation
xorg_start
two_outputs
if xrandr --output DUMMY1 --rotate left 2>/dev/null; then
    record_layout rotated
    daemon_start rotation
    wait_for 10 poster_painted 1920 200 720 1280 a
    shot rotation
    check_poster "poster covers the rotated output upright" "$OUT/rotation.png" 1920 200 720 1280 a
    mode mirror
    sleep 1
    mode poster
    sleep 1
    record_layout rotated-returned
    same_layout "return restores the rotation" rotated rotated-returned
    pd quit >/dev/null
    daemon_reap
else
    skip "rotation" "dummy driver rejected --rotate"
fi

begin left-of-primary
daemon_reset
xrandr --output DUMMY1 --rotate normal --mode 1280x720_60 --pos 0x180 \
    --output DUMMY0 --primary --mode 1920x1080_60 --pos 1280x0
record_layout left
write_config
daemon_start left
wait_for 10 poster_painted 0 180 1280 720 a
shot left
check_poster "automatic roles follow the RandR primary" "$OUT/left.png" 0 180 1280 720 a
mode mirror
sleep 1
mode poster
sleep 1
record_layout left-returned
same_layout "return keeps the secondary on the left" left left-returned
pd quit >/dev/null
daemon_reap

begin enforced-mode
daemon_reset
record_layout enforced # the outputs as they are, with the mode that is asked for
xrandr --output DUMMY1 --mode 1280x720_50
record_layout enforced-before
write_config restore=1280x720@60
daemon_start enforced
sleep 2
record_layout enforced-started
same_layout "a configured mode is set without moving the outputs" enforced enforced-started
pd quit >/dev/null
daemon_reap
record_layout enforced-quit
same_layout "quit puts the previous mode back" enforced-before enforced-quit

begin no-primary
daemon_reset
two_outputs
xrandr --noprimary
write_config
daemon_start no-primary
wait_for 10 poster_painted 1920 200 1280 720 a
# Judged by the positions alone, the other output would be the primary from now on.
xrandr --output DUMMY1 --pos 0x0 --output DUMMY0 --pos 1280x0
check "the poster moves with its output" wait_for 10 poster_painted 0 0 1280 720 a
shot no-primary
check_no_poster "the main monitor is not covered" "$OUT/no-primary.png" 1280 0 1920 1080 a
record_layout no-primary
mode mirror
sleep 1
mode poster
sleep 1
record_layout no-primary-returned
same_layout "return restores a layout without a primary" no-primary no-primary-returned
pd quit >/dev/null
daemon_reap

begin mirror-ended-outside
daemon_reset
two_outputs
write_config
daemon_start ended
wait_for 10 poster_painted 1920 200 1280 720 a
mode mirror
wait_for 5 mirrored
sleep 1
xrandr --output DUMMY1 --mode 1280x720_50 --pos 0x0 --output DUMMY0 --pos 1280x0
record_layout ended
check "outputs extended by the user get their poster" wait_for 10 poster_painted 0 0 1280 720 a
equal "that counts as a request for poster mode" "poster manual" \
    "$(status '"\(.data.mode) \(.data.control)"')"
sleep 3 # long enough for the periodic layout check
record_layout ended-later
same_layout "the layout chosen by the user is kept" ended ended-later
check "mode mirror mirrors them again" mode mirror
sleep 1
equal "both outputs show the primary area" "$(geometry_of DUMMY0)" "$(geometry_of DUMMY1)"
pd quit >/dev/null
daemon_reap
record_layout ended-quit
same_layout "quit returns to the layout chosen by the user" ended ended-quit

begin primary-off
daemon_reset
two_outputs
write_config 'primary="DUMMY0"' 'outputs=["DUMMY1"]'
daemon_start primary-off
wait_for 10 poster_painted 1920 200 1280 720 a
xrandr --output DUMMY0 --off --output DUMMY1 --pos 0x0
sleep 4
shot primary-off
equal "a primary switched off by the user stays off" "" "$(geometry_of DUMMY0)"
check_no_poster "the only screen left is not covered" "$OUT/primary-off.png" 0 0 1280 720 a
two_outputs
check "the poster comes back with the primary" wait_for 10 poster_painted 1920 200 1280 720 a
pd quit >/dev/null
daemon_reap

begin three-outputs
daemon_reset
three_outputs
record_layout three
write_config
daemon_start three
wait_for 10 poster_painted 3200 300 1280 720 a
shot three
check_poster "left secondary has a poster" "$OUT/three.png" 0 100 1280 720 a
check_poster "right secondary has a poster" "$OUT/three.png" 3200 300 1280 720 a
check "mode mirror succeeds" mode mirror
sleep 1
equal "all three outputs are mirrored" 3 "$(xrandr --current | grep -c '1920x1080+0+0')"
mode poster
sleep 1
record_layout three-returned
same_layout "return restores three outputs" three three-returned
write_config 'outputs=["DUMMY2"]'
pd reload >/dev/null
sleep 2
shot three-working
check_no_poster "a working output is not covered" "$OUT/three-working.png" 0 100 1280 720 a
check_poster "the selected output is covered" "$OUT/three-working.png" 3200 300 1280 720 a
xdotool mousemove 1300 500
for _ in 1 2 3 4; do xdotool mousemove_relative -- -100 0; done
check "pointer can reach the working output" inside 0 100 1280 820
mode mirror
sleep 1
record_layout three-working-mirror
equal "mirroring leaves the working output in place" "1280x720+0+100" \
    "$(xrandr --current | awk '/^DUMMY1 /{print $3}')"
mode poster
sleep 1
record_layout three-working-returned
same_layout "return restores the layout with a working output" three three-working-returned
pd quit >/dev/null
daemon_reap

begin no-common-mode
daemon_reset
xorg_kill
xorg_start # a fresh server: the third output is disconnected again, not just switched off
two_outputs
xrandr --delmode DUMMY1 1920x1080_60 --delmode DUMMY1 1920x1080_30
record_layout mixed
write_config
daemon_start mixed
mode mirror
sleep 3 # long enough for the periodic layout check to run while mirrored
note "mirrored outputs without a common mode" "DUMMY0 $(geometry_of DUMMY0), DUMMY1 $(geometry_of DUMMY1)"
mode poster
sleep 1
record_layout mixed-returned
same_layout "return restores outputs without a common mode" mixed mixed-returned
pd quit >/dev/null
daemon_reap
record_layout mixed-quit
same_layout "quit leaves outputs without a common mode alone" mixed mixed-quit
xrandr --addmode DUMMY1 1920x1080_60 --addmode DUMMY1 1920x1080_30

begin disabled-output
daemon_reset
three_outputs
xrandr --output DUMMY2 --off
record_layout disabled
before="$(geometry_of DUMMY0) $(geometry_of DUMMY1)"
write_config
daemon_start disabled
sleep 2
# Perdeon needs the output for the poster, so it is placed; the working outputs must not notice.
shot disabled-started
IFS='x+' read -r w h x y <<<"$(geometry_of DUMMY2)"
check_poster "the poster output that was off is switched on and covered" "$OUT/disabled-started.png" "$x" "$y" "$w" "$h" a
equal "working outputs stay as they were" "$before" "$(geometry_of DUMMY0) $(geometry_of DUMMY1)"
pd quit >/dev/null
daemon_reap
record_layout disabled-quit
same_layout "quit restores the layout with the output switched off" disabled disabled-quit

# A daemon started by the desktop session meets a window manager that is still starting. A cold
# font cache keeps Openbox busy for long enough to make that visible in some of the starts.
begin login-race
write_config
hidden=0
for attempt in 1 2 3 4 5 6 7 8; do
    daemon_reset
    xorg_kill
    export XDG_CACHE_HOME=$HOME/.cache-$attempt
    SETTLE=0 xorg_start
    two_outputs
    daemon_start "login-$attempt"
    if ! wait_for 5 poster_painted 1920 200 1280 720 a; then
        hidden=$((hidden + 1))
        shot "login-$attempt"
        note "start $attempt" "window $(xwininfo -id "$(poster_window_id)" | awk -F': ' '/Map State/{print $2}'), status lists '$(status '.data.poster_windows | join(",")')'"
    fi
done
equal "posters missing after 8 starts during login" 0 "$hidden"
pd quit >/dev/null
daemon_reap

begin hotplug
daemon_reset
xorg_kill
xorg_start
two_outputs
write_config
daemon_start hotplug
wait_for 10 poster_painted 1920 200 1280 720 a
set_outputs xrandr --output DUMMY2 --mode 1280x720_60 --pos 3200x0
sleep 4
shot plugged
IFS='x+' read -r w h x y <<<"$(geometry_of DUMMY2)"
check_poster "a new output gets a poster" "$OUT/plugged.png" "$x" "$y" "$w" "$h" a
equal "a new output keeps the layout it was given" 1280x720+3200+0 "$(geometry_of DUMMY2)"
xrandr --output DUMMY1 --mode 1920x1080_60 --pos 1920x0 --output DUMMY2 --pos 3840x0
sleep 3
shot resized
IFS='x+' read -r w h x y <<<"$(geometry_of DUMMY1)"
check_poster "poster follows a resolution change" "$OUT/resized.png" "$x" "$y" "$w" "$h" a
equal "a resolution chosen by the user is kept" 1920x1080 "${w}x$h"
xrandr --output DUMMY1 --off
sleep 3
equal "an output switched off while running stays off" "" "$(geometry_of DUMMY1)"
pd quit >/dev/null
daemon_reap

daemon_reset
xorg_kill
xorg_start
two_outputs
harness_case
finish
