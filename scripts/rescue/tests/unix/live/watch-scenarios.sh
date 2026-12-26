# shellcheck shell=bash
# Watchdog scenarios shared by every live backend. The caller defines:
#   break_layout     changes the layout      layout_now   prints the native layout, comparable text
# and sets SCRATCH. Uses lib.sh.

# A stand-in for the QA harness: arms the watchdog, waits until it is ready, breaks the layout, hangs.
write_fake_harness() {
    cat >"$SCRATCH/harness.sh" <<'HARNESS'
#!/usr/bin/env bash
dir=$1 rescue=$2 timeout=$3
"$rescue" watch --dir "$dir" --pid $$ --timeout "$timeout" &
echo $$ >"$dir/harness.pid"
until [ -e "$dir/watch.ready" ]; do sleep 0.1; done
. "$dir/break.sh"
touch "$dir/broken"
[ -z "$4" ] || touch "$dir/done"
sleep 600
HARNESS
    chmod +x "$SCRATCH/harness.sh"
}

prepare_run() { # NAME
    RUN=$SCRATCH/$1
    "$RESCUE" snapshot --dir "$RUN" >/dev/null || fail "$1: snapshot"
    { declare -f break_layout; echo break_layout; } >"$RUN/break.sh"
    BEFORE=$(layout_now)
}

watch_pid() { sed -n 's/^pid=//p' "$RUN/watch.ready"; }
watch_is_gone() { ! kill -0 "$(watch_pid)" 2>/dev/null; }

expect_rescued() { # NAME REASON
    if wait_for 25 test -e "$RUN/rescued"; then
        expect_contains "$1: reason" "reason=$2" "$(cat "$RUN/rescued")"
        expect_contains "$1: outcome" "outcome=restored" "$(cat "$RUN/rescued")"
    else
        fail "$1: watchdog never acted" "$(cat "$RUN/watch.log" 2>&1)"
    fi
    expect_equal "$1: native layout is back" "$BEFORE" "$(layout_now)"
    if wait_for 5 watch_is_gone; then pass "$1: watchdog exited"; else fail "$1: watchdog still running"; fi
}

# A real executable called perdeon, so the name check sees what it would see in a kit.
start_fake_daemon() { # stubborn|polite
    mkdir -p "$SCRATCH/bin"
    [ -x "$SCRATCH/bin/perdeon" ] || cp "$BASH" "$SCRATCH/bin/perdeon"
    if [ "$1" = stubborn ]; then
        "$SCRATCH/bin/perdeon" -c 'trap "" TERM; while :; do sleep 0.2; done' &
    else
        "$SCRATCH/bin/perdeon" -c 'while :; do sleep 0.2; done' &
    fi
    DAEMON=$!
    echo "$DAEMON" >"$RUN/daemon.pid"
}

process_is_gone() { ! kill -0 "$1" 2>/dev/null || grep -q '^State:.*Z' "/proc/$1/status"; }

watch_scenarios() {
    write_fake_harness

    section "watch: harness killed with SIGKILL, stubborn daemon left behind"
    prepare_run killed
    start_fake_daemon stubborn
    "$SCRATCH/harness.sh" "$RUN" "$RESCUE" 300 "" >/dev/null 2>&1 &
    wait_for 15 test -e "$RUN/broken" || fail "killed: harness did not start"
    if [ "$BEFORE" = "$(layout_now)" ]; then fail "killed: the layout was not broken first"; fi
    kill -9 "$(cat "$RUN/harness.pid")"
    expect_rescued killed parent-exited
    if process_is_gone "$DAEMON"; then pass "killed: test daemon stopped"; else fail "killed: test daemon still running"; fi

    section "watch: timeout while the harness hangs"
    prepare_run timeout
    start_fake_daemon polite
    "$SCRATCH/harness.sh" "$RUN" "$RESCUE" 4 "" >/dev/null 2>&1 &
    expect_rescued timeout timeout
    if process_is_gone "$DAEMON"; then pass "timeout: test daemon stopped"; else fail "timeout: test daemon still running"; fi
    kill -9 "$(cat "$RUN/harness.pid")"

    section "watch: finished normally"
    prepare_run finished
    "$SCRATCH/harness.sh" "$RUN" "$RESCUE" 300 "done" >/dev/null 2>&1 &
    wait_for 15 test -e "$RUN/done" || fail "finished: harness did not start"
    if wait_for 5 watch_is_gone; then pass "finished: watchdog exited"; else fail "finished: watchdog still running"; fi
    if [ -e "$RUN/rescued" ]; then fail "finished: watchdog acted"; else pass "finished: watchdog did not act"; fi
    if [ "$BEFORE" = "$(layout_now)" ]; then fail "finished: layout was touched"; else pass "finished: layout left alone"; fi
    kill -9 "$(cat "$RUN/harness.pid")"
    expect_exit 0 "finished: restore puts it back" "$RESCUE" restore --dir "$RUN"
    expect_equal "finished: native layout is back" "$BEFORE" "$(layout_now)"

    section "watch: terminal receives Ctrl+C and is closed"
    prepare_run terminal
    python3 - "$SCRATCH/harness.sh" "$RUN" "$RESCUE" <<'PYTHON'
import os, pty, sys, time
harness, run, rescue = sys.argv[1:]
pid, terminal = pty.fork()
if pid == 0:
    os.execv(harness, [harness, run, rescue, "300", ""])
while not os.path.exists(run + "/broken"):
    time.sleep(0.1)
os.write(terminal, b"\x03")
time.sleep(0.3)
os.close(terminal)
os.waitpid(pid, 0)
PYTHON
    expect_rescued terminal parent-exited

    section "watch: asked to terminate before the test finished"
    prepare_run terminated
    "$SCRATCH/harness.sh" "$RUN" "$RESCUE" 300 "" >/dev/null 2>&1 &
    wait_for 15 test -e "$RUN/broken"
    kill -TERM "$(watch_pid)"
    expect_rescued terminated terminated
    kill -9 "$(cat "$RUN/harness.pid")"
}
