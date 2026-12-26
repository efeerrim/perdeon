#!/usr/bin/env bash
# Wayland backends against real compositors with three virtual outputs each. Runs inside
# Dockerfile.wayland only: every compositor gets its own runtime directory and session bus.
#
#   wayland.sh sway | wlr-randr | gnome | kde | hyprland
#
# The oracle is what the compositor's own tool prints, not the rescue tool's verify.
cd "$(dirname "$0")" || exit 1
COMPOSITOR=${1:?usage: wayland.sh sway|wlr-randr|gnome|kde|hyprland}

if [ -z "${WAYLAND_TEST_INNER:-}" ]; then
    SCRATCH=$(mktemp -d)
    # No service directories: nothing gets activated on this bus behind the test's back.
    cat >"$SCRATCH/bus.conf" <<'CONF'
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth>
  <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy>
</busconfig>
CONF
    export WAYLAND_TEST_INNER=1 SCRATCH
    dbus-run-session --config-file="$SCRATCH/bus.conf" -- "$PWD/$(basename "$0")" "$COMPOSITOR"
    exit
fi

# shellcheck source=../lib.sh
. ../lib.sh
# shellcheck source=watch-scenarios.sh
. ./watch-scenarios.sh

export HOME=$SCRATCH/home XDG_STATE_HOME=$SCRATCH/state XDG_RUNTIME_DIR=$SCRATCH/run XDG_SESSION_TYPE=wayland
export WAYLAND_DISPLAY=wayland-rescue
unset DISPLAY SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE XDG_CURRENT_DESKTOP PERDEON_RESCUE_BACKEND
mkdir -p "$HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=3 WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1

json_fields() { # KEY... - keeps the layout keys of a JSON list of outputs, sorted by name
    python3 -I -c '
import json, sys
outputs = json.load(sys.stdin)
for o in sorted(outputs, key=lambda o: o["name"]):
    print(json.dumps({k: o.get(k) for k in sys.argv[1:]}, sort_keys=True))' "$@"
}

case $COMPOSITOR in
    sway)
        BACKEND=sway
        start_compositor() {
            unset WAYLAND_DISPLAY
            : >"$SCRATCH/sway.conf"
            export SWAYSOCK=$SCRATCH/run/sway.sock
            exec sway -c "$SCRATCH/sway.conf"
        }
        connect() { swaymsg -t get_version; }
        layout_now() { swaymsg -t get_outputs -r | json_fields name active rect scale transform current_mode; }
        all_on() { ! swaymsg -t get_outputs -r | json_fields active | grep -q false; }
        change() { swaymsg -- "$@" >/dev/null; }
        baseline() {
            change 'output HEADLESS-1 enable mode --custom 1920x1080@60Hz position 0 120 transform normal scale 1;
                output HEADLESS-2 enable mode --custom 1280x720@75Hz position 1920 0 transform 90 scale 1.25;
                output HEADLESS-3 enable mode --custom 1600x900@60Hz position 2496 40 transform flipped-180 scale 1'
        }
        CHANGES="off stacked mode turned alone"
        change_off() { change 'output HEADLESS-2 disable'; }
        change_stacked() { change 'output HEADLESS-2 position 0 120, output HEADLESS-3 position 0 120'; }
        change_mode() { change 'output HEADLESS-1 mode --custom 1280x1024@50Hz'; }
        change_turned() { change 'output HEADLESS-2 transform 270 scale 2; output HEADLESS-3 transform normal position 3000 0'; }
        change_alone() { change 'output HEADLESS-1 disable; output HEADLESS-2 disable'; }
        break_layout() { swaymsg -- 'output HEADLESS-1 disable; output HEADLESS-2 position 0 0 transform normal scale 1' >/dev/null; }
        ;;
    wlr-randr)
        BACKEND=wlr-randr
        start_compositor() { unset WAYLAND_DISPLAY; exec labwc; }
        connect() { WAYLAND_DISPLAY=wayland-0 wlr-randr; }
        layout_now() { wlr-randr --json | json_fields name enabled modes position transform scale; }
        all_on() { ! wlr-randr --json | json_fields enabled | grep -q false; }
        change() { wlr-randr "$@"; }
        baseline() {
            change --output HEADLESS-1 --on --custom-mode 1920x1080@60 --pos 0,120 --transform normal --scale 1 \
                --output HEADLESS-2 --on --custom-mode 1280x720@75 --pos 1920,0 --transform 90 --scale 1.25 \
                --output HEADLESS-3 --on --custom-mode 1600x900@60 --pos 2496,40 --transform flipped-180 --scale 1
        }
        CHANGES="off stacked mode turned alone"
        change_off() { change --output HEADLESS-2 --off; }
        change_stacked() { change --output HEADLESS-2 --pos 0,120 --output HEADLESS-3 --pos 0,120; }
        change_mode() { change --output HEADLESS-1 --custom-mode 1280x1024@50; }
        change_turned() { change --output HEADLESS-2 --transform 270 --scale 2 --output HEADLESS-3 --transform normal --pos 3000,0; }
        change_alone() { change --output HEADLESS-1 --off --output HEADLESS-2 --off; }
        break_layout() { wlr-randr --output HEADLESS-1 --off --output HEADLESS-2 --pos 0,0 --transform normal --scale 1; }
        ;;
    gnome)
        BACKEND=gnome-mutter
        export XDG_CURRENT_DESKTOP=GNOME
        DISPLAY_CONFIG="--session --dest org.gnome.Mutter.DisplayConfig --object-path /org/gnome/Mutter/DisplayConfig --method org.gnome.Mutter.DisplayConfig"
        start_compositor() {
            exec mutter --headless --wayland --no-x11 --wayland-display=wayland-rescue \
                --virtual-monitor 1920x1080 --virtual-monitor 1920x1080 --virtual-monitor 1280x720
        }
        # shellcheck disable=SC2086
        connect() { gdbus call $DISPLAY_CONFIG.GetCurrentState; }
        # One logical monitor per line, sorted: Mutter lists them in whatever order they were applied.
        layout_now() {
            connect | sed -e 's/^(uint32 [0-9]*, //' -e 's/uint32 //g; s/@a{sv} //g' -e 's/(-\{0,1\}[0-9]*, -\{0,1\}[0-9]*, [0-9.]*, [0-7], /\
&/g' | sed 's/[], ]*$//' | sort
        }
        all_on() { [ "$(connect | grep -o "'is-current': <true>" | wc -l)" -eq 3 ]; }
        # shellcheck disable=SC2086
        change() { # LOGICAL_MONITORS
            gdbus call $DISPLAY_CONFIG.ApplyMonitorsConfig "$(connect | sed 's/^(uint32 \([0-9]*\).*/\1/')" 1 "$1" '{}' >/dev/null
        }
        A="[('Meta-0', '1920x1080@60.000', {})]" B="[('Meta-1', '1920x1080@60.000', {})]" C="[('Meta-2', '1280x720@60.000', {})]"
        baseline() { # a scaled display is smaller in logical layout mode and keeps its size in physical mode
            local third=2460
            connect | grep -q "'layout-mode': <uint32 1>" || third=3000
            change "[(0, 200, 1.0, 0, true, $A), (1920, 0, 2.0, 1, false, $B), ($third, 80, 1.0, 6, false, $C)]"
        }
        CHANGES="off mirror turned alone"
        change_off() { change "[(0, 0, 1.0, 0, true, $A), (1920, 0, 1.0, 0, false, $C)]"; }
        change_mirror() { change "[(0, 0, 1.0, 0, true, [('Meta-0', '1920x1080@60.000', {}), ('Meta-1', '1920x1080@60.000', {})]), (1920, 0, 1.0, 0, false, $C)]"; }
        change_turned() { change "[(0, 0, 1.0, 3, false, $A), (1080, 0, 1.0, 0, true, $B), (3000, 0, 1.0, 0, false, $C)]"; }
        change_alone() { change "[(0, 0, 1.0, 0, true, $C)]"; }
        break_layout() { # self-contained: the fake harness sources only this function
            local call="gdbus call --session --dest org.gnome.Mutter.DisplayConfig --object-path /org/gnome/Mutter/DisplayConfig --method org.gnome.Mutter.DisplayConfig"
            # shellcheck disable=SC2086
            $call.ApplyMonitorsConfig "$($call.GetCurrentState | sed 's/^(uint32 \([0-9]*\).*/\1/')" 1 \
                "[(0, 0, 1.0, 0, true, [('Meta-2', '1280x720@60.000', {})])]" '{}' >/dev/null
        }
        ;;
    kde)
        BACKEND=kde-kscreen
        export XDG_CURRENT_DESKTOP=KDE QT_QPA_PLATFORM=wayland
        start_compositor() {
            exec env -u WAYLAND_DISPLAY kwin_wayland --virtual --width 1920 --height 1080 --output-count 3 --socket wayland-rescue --no-lockscreen
        }
        # Plasma 5.27 answers before it is ready and then crashes the client: ask until it is steady.
        connect() { sleep 1; kscreen-doctor -j | grep '"name": "Virtual-2"' && sleep 1 && kscreen-doctor -j; }
        layout_now() {
            local text attempt
            for attempt in 1 2 3 4 5 6; do # Plasma 5.27's client crashes now and then
                text=$(kscreen-doctor -j 2>/dev/null) && break
                sleep "0.$attempt"
            done
            printf '%s\n' "$text" | python3 -I -c 'import json, sys; json.dump(json.load(sys.stdin)["outputs"], sys.stdout)' |
                json_fields name enabled currentModeId pos priority replicationSource rotation scale size
        }
        all_on() { ! layout_now | grep -q '"enabled": false'; }
        change() { kscreen-doctor "$@" >/dev/null; }
        baseline() {
            change output.Virtual-0.enable output.Virtual-0.mirror.none output.Virtual-0.position.0,120 output.Virtual-0.rotation.none output.Virtual-0.scale.1 output.Virtual-0.priority.1 \
                output.Virtual-1.enable output.Virtual-1.mirror.none output.Virtual-1.position.1920,0 output.Virtual-1.rotation.left output.Virtual-1.scale.1.25 output.Virtual-1.priority.2 \
                output.Virtual-2.enable output.Virtual-2.mirror.none output.Virtual-2.position.2784,40 output.Virtual-2.rotation.inverted output.Virtual-2.scale.1 output.Virtual-2.priority.3
        }
        CHANGES="off mirror turned alone"
        change_off() { change output.Virtual-1.disable; }
        change_mirror() { change output.Virtual-1.mirror.Virtual-0 output.Virtual-2.mirror.Virtual-0; }
        change_turned() { change output.Virtual-0.priority.3 output.Virtual-2.priority.1 output.Virtual-1.rotation.right output.Virtual-1.scale.2 output.Virtual-2.rotation.none output.Virtual-2.position.4000,0; }
        change_alone() { change output.Virtual-0.disable output.Virtual-1.disable; }
        break_layout() { kscreen-doctor output.Virtual-0.disable output.Virtual-1.position.0,0 output.Virtual-1.rotation.none >/dev/null; }
        ;;
    hyprland)
        # Hyprland needs a GPU: it runs as a client of headless KWin on a render node (which cannot
        # drive a display), and its own headless outputs are the ones under test.
        BACKEND=hyprland
        export HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_CRASHREPORTER=1
        start_compositor() {
            env -u WAYLAND_DISPLAY kwin_wayland --virtual --socket wayland-parent --no-lockscreen &
            until [ -S "$XDG_RUNTIME_DIR/wayland-parent" ]; do sleep 0.2; done
            echo 'hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })' >"$SCRATCH/hyprland.lua"
            WAYLAND_DISPLAY=wayland-parent exec Hyprland --config "$SCRATCH/hyprland.lua"
        }
        connect() {
            HYPRLAND_INSTANCE_SIGNATURE=$(ls "$XDG_RUNTIME_DIR/hypr") && export HYPRLAND_INSTANCE_SIGNATURE &&
                hyprctl -j monitors | grep -q WAYLAND-1 && hyprctl output create headless H-1 && hyprctl output create headless H-2
        }
        layout_now() {
            # A disabled monitor keeps reporting stale geometry; only its being off counts.
            hyprctl -j monitors all | python3 -I -c '
import json, sys
json.dump([m if not m["disabled"] else {"name": m["name"], "disabled": True} for m in json.load(sys.stdin)], sys.stdout)' |
                json_fields name disabled width height refreshRate x y scale transform mirrorOf
        }
        all_on() { ! layout_now | grep -q '"disabled": true'; }
        monitors() { hyprctl eval "$1" | grep -qx ok; }
        baseline() {
            monitors 'hl.monitor({ output = "WAYLAND-1", mode = "1280x720@60", position = "0x120", scale = 1, transform = 0 })
                hl.monitor({ output = "H-1", mode = "1280x720@75", position = "1280x0", scale = 1.25, transform = 1 })
                hl.monitor({ output = "H-2", mode = "1600x900@60", position = "1856x40", scale = 1, transform = 6 })'
        }
        CHANGES="off mirror mode turned alone"
        change_off() { monitors 'hl.monitor({ output = "H-1", disabled = true })'; }
        change_mirror() { monitors 'hl.monitor({ output = "H-2", mirror = "WAYLAND-1" })'; }
        change_mode() { monitors 'hl.monitor({ output = "H-2", mode = "1920x1200@50", position = "1856x40", scale = 1, transform = 6 })'; }
        change_turned() { monitors 'hl.monitor({ output = "H-1", mode = "1280x720@75", position = "2000x0", scale = 2, transform = 3 })'; }
        change_alone() { monitors 'hl.monitor({ output = "WAYLAND-1", disabled = true }) hl.monitor({ output = "H-1", disabled = true })'; }
        break_layout() { hyprctl eval 'hl.monitor({ output = "H-1", disabled = true }) hl.monitor({ output = "H-2", mode = "1920x1080@60", position = "0x0", scale = 1, transform = 0 })' >/dev/null; }
        ;;
    *) echo "unknown compositor: $COMPOSITOR" >&2; exit 2 ;;
esac

start_compositor >"$SCRATCH/compositor.log" 2>&1 &
SERVER=$!
trap 'kill $SERVER; wait $SERVER 2>/dev/null; rm -rf "$SCRATCH"' EXIT
[ "$COMPOSITOR" = sway ] && export SWAYSOCK=$SCRATCH/run/sway.sock
wait_for 30 connect || { echo "$COMPOSITOR did not start"; tail -n 20 "$SCRATCH/compositor.log"; exit 1; }
[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ] || WAYLAND_DISPLAY=$(cd "$XDG_RUNTIME_DIR" && ls -d wayland-[0-9])

if [ "$COMPOSITOR" = wlr-randr ] && ! wlr-randr --json >/dev/null 2>&1; then
    section "wlr-randr: version without --json"
    expect_exit 3 "refused as unsupported" "$RESCUE" snapshot --dir "$SCRATCH/old"
    expect_contains "says why" "too old" "$OUTPUT"
    summary "$COMPOSITOR live"
    exit
fi

# Compositors finish some changes after the tool returns; compare once the picture stops moving.
settled_layout() {
    local previous current=
    while :; do
        previous=$current
        current=$(layout_now)
        [ "$previous" != "$current" ] || break
        sleep 0.3
    done
    printf '%s\n' "$current"
}

if [ "$COMPOSITOR" = kde ] && ! kscreen-doctor output.Virtual-1.mirror.none >/dev/null 2>&1; then
    CHANGES=${CHANGES/mirror/}
    printf '\nkde: this kscreen-doctor cannot mirror, mirror case skipped\n'
fi

baseline || fail "baseline refused"
BASELINE=$(settled_layout)

section "$COMPOSITOR: selftest"
expect_exit 0 "selftest --apply passes" "$RESCUE" selftest --apply
expect_contains "right backend detected" "backend: $BACKEND" "$OUTPUT"
expect_equal "re-applying is exact" "$BASELINE" "$(settled_layout)"

section "$COMPOSITOR: exact restore"
for name in $CHANGES; do
    dir=$SCRATCH/$name
    expect_exit 0 "$name: snapshot" "$RESCUE" snapshot --dir "$dir"
    "change_$name" || fail "$name: the test change itself was refused"
    if [ "$BASELINE" = "$(settled_layout)" ]; then fail "$name: the change had no effect"; fi
    expect_exit 4 "$name: verify reports the difference" "$RESCUE" verify --dir "$dir"
    expect_exit 0 "$name: restore" "$RESCUE" restore --dir "$dir"
    expect_equal "$name: native layout is identical" "$BASELINE" "$(settled_layout)"
    expect_exit 0 "$name: verify" "$RESCUE" verify --dir "$dir"
done

section "$COMPOSITOR: emergency without a snapshot"
change_alone
expect_exit 0 "dark displays" "$RESCUE" emergency
if all_on; then pass "every display is on"; else fail "a display is still off" "$(layout_now)"; fi
before=$(settled_layout)
expect_exit 0 "healthy layout" "$RESCUE" emergency
expect_contains "says nothing was changed" "nothing was changed" "$OUTPUT"
expect_equal "healthy layout is left alone" "$before" "$(settled_layout)"

if [ "$COMPOSITOR" = sway ] && command -v Xwayland >/dev/null && command -v xrandr >/dev/null; then
    section "sway: XWayland is recognised without any Wayland hint in the environment"
    # shellcheck disable=SC2016 # expanded by the shell sway starts
    swaymsg exec 'sh -c "echo \$DISPLAY >'"$SCRATCH"'/x11-display"' >/dev/null
    if wait_for 5 test -s "$SCRATCH/x11-display"; then
        expect_exit 3 "refused" env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE -u SWAYSOCK DISPLAY="$(cat "$SCRATCH/x11-display")" \
            "$RESCUE" snapshot --dir "$SCRATCH/xwayland"
        expect_contains "says why" "is XWayland" "$OUTPUT"
    else
        fail "sway did not report an X11 display"
    fi
fi

if [ "$COMPOSITOR" = sway ]; then
    section "sway: display unplugged and another one plugged in"
    baseline
    expect_exit 0 "snapshot" "$RESCUE" snapshot --dir "$SCRATCH/hotplug"
    change 'output HEADLESS-1 unplug'
    change 'output HEADLESS-3 disable'
    expect_exit 0 "restore succeeds with the remaining displays" "$RESCUE" restore --dir "$SCRATCH/hotplug"
    expect_contains "says which display is missing" "HEADLESS-1: unplugged since the snapshot" "$OUTPUT"
    if all_on; then pass "the remaining displays are on"; else fail "a remaining display is off" "$(layout_now)"; fi
    expect_exit 4 "verify still reports it" "$RESCUE" verify --dir "$SCRATCH/hotplug"
    change create_output
    expect_exit 0 "a new display does not break restore" "$RESCUE" restore --dir "$SCRATCH/hotplug"
    expect_contains "says which display is new" "HEADLESS-4: on now, not present in the snapshot" "$OUTPUT"
    baseline() {
        change 'output HEADLESS-4 disable; output HEADLESS-2 enable position 0 0 transform 90 scale 1.25;
            output HEADLESS-3 enable position 576 40 transform normal scale 1'
    }
    break_layout() { swaymsg -- 'output HEADLESS-3 disable; output HEADLESS-2 position 100 0 transform normal scale 1' >/dev/null; }
fi

baseline
settled_layout >/dev/null
watch_scenarios

if [ "$COMPOSITOR" = gnome ]; then
    if [ -e "$HOME/.config/monitors.xml" ]; then fail "monitors.xml was written"; else pass "monitors.xml was never written"; fi
fi

section "$COMPOSITOR: compositor gone"
prepare_run gone
kill $SERVER
wait $SERVER 2>/dev/null
"$RESCUE" verify --dir "$RUN" >/dev/null 2>&1
code=$?
if [ $code -eq 1 ] || [ $code -eq 3 ]; then pass "verify fails cleanly (exit $code)"; else fail "verify exit $code"; fi

summary "$COMPOSITOR live"
