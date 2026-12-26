#!/bin/bash
# Fake perdeon: speaks just enough of the CLI contract to drive the harness without a display.
# The "native layout" is the file $FAKE_WORLD/layout. FAKE_FAULTS selects misbehaviour.
W=$FAKE_WORLD
args=()
while (($#)); do
    case $1 in
        --json) ;;
        --config) shift ;;
        *) args+=("$1") ;;
    esac
    shift
done
ok() { printf '{"api_version":"1.0","ok":true,"data":%s}\n' "$1"; exit 0; }
err() { printf '{"api_version":"1.0","ok":false,"error":{"code":"%s","message":"%s"}}\n' "$1" "$2"; exit "$3"; }
fault() { [[ " ${FAKE_FAULTS:-} " == *" $1 "* ]]; }
alive() { [ -f "$W/daemon" ] && kill -0 "$(cat "$W/daemon")" 2>/dev/null; }
need_daemon() { alive || err DAEMON_NOT_RUNNING "no daemon" 4; }

case ${args[0]} in
    --version) echo "perdeon 9.9.9" ;;
    capabilities)
        mirror=supported
        fault mirror-unsupported && mirror=unsupported
        ok "{\"display_server\":\"linux-x11\",\"desktop_environment\":\"desk of tester\",\"is_xwayland\":false,
            \"mirroring\":{\"state\":\"$mirror\"},\"poster_surface\":{\"state\":\"supported\"},
            \"pointer_confinement\":{\"state\":\"supported\"}}"
        ;;
    displays)
        second=',{"name":"HDMI-9","connected":true,"is_primary":false,"geometry":{"x":1920,"y":0,"width":1920,"height":1080},"rotation":1}'
        fault one-display && second=
        fault start-mirrored && second=${second/1920,\"y\"/0,\"y\"}
        ok "{\"outputs\":[{\"name\":\"eDP-9\",\"connected\":true,\"is_primary\":true,\"geometry\":{\"x\":0,\"y\":0,\"width\":1920,\"height\":1080},\"rotation\":1}$second]}"
        ;;
    config) ok '{}' ;;
    daemon)
        fault daemon-dies && { echo "cannot open HDMI-9 for tester" >&2; exit 5; }
        echo extended >"$W/layout"
        echo poster >"$W/mode"
        echo start >>"$W/starts"
        # Last, like the real daemon: it answers only after start-up has repaired the layout.
        echo $$ >"$W/daemon.new" && mv "$W/daemon.new" "$W/daemon"
        while :; do sleep 0.05; done
        ;;
    status)
        need_daemon
        ok "{\"mode\":\"$(cat "$W/mode")\",\"poster_windows\":[\"HDMI-9\"],\"jail\":{\"active\":false}}"
        ;;
    mode)
        need_daemon
        if [ "${args[1]}" = mirror ]; then
            fault mirror-unsupported && err "${FAKE_UNSUPPORTED_CODE:-UNSUPPORTED_CAPABILITY}" "no mirroring" 6
            fault mirror-fails && err DISPLAY_BACKEND_ERROR "HDMI-9 refused" 5
            fault mirror-lies || echo mirrored >"$W/layout"
        else
            echo extended >"$W/layout"
        fi
        echo "${args[1]}" >"$W/mode"
        ok "{\"mode\":\"${args[1]}\"}"
        ;;
    quit)
        need_daemon
        if fault quit-leaves-mirrored; then echo mirrored >"$W/layout"; else echo extended >"$W/layout"; fi
        kill "$(cat "$W/daemon")"
        ok '{"quitting":true}'
        ;;
    *) err INVALID_ARGUMENTS "unknown ${args[0]}" 2 ;;
esac
