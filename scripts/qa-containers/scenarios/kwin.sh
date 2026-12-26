#!/usr/bin/env bash
# KWin with two outputs: layer-shell curtain and layout changes through kscreen-doctor.
#
# Without a GPU KWin composites with QPainter and then offers no screenshot interface, so it runs
# nested in a headless Sway: every KWin output is a window there and the outer output is captured.
# KWin 6.8 draws nothing in that setup. It then runs on its virtual backend instead, and the curtain
# is checked through the window list of KWin rather than through pixels.
# shellcheck source=scripts/qa-containers/scenarios/lib.sh
. "$(dirname "$0")/lib.sh"
# shellcheck source=scripts/qa-containers/scenarios/wayland.sh
. "$(dirname "$0")/wayland.sh"

BACKEND=nested
PRIMARY=WL-0
SECONDARY=WL-1
MIRROR=unsupported # decided below
CURTAIN=native
# Outputs of both backends have exactly one mode.
PRIMARY_MODE=1280x720@60
SECONDARY_MODE=1280x720@60
RESIZED_MODE=
NEGATIVE=0 # KWin refuses negative positions
OUTPUT_COUNT=2

compositor_start() {
    cat >"$XDG_CONFIG_HOME/kwinrulesrc" <<'RULES'
[General]
count=1
rules=1

[1]
Description=qa
wmclass=qa-app
wmclassmatch=1
position=1400,300
positionrule=2
maximizehoriz=true
maximizehorizrule=2
maximizevert=true
maximizevertrule=2
noborder=true
noborderrule=2
RULES
    export XDG_CURRENT_DESKTOP=KDE XDG_SESSION_TYPE=wayland KDE_SESSION_VERSION=6
    [ "$BACKEND" = virtual ] || outer_start
    kwin_start
    if [ "$BACKEND" = nested ] && ! wait_for 5 windows_visible; then
        compositor_kill
        use_virtual_backend
        kwin_start
    fi
}
kwin_start() {
    local backend=(--virtual)
    [ "$BACKEND" = virtual ] || backend=(--wayland-display "$OUTER_DISPLAY")
    rm -f "$XDG_RUNTIME_DIR"/kwin-qa*
    QT_FORCE_STDERR_LOGGING=1 QT_LOGGING_RULES=kwin_scripting.debug=true \
        LIBGL_ALWAYS_SOFTWARE=1 KWIN_COMPOSE=Q kwin_wayland "${backend[@]}" \
        --output-count "$OUTPUT_COUNT" --width 1280 --height 720 --socket kwin-qa --no-lockscreen \
        --no-global-shortcuts >"$OUT/kwin.log" 2>&1 &
    COMPOSITOR_PID=$!
    export WAYLAND_DISPLAY=kwin-qa
    wait_for 15 all_outputs || { echo "kwin did not start" >&2; exit 1; }
}
all_outputs() { [ "$(outputs | jq '.outputs | length')" = "$OUTPUT_COUNT" ]; }
outer_windows() {
    SWAYSOCK=$(echo "$XDG_RUNTIME_DIR"/sway-ipc.*) swaymsg -t get_tree -r |
        jq -r '.. | objects | select(.type? == "floating_con") | "\(.name) \(.rect.x),\(.rect.y) \(.rect.width)x\(.rect.height)"'
}
windows_visible() { [ "$(outer_windows | wc -l)" = "$OUTPUT_COUNT" ]; }
outer_start() {
    [ -z "${OUTER_DISPLAY:-}" ] || return 0
    cat >/tmp/outer.conf <<'OUTER'
xwayland disable
output HEADLESS-1 mode 2560x1400
default_border none
default_floating_border none
for_window [title="WL-0"] floating enable, move absolute position 0 0
for_window [title="WL-1"] floating enable, move absolute position 1280 0
OUTER
    WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
        sway -c /tmp/outer.conf >"$OUT/outer-sway.log" 2>&1 &
    wait_for 10 wayland_socket || { echo "outer compositor did not start" >&2; exit 1; }
    OUTER_DISPLAY=$(wayland_socket)
}
compositor_kill() {
    kill -9 "$COMPOSITOR_PID"
    wait "$COMPOSITOR_PID" 2>/dev/null
}

arrange() {
    local secondary at=1280,200 primary_at=0,0 scale=1 transform=none arg
    for arg in "$@"; do local "${arg%%=*}=${arg#*=}"; done
    case $transform in 90) transform=left ;; *) transform=none ;; esac
    kscreen-doctor "output.$PRIMARY.enable" "output.$PRIMARY.priority.1" \
        "output.$PRIMARY.position.$primary_at" "output.$SECONDARY.enable" \
        "output.$SECONDARY.priority.2" "output.$SECONDARY.position.$at" \
        "output.$SECONDARY.scale.$scale" "output.$SECONDARY.rotation.$transform" \
        >>"$OUT/arrange.log" 2>&1
    sleep 0.5
}

arrange_pair() {
    local third=${SECONDARY%1}2
    kscreen-doctor "output.$SECONDARY.mirror.none" >>"$OUT/arrange.log" 2>&1
    arrange
    kscreen-doctor "output.$third.enable" "output.$third.mirror.$SECONDARY" >>"$OUT/arrange.log" 2>&1
    sleep 0.5
}

outputs() { kscreen-doctor -j 2>/dev/null; }
layout() {
    outputs | jq -r '.outputs | sort_by(.name)[] | .currentModeId as $id | (.modes | map(select(.id == $id)) | first) as $m |
        "\(.name) enabled=\(.enabled) priority=\(.priority) mode=\($m.size.width)x\($m.size.height)@\($m.refreshRate | round) pos=\(.pos.x),\(.pos.y) scale=\(.scale) rotation=\(.rotation) mirrors=\(.replicationSource)"'
}
pictures() {
    outputs | jq -r '[.outputs[] | select(.enabled)] as $on | $on | sort_by(.pos.x)[] | select(.replicationSource == 0) |
        . as $source | [$on[] | select(.id == $source.id or .replicationSource == $source.id).name] | sort |
        "\($source.pos.x),\($source.pos.y) \(join(" "))"'
}
mirrored() {
    [ "$(outputs | jq '.outputs as $o | $o[] | select(.name == "'"$SECONDARY"'").replicationSource as $s |
        [$o[] | select(.name == "'"$PRIMARY"'" and .id == $s)] | length')" = 1 ]
}

shot_output() { # output, file
    local region
    region=$(outer_windows | sed -n "s/.*Compositor $1 .* \([0-9]*,[0-9]* [0-9]*x[0-9]*\)\$/\1/p")
    WAYLAND_DISPLAY=$OUTER_DISPLAY timeout 10 grim -g "$region" "$2" 2>>"$OUT/screenshot.log"
}

# curtains : "OUTPUT X,Y WxH" of every Perdeon surface, as KWin places it
curtains() {
    local id=qa-$RANDOM$RANDOM
    cat >"/tmp/$id.js" <<SCRIPT
workspace.windowList().filter(w => w.resourceClass == "perdeon").forEach(w => {
    const g = w.frameGeometry;
    print("$id", w.output.name, g.x + "," + g.y, Math.round(g.width) + "x" + Math.round(g.height));
});
print("$id end");
SCRIPT
    kwin_scripting loadScript "/tmp/$id.js" "$id"
    kwin_scripting start
    wait_for 3 grep -q "$id end" "$OUT/kwin.log"
    kwin_scripting unloadScript "$id"
    sed -n "/$id end/d; s/.*$id //p" "$OUT/kwin.log"
}
kwin_scripting() {
    gdbus call --session --dest org.kde.KWin --object-path /Scripting \
        --method "org.kde.kwin.Scripting.$1" "${@:2}" >/dev/null 2>&1
}
curtain_fills() { # output
    local geometry
    # KScreen reports the size as it is after rotation.
    geometry=$(outputs | jq -r --arg n "$1" '.outputs[] | select(.name == $n) | .scale as $s |
        .size | [.width, .height] | map(. / $s | round) | join("x")')
    SEEN=$(curtains)
    grep -q "^$1 .* $geometry\$" <<<"$SEEN"
}

listed() { # TEXT : the curtain fills the secondary output according to KWin
    if wait_for 8 curtain_fills "$SECONDARY"; then
        pass "$1"
    else
        fail "$1" "curtains: ${SEEN:-none}"
    fi
}
# A nested KWin with QPainter shows the picture of a rotated output unrotated and cut off.
eval "covered_in_pixels() $(declare -f covered | tail -n +2)"
covered() {
    local failed=$FAILED
    case $2 in transform-*) listed "$1" ;; *) covered_in_pixels "$@" ;; esac
    # Nested KWin 6.3 sometimes stops presenting an output after a change of its scale. The picture
    # then stays frozen, also when no daemon is running any more.
    [ "$FAILED" = "$failed" ] || note "KWin itself lists" "$(oneline "$(curtains)")"
}

use_virtual_backend() {
    BACKEND=virtual PRIMARY=Virtual-0 SECONDARY=Virtual-1
    note "evidence" "no pixels in this version: the curtain is compared with KWin's window list"
    unset -f app_on_secondary
    covered() { # TEXT EVIDENCE [POSTER]
        if [ "${3:-a}" != a ]; then
            skip "$1" "needs a screenshot"
        else
            listed "$1"
        fi
    }
    uncovered() { # TEXT OUTPUT EVIDENCE
        sleep 0.5
        SEEN=$(curtains)
        if grep -q "^$2 " <<<"$SEEN"; then fail "$1" "curtains: $SEEN"; else pass "$1"; fi
    }
}

app_on_secondary() {
    solid_app
    sleep 2
}

output_off() { kscreen-doctor "output.$SECONDARY.disable" >/dev/null 2>&1; }
output_on() { kscreen-doctor "output.$SECONDARY.enable" >/dev/null 2>&1; }

sandbox
compositor_start
note "compositor" "$(kwin_wayland --version 2>/dev/null)"
# Plasma 6.3 cannot mirror from the command line, later versions can.
kscreen-doctor --help 2>/dev/null | grep -qF .mirror. && MIRROR=native

wayland_cases

if [ "$MIRROR" = native ]; then
    # KWin stores every layout itself, so a mirror survives the end of the session.
    begin reboot-in-mirror
    compositor_start
    arrange
    record_layout reboot-before
    write_config
    daemon_start reboot-before
    native_mode mirror
    sleep 1
    kill -9 "$DAEMON_PID"
    wait "$DAEMON_PID" 2>/dev/null
    compositor_kill
    compositor_start
    note "still mirrored in the next session" "$(mirrored && echo yes || echo no)"
    daemon_start reboot-after
    sleep 1
    record_layout reboot-after
    same_layout "the next start undoes a mirror that outlived the session" reboot-before reboot-after
    pd quit >/dev/null
    daemon_reap
    compositor_kill
    daemon_reset

    OUTPUT_COUNT=3
    compositor_start
    pair_case
    compositor_kill
    OUTPUT_COUNT=2
fi

begin no-kscreen-doctor
compositor_start
arrange
mkdir -p /tmp/path
for tool in /usr/bin/*; do
    [ "${tool##*/}" = kscreen-doctor ] || ln -sf "$tool" /tmp/path/
done
OLD_PATH=$PATH
write_config
PATH=/tmp/path daemon_start no-kscreen
if native_mode poster; then
    fail "without kscreen-doctor the main monitor is not guessed" "exit 0"
else
    check "without kscreen-doctor the main monitor is not guessed" \
        grep -q general.primary "$OUT/mode-poster.out"
fi
uncovered "and nothing is covered" "$SECONDARY" no-kscreen-auto
write_config "primary=\"$PRIMARY\""
pd reload >/dev/null
covered "the curtain works without kscreen-doctor once the main monitor is named" no-kscreen
PATH=$OLD_PATH
pd quit >/dev/null
daemon_reap

# The main monitor is on the right, so a guess by position would pick the wrong one.
begin kscreen-doctor-fails
daemon_reset
arrange at=0,0 "primary_at=${PRIMARY_MODE%%x*},0"
cat >/tmp/path/kscreen-doctor <<'SHIM'
#!/bin/sh
[ ! -e /tmp/kscreen-broken ] || { echo "cannot load the Qt platform plugin" >&2; exit 1; }
exec /usr/bin/kscreen-doctor "$@"
SHIM
chmod +x /tmp/path/kscreen-doctor
write_config
PATH=/tmp/path daemon_start kscreen-fails
covered "the poster is on the left" kscreen-fails-up
touch /tmp/kscreen-broken
sleep 5
uncovered "the main monitor stays free while kscreen-doctor fails" "$PRIMARY" kscreen-fails
covered "the poster stays where it was" kscreen-fails-still
rm /tmp/kscreen-broken
sleep 4
uncovered "the main monitor stays free when it works again" "$PRIMARY" kscreen-works
covered "and the poster is still there" kscreen-works-again
PATH=$OLD_PATH
pd quit >/dev/null
daemon_reap
arrange

harness_case
finish
