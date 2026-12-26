#!/usr/bin/env bash
# labwc with headless outputs: the generic wlroots path (zwlr_output_management_v1, no IPC).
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
    mkdir -p "$XDG_CONFIG_HOME/labwc"
    cat >"$XDG_CONFIG_HOME/labwc/rc.xml" <<'XML'
<labwc_config>
  <windowRules>
    <windowRule identifier="qa-app" serverDecoration="no">
      <action name="MoveToOutput" output="HEADLESS-2"/>
      <action name="Maximize"/>
    </windowRule>
  </windowRules>
</labwc_config>
XML
    rm -f "$XDG_RUNTIME_DIR"/wayland-?
    WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=2 WLR_LIBINPUT_NO_DEVICES=1 \
        labwc >"$OUT/labwc.log" 2>&1 &
    COMPOSITOR_PID=$!
    wait_for 10 wayland_socket || { echo "labwc did not start" >&2; exit 1; }
    WAYLAND_DISPLAY=$(wayland_socket)
    export WAYLAND_DISPLAY XDG_CURRENT_DESKTOP=labwc:wlroots
    wait_for 5 wlr-randr
}
compositor_kill() {
    kill -9 "$COMPOSITOR_PID"
    wait "$COMPOSITOR_PID" 2>/dev/null
}

arrange() {
    local secondary=1280x720@50 at=1920,200 primary_at=0,0 scale=1 transform=normal arg
    for arg in "$@"; do local "${arg%%=*}=${arg#*=}"; done
    wlr-randr --output "$PRIMARY" --on --custom-mode 1920x1080@60Hz "--pos=$primary_at" --scale 1 \
        --transform normal
    wlr-randr --output "$SECONDARY" --on --custom-mode "${secondary}Hz" "--pos=$at" \
        --scale "$scale" --transform "$transform"
    sleep 0.3
}

layout() {
    wlr-randr --json | jq -r 'sort_by(.name)[] | (.modes // [] | map(select(.current)) | first) as $m |
        "\(.name) enabled=\(.enabled) mode=\($m.width)x\($m.height)@\($m.refresh) pos=\(.position.x),\(.position.y) scale=\(.scale) transform=\(.transform)"'
}

shot_output() { timeout 5 grim -s 1 -o "$1" "$2" 2>/dev/null; }

app_on_secondary() {
    solid_app
    sleep 2
}

output_off() { wlr-randr --output "$SECONDARY" --off; }
output_on() { wlr-randr --output "$SECONDARY" --on; }

sandbox
compositor_start
note "compositor" "$(labwc --version | head -1)"
wayland_cases

compositor_start
arrange
harness_case
finish
