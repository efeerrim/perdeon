#!/usr/bin/env bash
# Sway with headless outputs: layer-shell curtain and Sway IPC layout changes.
# shellcheck source=scripts/qa-containers/scenarios/lib.sh
. "$(dirname "$0")/lib.sh"
# shellcheck source=scripts/qa-containers/scenarios/wayland.sh
. "$(dirname "$0")/wayland.sh"

PRIMARY=HEADLESS-1
SECONDARY=HEADLESS-2
MIRROR=unsupported
CURTAIN=native
PRIMARY_MODE=1920x1080@60
SECONDARY_MODE=1280x720@50
RESIZED_MODE=1600x900@60

compositor_start() {
    cat >/tmp/sway.conf <<'EOF'
xwayland disable
default_border none
for_window [app_id="qa-app"] move container to output HEADLESS-2
EOF
    rm -f "$XDG_RUNTIME_DIR"/sway-ipc.*.sock "$XDG_RUNTIME_DIR"/wayland-?
    WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=2 WLR_LIBINPUT_NO_DEVICES=1 \
        XDG_CURRENT_DESKTOP=sway sway -c /tmp/sway.conf >"$OUT/sway.log" 2>&1 &
    COMPOSITOR_PID=$!
    wait_for 10 sway_socket || { echo "sway did not start" >&2; exit 1; }
    SWAYSOCK=$(echo "$XDG_RUNTIME_DIR"/sway-ipc.*.sock)
    WAYLAND_DISPLAY=$(wayland_socket)
    export SWAYSOCK WAYLAND_DISPLAY XDG_CURRENT_DESKTOP=sway
    wait_for 5 swaymsg -t get_outputs
}
sway_socket() { ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock >/dev/null && wayland_socket; }
compositor_kill() {
    kill -9 "$COMPOSITOR_PID"
    wait "$COMPOSITOR_PID" 2>/dev/null
}

arrange() {
    local secondary=1280x720@50 at=1920,200 primary_at=0,0 scale=1 transform=normal arg
    for arg in "$@"; do local "${arg%%=*}=${arg#*=}"; done
    swaymsg "output $PRIMARY enable mode 1920x1080@60Hz pos ${primary_at/,/ } scale 1 transform normal" >/dev/null
    swaymsg "output $SECONDARY enable mode ${secondary}Hz pos ${at/,/ } scale $scale transform $transform" >/dev/null
    sleep 0.3
}

layout() {
    swaymsg -r -t get_outputs | jq -r 'sort_by(.name)[] |
        "\(.name) active=\(.active) mode=\(.current_mode.width)x\(.current_mode.height)@\(.current_mode.refresh) pos=\(.rect.x),\(.rect.y) scale=\(.scale) transform=\(.transform)"'
}

shot_output() { timeout 5 grim -s 1 -o "$1" "$2" 2>/dev/null; }

app_on_secondary() {
    solid_app
    wait_for 5 app_visible
}
app_visible() { swaymsg -r -t get_tree | grep -q '"app_id": "qa-app"'; }

output_off() { swaymsg "output $SECONDARY disable" >/dev/null; }
output_on() {
    swaymsg "output $SECONDARY enable" >/dev/null
    # Sway 1.10 only renders a re-enabled headless output again after a mode change.
    sleep 0.5
    swaymsg "output $SECONDARY mode 1024x768@60Hz" >/dev/null
    sleep 0.5
}

sandbox
compositor_start
note "compositor" "$(sway --version)"
wayland_cases

# Sway has no id for an output that is off, and its virtual outputs then have no modes either, so
# such an output can be told apart here but not switched on.
begin third-output-off
compositor_start
swaymsg create_output >/dev/null
sleep 0.5
swaymsg "output HEADLESS-1 mode 1920x1080@60Hz pos 0 0" >/dev/null
swaymsg "output HEADLESS-2 mode 1280x720@50Hz pos 1920 200" >/dev/null
swaymsg "output HEADLESS-3 disable" >/dev/null
write_config
daemon_start third-off
pd displays --json >"$OUT/displays-third-off.json"
check "an output that is off has an id of its own" \
    jq -e '[.data.outputs[].id] | length == 3 and length == (unique | length)' "$OUT/displays-third-off.json"
covered "and the other two are used as before" third-off
pd quit >/dev/null
daemon_reap
compositor_kill
daemon_reset

begin three-outputs
compositor_start
swaymsg create_output >/dev/null
sleep 0.5
swaymsg "output HEADLESS-1 mode 1920x1080@60Hz pos 0 0" >/dev/null
swaymsg "output HEADLESS-2 mode 1280x720@50Hz pos 1920 200" >/dev/null
swaymsg "output HEADLESS-3 mode 1024x768@60Hz pos 3200 0" >/dev/null
record_layout three
write_config
daemon_start three
covered "second output has a poster" three-2
SECONDARY=HEADLESS-3 covered "third output has a poster" three-3
record_layout three-started
same_layout "starting does not change three outputs" three three-started
write_config 'outputs=["HEADLESS-3"]'
pd reload >/dev/null
sleep 1
uncovered "a working output is not covered" HEADLESS-2 three-working
swaymsg "output HEADLESS-3 unplug" >/dev/null
sleep 3
check "daemon survives a removed output" daemon_ready
pd quit >/dev/null
daemon_reap
swaymsg "output HEADLESS-3 enable" >/dev/null 2>&1

harness_case
finish
