#!/bin/bash
# Fake rescue tool with the real command line and exit codes; the layout is $FAKE_WORLD/layout.
W=$FAKE_WORLD
action=$1
shift
while (($#)); do
    case $1 in
        --dir) dir=$2 ;;
        --pid) pid=$2 ;;
        --timeout) limit=$2 ;;
    esac
    shift 2
done
echo "$action" >>"$W/rescue-calls"
fault() { [[ " ${FAKE_FAULTS:-} " == *" $1 "* ]]; }
restore() {
    fault restore-fails && return 1
    cp "$dir/snapshot.native" "$W/layout"
}

case $action in
    snapshot)
        fault rescue-unsupported && exit 3
        fault snapshot-fails && exit 1
        cp "$W/layout" "$dir/snapshot.native"
        ;;
    restore) restore ;;
    verify)
        fault baseline-differs && exit 4
        cmp -s "$W/layout" "$dir/snapshot.native" || { echo "HDMI-9: x 1920 -> 0" >&2; exit 4; }
        ;;
    watch)
        fault watch-dies && exit 1
        # The session id proves that the harness detached the watchdog from the terminal.
        ps -o sid= -p $$ | tr -d ' ' >"$W/watch-sid"
        echo $$ >"$W/watch-pid"
        touch "$dir/watch.ready"
        SECONDS=0
        until [ -e "$dir/done" ]; do
            if ! kill -0 "$pid" 2>/dev/null || ((SECONDS >= limit)); then
                [ -f "$dir/daemon.pid" ] && kill -KILL "$(cat "$dir/daemon.pid")" 2>/dev/null
                restore
                echo "reason=parent-exited" >"$dir/rescued"
                exit 0
            fi
            sleep 0.05
        done
        ;;
    *) exit 2 ;;
esac
