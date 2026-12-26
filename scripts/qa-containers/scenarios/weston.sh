#!/usr/bin/env bash
# Weston: a compositor without layer-shell, output management or IPC. Nothing works there
# except discovery, so this is the baseline for honest degradation.
# shellcheck source=scripts/qa-containers/scenarios/lib.sh
. "$(dirname "$0")/lib.sh"
# shellcheck source=scripts/qa-containers/scenarios/wayland.sh
. "$(dirname "$0")/wayland.sh"

# Weston's own headless backend has a single output. Nested in a headless Sway it can have two;
# Perdeon only ever sees Weston's socket.
compositor_start() {
    printf 'xwayland disable\nfor_window [app_id=".*"] floating enable\n' >/tmp/outer.conf
    WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
        sway -c /tmp/outer.conf >"$OUT/outer-sway.log" 2>&1 &
    wait_for 10 wayland_socket || { echo "outer compositor did not start" >&2; exit 1; }
    WAYLAND_DISPLAY=$(wayland_socket) weston --backend=wayland --renderer=pixman --output-count=2 \
        --width=1280 --height=720 --socket=weston-qa --idle-time=0 >"$OUT/weston.log" 2>&1 &
    wait_for 10 [ -S "$XDG_RUNTIME_DIR/weston-qa" ] || { echo "weston did not start" >&2; exit 1; }
    export WAYLAND_DISPLAY=weston-qa XDG_CURRENT_DESKTOP=weston
    wait_for 5 wayland-info
    sleep 1
}

layout() {
    wayland-info -i wl_output | grep -E '^\s+(name:|x:|width:)' | sed 's/^\s*//'
}

sandbox
compositor_start
note "compositor" "$(weston --version)"

begin discovery
write_config
pd --json displays >"$OUT/displays.json"
pd --json capabilities >"$OUT/capabilities.json"
equal "both outputs are listed" 2 "$(jq '.data.outputs | map(select(.connected)) | length' "$OUT/displays.json")"
for capability in layout_change mirroring poster_surface window_layer_control pointer_confinement; do
    equal "$capability is reported as unsupported" unsupported \
        "$(jq -r ".data.$capability.state" "$OUT/capabilities.json")"
done

begin daemon
record_layout start
check "daemon starts" daemon_start weston
sleep 5
equal "status does not claim a poster" "" "$(status '.data.poster_windows | join(",")')"
note "primary and poster outputs in status" "$(status '"\(.data.primary.name) \(.data.poster_outputs | length)"')"
for mode in mirror poster; do
    if native_mode "$mode"; then
        fail "mode $mode is refused" "exit 0"
    else
        pass "mode $mode is refused"
    fi
    check "the refusal of $mode says why" grep -qi 'unsupported\|desteklen' "$OUT/mode-$mode.out"
done
record_layout daemon
same_layout "the layout is untouched" start daemon
check "quit succeeds" pd quit
daemon_reap
equal "daemon exits with 0" 0 "$DAEMON_RC"

finish
