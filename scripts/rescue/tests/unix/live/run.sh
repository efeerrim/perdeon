#!/usr/bin/env bash
# Builds the test images and runs the live suites in throwaway containers. Needs only docker.
#
#   run.sh [macos-shell|x11|sway|wlr-randr|gnome|kde|hyprland|lts]...    (default: everything)
#
# Containers get no network, no display and no device from the host, with one exception: Hyprland
# cannot render without a GPU and gets a render node, which is unable to drive a display.
cd "$(dirname "$0")" || exit 1
RESCUE_DIR=$(cd ../../.. && pwd)
[ $# -gt 0 ] || set -- macos-shell x11 sway wlr-randr gnome kde hyprland lts
FAILED=''

image() { # DOCKERFILE_SUFFIX
    docker build --quiet --tag "perdeon-rc-rescue-$1" --file "Dockerfile.$1" . >/dev/null || exit 1
}

run() { # IMAGE_SUFFIX COMPOSITOR DOCKER_ARGUMENTS...
    local suffix=$1 compositor=$2
    shift 2
    echo "=== $compositor on $suffix"
    # Mutter wants a system bus; everything else runs as an ordinary user.
    docker run --rm --init --network none --name "perdeon-rc-rescue-$suffix-$compositor" \
        --volume "$RESCUE_DIR:/rescue:ro" "$@" "perdeon-rc-rescue-$suffix" bash -c '
        mkdir -p /run/dbus && dbus-uuidgen --ensure && dbus-daemon --system --fork
        exec setpriv --reuid 1000 --regid 1000 --groups "$(id -G | tr " " ,)" /rescue/tests/unix/live/wayland.sh "$0"' \
        "$compositor" || FAILED="$FAILED $suffix/$compositor"
}

for suite; do
    case $suite in
        macos-shell)
            image macos-shell
            echo "=== unit tests on bash 3.2 and nawk"
            docker run --rm --init --network none --user tester --name perdeon-rc-rescue-macos-shell-run \
                --volume "$RESCUE_DIR:/rescue:ro" perdeon-rc-rescue-macos-shell \
                /bin/bash /rescue/tests/unix/unit.sh || FAILED="$FAILED macos-shell"
            ;;
        x11)
            image x11
            echo "=== x11"
            docker run --rm --init --network none --name perdeon-rc-rescue-x11-run --volume "$RESCUE_DIR:/rescue:ro" \
                perdeon-rc-rescue-x11 /rescue/tests/unix/live/x11.sh || FAILED="$FAILED x11"
            ;;
        sway | wlr-randr | gnome | kde)
            image wayland
            run wayland "$suite"
            ;;
        hyprland)
            node=$(find /dev/dri -name 'renderD*' 2>/dev/null | head -n 1)
            if [ -z "$node" ]; then
                echo "=== hyprland skipped: no GPU render node on this machine"
                continue
            fi
            image wayland
            run wayland hyprland --device "$node" --group-add "$(stat -c %g "$node")"
            ;;
        lts)
            image wayland-lts
            for compositor in sway wlr-randr gnome kde; do run wayland-lts "$compositor"; done
            ;;
        *) echo "unknown suite: $suite" >&2; exit 2 ;;
    esac
done
[ -z "$FAILED" ] || { echo "failed:$FAILED" >&2; exit 1; }
