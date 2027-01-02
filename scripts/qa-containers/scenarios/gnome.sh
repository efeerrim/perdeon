#!/usr/bin/env bash
# Headless GNOME Shell with two virtual monitors, optionally with the curtain extension.
# shellcheck source=scripts/qa-containers/scenarios/lib.sh
. "$(dirname "$0")/lib.sh"
# shellcheck source=scripts/qa-containers/scenarios/wayland.sh
. "$(dirname "$0")/wayland.sh"

PRIMARY=Meta-0
SECONDARY=Meta-1
MIRROR=native
CURTAIN=unsupported
# A virtual monitor has exactly one mode. Mirroring needs a common one, so both are equal.
PRIMARY_MODE=1920x1080@60
SECONDARY_MODE=1920x1080@60
RESIZED_MODE=
NEGATIVE=0 # Mutter refuses layouts that do not start at 0,0
SECOND_MONITOR=1920x1080
THIRD_MONITOR=
EXTENSION=perdeon-curtain@perdeon.dev

case ${TARGET:-gnome} in *-extension) CURTAIN=native ;; esac

# GNOME Shell exits without logind; the sandbox has neither a system bus nor a seat.
system_bus() {
    export DBUS_SYSTEM_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/system-bus
    dbus-daemon --session --address="$DBUS_SYSTEM_BUS_ADDRESS" --nofork --nopidfile \
        >/dev/null 2>&1 &
    wait_for 5 [ -S "$XDG_RUNTIME_DIR/system-bus" ]
    python3 -m dbusmock --system --template logind >"$OUT/logind.log" 2>&1 &
    wait_for 5 gdbus introspect --system --dest org.freedesktop.login1 \
        --object-path /org/freedesktop/login1
}

compositor_start() {
    export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland GNOME_SHELL_SESSION_MODE=user
    export NO_AT_BRIDGE=1
    rm -f "$XDG_RUNTIME_DIR"/wayland-?
    LIBGL_ALWAYS_SOFTWARE=1 gnome-shell --headless --wayland --no-x11 --unsafe-mode \
        --wayland-display wayland-0 --virtual-monitor 1920x1080 \
        --virtual-monitor "$SECOND_MONITOR" ${THIRD_MONITOR:+--virtual-monitor "$THIRD_MONITOR"} \
        >"$OUT/gnome-shell.log" 2>&1 &
    COMPOSITOR_PID=$!
    export WAYLAND_DISPLAY=wayland-0
    wait_for 30 screenshot /tmp/ready.png || { echo "gnome-shell did not start" >&2; exit 1; }
    wait_for 20 overview_closed
    sleep 1
}
# A new session opens the overview, which hides desktop and windows, once its start-up ends.
overview_closed() {
    shell_eval "Main.layoutManager._startingUp ? 'starting'
        : Main.overview.visible ? (Main.overview.hide(), 'open') : 'closed'" | grep -q closed
}
compositor_kill() {
    kill -9 "$COMPOSITOR_PID"
    wait "$COMPOSITOR_PID" 2>/dev/null
}

mutter() { python3 "$(dirname "$0")/mutter.py" "$@"; }
layout() { mutter layout; }
mirrored() { layout | grep -q "group=$PRIMARY+$SECONDARY"; }

arrange() {
    local secondary at=1920,200 primary_at=0,0 scale=1 transform=0 arg
    for arg in "$@"; do local "${arg%%=*}=${arg#*=}"; done
    [ "$transform" = 90 ] && transform=1
    mutter apply "$PRIMARY:$primary_at" "$SECONDARY:$at:$scale:$transform" >>"$OUT/arrange.log" 2>&1
    sleep 1
}
arrange_pair() {
    mutter apply "$PRIMARY:0,0" "$SECONDARY+Meta-2:1920,200" >>"$OUT/arrange.log" 2>&1
    sleep 1
}
output_off() { mutter apply "$PRIMARY:0,0"; }
output_on() { arrange; }

shell_eval() {
    gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell \
        --method org.gnome.Shell.Eval "$1"
}
screenshot() { # file
    gdbus call --session --dest org.gnome.Shell.Screenshot --object-path /org/gnome/Shell/Screenshot \
        --method org.gnome.Shell.Screenshot.Screenshot false false "$1" 2>>"$OUT/screenshot.log" |
        grep -q '^(true'
}
shot_output() { # output, file
    local monitor=0 x y w h stage factor
    [ "$1" = "$PRIMARY" ] || monitor=$(monitor_index)
    [ -n "$monitor" ] || monitor=0 # mirrored: both outputs show the same
    read -r x y w h stage <<<"$(shell_eval "const m = Main.layoutManager.monitors[$monitor];
        [m.x, m.y, m.width, m.height, global.stage.width].join(' ')" | tr -cd '0-9 ')"
    screenshot /tmp/shot.png || return 1
    # Screenshots are taken at the largest scale in use, monitors are measured in logical pixels.
    factor=$(($(magick identify -format %w /tmp/shot.png) * 1000 / stage))
    magick /tmp/shot.png -crop "$((w * factor / 1000))x$((h * factor / 1000))+$((x * factor / 1000))+$((y * factor / 1000))" \
        +repage "$2"
}
# The primary monitor is always the first one of the configurations made here.
monitor_index() {
    shell_eval "Main.layoutManager.monitors.findIndex(m => m.index !== Main.layoutManager.primaryIndex)" |
        grep -oE "'[0-9]+'" | tr -d "'"
}

# What the extension shows and what it is asked for. Curtains are marked, so that one drawn again
# later can be told from the first one.
in_extension() { shell_eval "const e = Main.extensionManager.lookup('$EXTENSION').stateObj; $1"; }
mark_curtains() { in_extension "for (const c of e._curtains.values()) c.actor.qa = '$1'; 0" >/dev/null; }
marked_curtains() {
    in_extension "[...e._curtains.values()].map(c => c.connector + ' ' + c.actor.qa).join()" |
        sed "s/^(true, [\"']*//; s/[\"']*)\$//"
}
count_curtains() {
    in_extension "const set = e._setCurtain.bind(e);
        e.qaPlaced = 0; e._setCurtain = (...a) => { const ok = set(...a); e.qaPlaced += ok; return ok; }; 0"
}
placed_curtains() { in_extension "e.qaPlaced" | tr -cd '0-9'; }

app_on_secondary() {
    solid_app
    sleep 2
    shell_eval "global.get_window_actors().map(a => a.meta_window).filter(w => w.get_wm_class() === 'qa-app')
        .forEach(w => { w.move_to_monitor($(monitor_index)); w.maximize(3); })" >>"$OUT/app.log"
    sleep 1
}

sandbox
export GSETTINGS_BACKEND=keyfile
system_bus
if [ "$CURTAIN" = native ]; then
    mkdir -p "$HOME/.local/share/gnome-shell/extensions"
    cp -r "/contrib/gnome-shell-extension/$EXTENSION" "$HOME/.local/share/gnome-shell/extensions/"
    gsettings set org.gnome.shell enabled-extensions "['$EXTENSION']"
fi
compositor_start
note "compositor" "$(gnome-shell --version)"
if [ "$CURTAIN" = native ]; then
    begin extension
    check "GNOME Shell loads the extension" wait_for 10 gdbus call --session \
        --dest tr.perdeon.GnomeCurtain --object-path /tr/perdeon/GnomeCurtain \
        --method tr.perdeon.GnomeCurtain.Ping
fi
wayland_cases

if [ "$CURTAIN" = native ]; then
    # Layer-shell surfaces vanish with their client and their output. The extension has to
    # do both by itself.
    begin crash-curtain
    compositor_start
    arrange
    write_config protection=strict
    daemon_start crash-curtain
    covered "the strict poster is up" crash-curtain-up
    check "start motion" pd poster set --background perdeon:aurora
    motion_ready() {
        in_extension "[...e._curtains.values()].some(c => c.video?.content)" | grep -q "'true'"
    }
    check "GNOME received the frame buffer" wait_for 8 motion_ready
    shot_output "$SECONDARY" "$OUT/moving-a.png"
    sleep .4
    shot_output "$SECONDARY" "$OUT/moving-b.png"
    a=$(magick "$OUT/moving-a.png" -format '%#' info:)
    b=$(magick "$OUT/moving-b.png" -format '%#' info:)
    check "the secondary output changes" test "$a" != "$b"
    check "pause motion" pd poster set --video-paused true
    sleep .5
    shot_output "$SECONDARY" "$OUT/paused-a.png"
    sleep .4
    shot_output "$SECONDARY" "$OUT/paused-b.png"
    equal "paused pixels hold" "$(magick "$OUT/paused-a.png" -format '%#' info:)" \
        "$(magick "$OUT/paused-b.png" -format '%#' info:)"
    write_config protection=strict
    pd reload
    covered "still poster returns before the crash" crash-still
    kill -9 "$DAEMON_PID"
    wait "$DAEMON_PID" 2>/dev/null
    sleep 3
    uncovered "the extension drops the curtain of a dead daemon" "$SECONDARY" crash-curtain
    compositor_kill

    begin user-mirror
    daemon_reset
    compositor_start
    arrange
    daemon_start user-mirror
    covered "the strict poster is up" user-mirror-up
    count_curtains >/dev/null
    mutter apply "$PRIMARY+$SECONDARY:0,0"
    uncovered "the main monitor stays free when the user mirrors" "$PRIMARY" user-mirror
    sleep 3
    equal "not even for a moment" 0 "$(placed_curtains)"
    uncovered "and Perdeon does not cover it later" "$PRIMARY" user-mirror-later
    check "the mirror of the user is left alone" mirrored
    arrange
    covered "the poster returns when the user extends again" user-extended
    daemon_reset
    compositor_kill

    begin other-instance
    compositor_start
    arrange
    write_config protection=strict
    daemon_start other-instance
    covered "the strict poster is up" other-instance-up
    sleep 3 # by now the artwork has replaced the plain colour
    mark_curtains first
    (
        export PERDEON_STATE_DIR=/tmp/perdeon-other PERDEON_IPC_ENDPOINT=/tmp/run/perdeon-other.sock
        install -d -m 0700 "$PERDEON_STATE_DIR"
        daemon_start second-instance
        sleep 3
        marked_curtains >"$OUT/both-curtains.txt"
        daemon_signal TERM
    )
    equal "a second instance has a curtain of its own" "$SECONDARY first,$SECONDARY undefined" \
        "$(cat "$OUT/both-curtains.txt")"
    equal "and never touches the first one" "$SECONDARY first" "$(marked_curtains)"
    check "whose picture stays in place" compgen -G "$XDG_RUNTIME_DIR/perdeon/gnome-curtains/$DAEMON_PID/*.png"
    daemon_signal TERM
    compositor_kill

    begin unplug-left
    daemon_reset
    compositor_start
    mutter apply "$PRIMARY:1920,0" "$SECONDARY:0,0"
    write_config "primary=\"$PRIMARY\"" "outputs=[\"$SECONDARY\"]" protection=strict
    daemon_start unplug-left
    covered "the poster is on the left" unplug-left-up
    output_off
    sleep 4
    uncovered "the remaining monitor is not covered when the left one disappears" "$PRIMARY" unplug-left
    daemon_signal TERM
    compositor_kill
    daemon_reset
fi

if [ -x /opt/perdeon/perdeon-qa ]; then
    compositor_start
    arrange
    harness_case
    compositor_kill
fi

THIRD_MONITOR=1920x1080
compositor_start
pair_case
compositor_kill
THIRD_MONITOR=

begin no-common-mode
SECOND_MONITOR=1280x720
compositor_start
arrange
write_config
record_layout mixed
if daemon_start mixed; then
    if native_mode mirror; then
        fail "mirroring monitors without a common mode is refused" "exit 0"
    else
        pass "mirroring monitors without a common mode is refused"
    fi
    note "message" "$(tail -n 1 "$OUT/mode-mirror.out")"
    record_layout mixed-refused
    same_layout "the refusal leaves the layout alone" mixed mixed-refused
    pd quit >/dev/null
    daemon_reap
else
    fail "daemon starts" "see daemon-mixed.log"
fi
finish
