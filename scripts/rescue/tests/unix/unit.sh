#!/usr/bin/env bash
# Logic tests that need no display: planning from fixtures, exit codes, session detection and the
# whole macOS branch on a CoreGraphics model (fake/jxa-host.js, needs node). They prove the logic,
# not real hardware; live/ covers real servers and `perdeon-rescue.sh selftest` a real Mac.
#
# Compatible with bash 3.2. Use UNIT_SHELL=/path/to/bash to run the tool with another shell.
cd "$(dirname "$0")" || exit 1
# shellcheck source=lib.sh
. ./lib.sh
# shellcheck source=live/watch-scenarios.sh
. ./live/watch-scenarios.sh

SCRATCH=$(mktemp -d)
trap 'rm -rf "$SCRATCH"' EXIT
export HOME=$SCRATCH/home XDG_STATE_HOME=$SCRATCH/state FAKE_DIR=$SCRATCH/fake
unset DISPLAY WAYLAND_DISPLAY XDG_SESSION_TYPE XDG_CURRENT_DESKTOP SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE \
    DBUS_SESSION_BUS_ADDRESS XAUTHORITY PERDEON_RESCUE_LANG LC_ALL LC_MESSAGES
export LANG=C
mkdir -p "$HOME" "$SCRATCH/linux" "$SCRATCH/macos"

TOOL=$RESCUE
RESCUE=$SCRATCH/perdeon-rescue
printf '#!/bin/sh\nexec %s "%s" "$@"\n' "${UNIT_SHELL:-$BASH}" "$TOOL" >"$RESCUE"
chmod +x "$RESCUE"
SYSTEM_PATH=$PATH

fake_tools() { # TOOL... - only these exist besides the ordinary system
    rm -rf "$SCRATCH/linux" "$FAKE_DIR"
    mkdir -p "$SCRATCH/linux" "$FAKE_DIR"
    local tool
    for tool; do ln -s "$HERE/fake/replay" "$SCRATCH/linux/$tool"; done
    printf '#!/bin/sh\necho Linux\n' >"$SCRATCH/linux/uname"
    chmod +x "$SCRATCH/linux/uname"
    PATH=$SCRATCH/linux:$SYSTEM_PATH
}
calls() { grep -v -e ' \[-j\]' -e '^xrandr$' -e '\[--query\]' -e GetCurrentState -e NameHasOwner "$FAKE_DIR/log"; }

section "command line"
expect_exit 2 "no command" "$RESCUE"
expect_exit 2 "unknown command" "$RESCUE" explode
expect_exit 2 "unknown option" "$RESCUE" verify --verbose
expect_exit 2 "option without a value" "$RESCUE" verify --dir
expect_exit 2 "timeout must be a number" "$RESCUE" watch --dir /nowhere --pid 1 --timeout soon
expect_exit 2 "watch needs a process" "$RESCUE" watch --dir /nowhere
expect_exit 0 "help" "$RESCUE" --help

section "session detection"
fake_tools xrandr
expect_exit 3 "no graphical session" "$RESCUE" snapshot
expect_exit 3 "unknown Wayland compositor" env WAYLAND_DISPLAY=wayland-0 DISPLAY=:0 "$RESCUE" snapshot
expect_contains "names the missing tool" "wlr-randr" "$OUTPUT"
if [ -e "$FAKE_DIR/log" ]; then fail "xrandr was called in a Wayland session" "$(cat "$FAKE_DIR/log")"; else pass "xrandr is never called in a Wayland session"; fi
expect_exit 3 "Plasma without kscreen-doctor" env XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=KDE "$RESCUE" snapshot
expect_exit 3 "GNOME without its display service" env XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=ubuntu:GNOME "$RESCUE" snapshot
if [ -e "$XDG_STATE_HOME" ]; then fail "an unsupported session left files behind"; else pass "an unsupported session leaves no files behind"; fi

section "X11 planning (laptop, rotated monitor with three rates under one mode name, television off)"
fake_tools xrandr
export DISPLAY=:0
cp fixtures/xrandr-laptop-dock.txt "$FAKE_DIR/xrandr.now"
dir=$SCRATCH/x11
expect_exit 0 "snapshot" "$RESCUE" snapshot --dir "$dir"
state=$(cat "$dir/snapshot.native.state")
expect_contains "framebuffer" "fb=3360x2560" "$state"
expect_contains "exact mode among equal names" "mode=2560x1440	refresh=119.99" "$state"
expect_contains "television is known to be off" "HDMI-1	conn=1	on=0" "$state"
case $state in *"
DP-1"*) fail "a disconnected connector was recorded" "$state" ;; *) pass "a disconnected connector is not recorded" ;; esac
expect_exit 0 "verify" "$RESCUE" verify --dir "$dir"

# Everything mirrored at the wrong rate, and the server renumbered its modes after a replug.
sed -e 's/^DP-2 connected .* (0x52) left/DP-2 connected 1920x1080+0+0 (0x7c) normal/' -e 's/(0x52)/(0x72)/; s/(0x50)/(0x70)/; s/(0x54)/(0x74)/; s/(0x4c)/(0x7c)/' \
    -e 's/^eDP-1 connected primary .* (0x48)/eDP-1 connected 1920x1080+0+0 (0x4a)/' -e 's/^HDMI-1 connected/HDMI-1 connected primary 1920x1080+0+0 (0x60) normal/' \
    -e '/(0x48)/s/ \*current//' -e '/(0x72)/s/ \*current//' -e '/(0x4a) /s/-VSync$/-VSync *current/' -e '/(0x7c) /s/-VSync$/-VSync *current/' -e '/(0x60) 148/s/-VSync/-VSync *current/' \
    -e 's/current 3360 x 2560/current 1920 x 1080/' fixtures/xrandr-laptop-dock.txt >"$FAKE_DIR/xrandr.now"
cp fixtures/xrandr-laptop-dock.txt "$FAKE_DIR/xrandr.after"
expect_exit 4 "verify sees the mirrored layout" "$RESCUE" verify --dir "$dir"
: >"$FAKE_DIR/log"
expect_exit 0 "restore" "$RESCUE" restore --dir "$dir"
expect_equal "one xrandr transaction with the renumbered 119.99 Hz mode" \
    "xrandr [--output] [eDP-1] [--mode] [0x48] [--pos] [1440x1360] [--rotate] [normal] [--reflect] [normal] [--transform] [none] [--primary] [--output] [DP-2] [--mode] [0x72] [--pos] [0x0] [--rotate] [left] [--reflect] [normal] [--transform] [none] [--output] [HDMI-1] [--off] [--fb] [3360x2560]" "$(calls)"

cp fixtures/xrandr-laptop-dock.txt "$FAKE_DIR/xrandr.now"
rm "$FAKE_DIR/xrandr.after"
: >"$FAKE_DIR/log"
expect_exit 1 "emergency with a display that never lights up" "$RESCUE" emergency --force
expect_equal "preferred resolution, but the faster mode in use stays" \
    "xrandr [--output] [eDP-1] [--mode] [0x48] [--pos] [0x0] [--rotate] [normal] [--reflect] [normal] [--transform] [none] [--primary] [--output] [DP-2] [--mode] [0x52] [--pos] [1920x0] [--rotate] [normal] [--reflect] [normal] [--transform] [none] [--output] [HDMI-1] [--mode] [0x60] [--pos] [4480x0] [--rotate] [normal] [--reflect] [normal] [--transform] [none]" "$(calls)"

section "an incomplete restore is reported"
cp fixtures/xrandr-laptop-dock.txt "$FAKE_DIR/xrandr.after"
sed 's/^DP-2 connected 1440x2560+0+0/DP-2 connected 1440x2560+1920+0/' fixtures/xrandr-laptop-dock.txt >"$FAKE_DIR/xrandr.now"
cp "$FAKE_DIR/xrandr.now" "$FAKE_DIR/xrandr.after"
expect_exit 1 "restore fails when the layout does not come back" "$RESCUE" restore --dir "$dir"
expect_contains "names the field" "DP-2: x 0 -> 1920" "$OUTPUT"

section "damaged snapshots"
mkdir -p "$SCRATCH/broken"
echo "format=1" >"$SCRATCH/broken/snapshot.meta"
expect_exit 1 "state missing" "$RESCUE" restore --dir "$SCRATCH/broken"
cp -R "$dir" "$SCRATCH/future"
sed 's/^format=1/format=9/' "$dir/snapshot.meta" >"$SCRATCH/future/snapshot.meta"
expect_exit 1 "unknown format" "$RESCUE" restore --dir "$SCRATCH/future"
unset DISPLAY

section "Hyprland, configuration language with and without \"keyword\""
fake_tools hyprctl
export HYPRLAND_INSTANCE_SIGNATURE=test WAYLAND_DISPLAY=wayland-1
cp fixtures/hyprland-legacy.json "$FAKE_DIR/hyprctl.now"
dir=$SCRATCH/hyprland
expect_exit 0 "snapshot" "$RESCUE" snapshot --dir "$dir"
expect_contains "mirror relation by name" "mirror=DP-3" "$(cat "$dir/snapshot.native.state")"
expect_contains "scaled logical size" "w=1920	h=1200" "$(cat "$dir/snapshot.native.state")"
break_hyprland() {
    sed 's/"disabled": false/"disabled": true/' fixtures/hyprland-legacy.json >"$FAKE_DIR/hyprctl.now"
    cp fixtures/hyprland-legacy.json "$FAKE_DIR/hyprctl.after"
    : >"$FAKE_DIR/log"
}
break_hyprland
expect_exit 0 "restore through keyword" "$RESCUE" restore --dir "$dir"
expect_equal "exact keyword batch" \
    "hyprctl [--batch] [keyword monitor eDP-1,2880x1800@90,0x0,1.5,transform,0,bitdepth,10 ; keyword monitor DP-3,2560x1440@143.97,1920x-200,1,transform,1 ; keyword monitor HDMI-A-1,1920x1080@60,1920x-200,1,transform,0,mirror,DP-3]" "$(calls)"
break_hyprland
echo keyword >"$FAKE_DIR/hyprctl.refuse"
expect_exit 0 "restore through eval once keyword is gone" "$RESCUE" restore --dir "$dir"
expect_contains "Lua rules reset disabled and mirror" \
    'hl.monitor({ output = "DP-3", disabled = false, mode = "2560x1440@143.97", position = "1920x-200", scale = 1.0, transform = 1, mirror = "" })' "$(calls)"
unset HYPRLAND_INSTANCE_SIGNATURE

section "KDE Plasma"
fake_tools kscreen-doctor
export XDG_CURRENT_DESKTOP=KDE
cp fixtures/kde-6.8.json "$FAKE_DIR/kscreen-doctor.now"
dir=$SCRATCH/kde
expect_exit 0 "snapshot" "$RESCUE" snapshot --dir "$dir"
sed 's/"enabled": true/"enabled": false/' fixtures/kde-6.8.json >"$FAKE_DIR/kscreen-doctor.now"
expect_exit 4 "verify" "$RESCUE" verify --dir "$dir"
expect_exit 1 "exit code 0 from kscreen-doctor is not taken for success" "$RESCUE" restore --dir "$dir"
unset XDG_CURRENT_DESKTOP

section "GNOME"
fake_tools gdbus
cp fixtures/mutter-51.txt "$FAKE_DIR/gdbus.now"
dir=$SCRATCH/gnome
expect_exit 0 "snapshot" "$RESCUE" snapshot --dir "$dir"
sed "s/(1920, 0, 1.0, 0, false/(1920, 300, 1.0, 0, false/" fixtures/mutter-51.txt >"$FAKE_DIR/gdbus.now"
cp fixtures/mutter-51.txt "$FAKE_DIR/gdbus.after"
: >"$FAKE_DIR/log"
expect_exit 0 "restore" "$RESCUE" restore --dir "$dir"
expect_contains "temporary method, never persistent" "ApplyMonitorsConfig] [--] [2] [1] [" "$(calls)"
expect_contains "monitor properties are kept" "('Meta-1', '1280x720@60.000', {'rgb-range': <uint32 1>})" "$(calls)"
# The snapshot forgets Meta-2 and gains a monitor that is gone, as if the two had been swapped.
sed 's/"Meta-2"/"HDMI-9"/g' "$dir/snapshot.native.raw" >"$dir/raw" && mv "$dir/raw" "$dir/snapshot.native.raw"
sed 's/^Meta-2/HDMI-9/' "$dir/snapshot.native.state" >"$dir/state" && mv "$dir/state" "$dir/snapshot.native.state"
sed "s/(1920, 0, 1.0, 0, false/(1920, 300, 1.0, 0, false/" fixtures/mutter-51.txt >"$FAKE_DIR/gdbus.now"
: >"$FAKE_DIR/log"
expect_exit 0 "restore with one monitor swapped for another" "$RESCUE" restore --dir "$dir"
expect_contains "the new monitor stays on, right of the others" \
    "(3200, 0, 1.0, uint32 0, false, [('Meta-2', '1600x900@60.000', {'rgb-range': <uint32 1>})])]" "$(calls)"
unset WAYLAND_DISPLAY

# --- macOS ----------------------------------------------------------------------------------------

if ! command -v node >/dev/null 2>&1; then
    section "macOS branch skipped: node is not installed"
    summary "unit"
    exit
fi

NODE=$(command -v node)
cat >"$SCRATCH/macos/uname" <<'EOF'
#!/bin/sh
echo Darwin
EOF
cat >"$SCRATCH/macos/osascript" <<EOF
#!/bin/sh
exec "$NODE" "$HERE/fake/jxa-host.js" "\$@"
EOF
cat >"$SCRATCH/macos/system_profiler" <<EOF
#!/bin/sh
[ "\$*" = "SPDisplaysDataType -json" ] || exit 64
echo system_profiler >>"\$MOCK_LOG"
exec "$NODE" -e 'const m = JSON.parse(require("fs").readFileSync(process.env.MOCK_DISPLAYS));
console.log(JSON.stringify({ SPDisplaysDataType: [{ spdisplays_ndrvs: m.displays.filter(d => d.online !== false)
    .map(d => ({ _name: "Display", _spdisplays_displayID: d.id.toString(16) })) }] }, null, 2).replace(/": /g, "\" : "))'
EOF
chmod +x "$SCRATCH"/macos/*
PATH=$SCRATCH/macos:$SYSTEM_PATH
export MOCK_DISPLAYS=$SCRATCH/displays.json MOCK_LOG=$SCRATCH/mock.log

# A Retina panel and a monitor above and to the right of it, whose id has the usual large value.
write_displays() { # [node statements changing `d` (current) or `p` (permanent), arrays of displays]
    "$NODE" -e '
        const base = () => [
            { id: 1, vendor: 1552, model: 41040, builtin: true, x: 0, y: 0, mirrors: 0, mode: 12,
              modes: [{ id: 11, w: 1280, h: 832, hz: 60, scale: 2 }, { id: 12, w: 1512, h: 982, hz: 120, scale: 2 }] },
            { id: 69733382, vendor: 4268, model: 16613, x: 1512, y: -458, mirrors: 0, mode: 31,
              modes: [{ id: 30, w: 1920, h: 1080, hz: 60 }, { id: 31, w: 2560, h: 1440, hz: 59.95 }] }];
        const d = base(), p = base();
        eval(process.argv[1] || "");
        require("fs").writeFileSync(process.env.MOCK_DISPLAYS, JSON.stringify({ displays: d, permanent: p }));' "${1:-}"
    : >"$MOCK_LOG"
}
layout_now() { "$NODE" -p 'JSON.stringify(JSON.parse(require("fs").readFileSync(process.env.MOCK_DISPLAYS)).displays)'; }
mac_snapshot() { # NAME
    dir=$SCRATCH/mac-$1
    "$RESCUE" snapshot --dir "$dir" >/dev/null || fail "$1: snapshot"
    BEFORE=$(layout_now)
}

section "macOS: snapshot and selftest"
write_displays
expect_exit 0 "selftest" "$RESCUE" selftest
expect_contains "transaction is opened and cancelled" "cancel" "$(cat "$MOCK_LOG")"
case $(cat "$MOCK_LOG") in *complete* | *restore-permanent*) fail "selftest changed the configuration" ;; *) pass "selftest changes nothing" ;; esac
expect_exit 0 "selftest --apply" "$RESCUE" selftest --apply
mac_snapshot basic
expect_equal "recorded state" "cg:1	conn=1	on=1	primary=1	mode=1512x982	pixels=3024x1964	refresh=120.00	x=0	y=0	w=1512	h=982	rotation=0	mirror=-	_modeid=12	_pref=1	_builtin=1	_ident=1552-41040
cg:69733382	conn=1	on=1	primary=0	mode=2560x1440	pixels=2560x1440	refresh=59.95	x=1512	y=-458	w=2560	h=1440	rotation=0	mirror=-	_modeid=31	_pref=1	_builtin=0	_ident=4268-16613" "$(cat "$dir/snapshot.native.state")"

section "macOS: restore"
MIRRORED='d[1].mirrors = 1'
write_displays "$MIRRORED"
expect_exit 4 "mirroring is detected" "$RESCUE" verify --dir "$dir"
expect_contains "names the relation" "cg:69733382: mirror - -> cg:1" "$OUTPUT"
expect_exit 0 "restore" "$RESCUE" restore --dir "$dir"
expect_equal "layout is back" "$BEFORE" "$(layout_now)"
case $(cat "$MOCK_LOG") in *complete*) fail "a session change was made although the permanent one was enough" ;; *) pass "the permanent configuration was enough" ;; esac

write_displays 'd[1].x = -2560; d[1].y = 40; d[1].mode = 30'
mac_snapshot session-only
write_displays 'd[1].mirrors = 1; p[1].mode = 31'
expect_exit 0 "a layout that was never saved permanently" "$RESCUE" restore --dir "$dir"
expect_equal "position and mode are back" "$BEFORE" "$(layout_now)"
expect_contains "mode was selected by id" "mode 69733382 30" "$(cat "$MOCK_LOG")"

write_displays "$MIRRORED; d.pop(); p.pop()"
expect_exit 0 "monitor unplugged since the snapshot" "$RESCUE" restore --dir "$SCRATCH/mac-basic"
expect_contains "says so" "cg:69733382: unplugged since the snapshot" "$OUTPUT"

section "macOS: when the bridge misbehaves"
write_displays
export MOCK_FAIL=CGGetOnlineDisplayList
mac_snapshot fallback
expect_equal "display ids come from system_profiler" "$(cat "$SCRATCH/mac-basic/snapshot.native.state")" "$(cat "$dir/snapshot.native.state")"
expect_contains "and it was asked" "system_profiler" "$(cat "$MOCK_LOG")"
expect_exit 1 "selftest reports it" "$RESCUE" selftest
write_displays "$MIRRORED; p[1].x = 0; p[1].y = 982"
export MOCK_FAIL=CGCompleteDisplayConfiguration
expect_exit 1 "a refused transaction is a failure" "$RESCUE" restore --dir "$SCRATCH/mac-basic"
expect_contains "with the native error" "CGError 1000" "$OUTPUT"
expect_contains "and advice" "Logging out" "$OUTPUT"
unset MOCK_FAIL
write_displays 'd.length = 0'
expect_exit 1 "no graphical session" "$RESCUE" snapshot
PATH=$SCRATCH/no-osascript:$SYSTEM_PATH
mkdir -p "$SCRATCH/no-osascript" && cp "$SCRATCH/macos/uname" "$SCRATCH/no-osascript/"
if command -v osascript >/dev/null 2>&1; then pass "osascript exists here, absence not tested"; else expect_exit 3 "osascript missing" "$RESCUE" snapshot; fi
PATH=$SCRATCH/macos:$SYSTEM_PATH

section "macOS: emergency"
write_displays
expect_exit 0 "healthy" "$RESCUE" emergency
expect_contains "nothing changed" "nothing was changed" "$OUTPUT"
write_displays "$MIRRORED"
expect_exit 0 "mirrored for the session" "$RESCUE" emergency
expect_equal "permanent layout is back" "$(write_displays; layout_now)" "$(layout_now)"
write_displays "$MIRRORED; p[1].mirrors = 1"
expect_exit 0 "mirrored permanently" "$RESCUE" emergency
expect_contains "unmirrored" '"mirrors":0,"mode":31' "$(layout_now)"
write_displays 'd[1].mirrors = p[1].mirrors = 1; d[1].x = p[1].x = 0; d[1].y = p[1].y = 0'
expect_exit 0 "still overlapping afterwards" "$RESCUE" emergency
expect_contains "placed side by side" "origin 69733382 1512 0" "$(cat "$MOCK_LOG")"
if [ -d "$HOME/Library" ]; then fail "emergency created a snapshot"; else pass "emergency leaves no files behind"; fi
expect_exit 0 "snapshot without --dir" "$RESCUE" snapshot
expect_contains "lands in Application Support" "$HOME/Library/Application Support/PerdeonTest/" "$OUTPUT"
expect_exit 0 "and is found again" "$RESCUE" verify

section "macOS: watchdog without setsid"
write_displays
if command -v python3 >/dev/null 2>&1; then
    # shellcheck disable=SC2329 # called by the fake harness
    break_layout() {
        node -e 'const fs = require("fs"), f = process.env.MOCK_DISPLAYS, m = JSON.parse(fs.readFileSync(f));
            m.displays[1].mirrors = 1; fs.writeFileSync(f, JSON.stringify(m))'
    }
    watch_scenarios
else
    echo "  skipped: python3 is needed to drive a terminal"
fi

summary "unit"
