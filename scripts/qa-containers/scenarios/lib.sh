# shellcheck shell=bash
# Shared helpers for the live display-server scenarios. Sourced inside the container only.
#
# Contract with run.sh: the binary under test is /opt/perdeon/perdeon, evidence goes to $OUT, and
# the scenario exits 0 only when every check passed.

set -u -o pipefail

OUT=${OUT:-/out}
PERDEON=${PERDEON:-/opt/perdeon/perdeon}
FAILED=0
PASSED=0
CASE=setup
DAEMON_PID=

# --- Reporting -------------------------------------------------------------------------------

record() { # status, text, detail
    printf '%s\t%s\t%s\t%s\n' "$CASE" "$1" "$2" "${3:-}" >>"$OUT/results.tsv"
    printf '  %-5s %s%s\n' "$1" "$2" "${3:+  [$3]}"
}
pass() { PASSED=$((PASSED + 1)); record PASS "$@"; }
fail() { FAILED=$((FAILED + 1)); record FAIL "$@"; }
skip() { record SKIP "$@"; }
note() { record NOTE "$@"; }

begin() { # case name
    CASE=$1
    printf '\n== %s\n' "$CASE"
}

# check TEXT COMMAND... : passes when COMMAND succeeds.
check() {
    local text=$1
    shift
    if "$@" >/dev/null 2>&1; then pass "$text"; else fail "$text"; fi
}

# equal TEXT EXPECTED ACTUAL
equal() {
    if [ "$2" = "$3" ]; then
        pass "$1"
    else
        fail "$1" "expected '$(oneline "$2")', got '$(oneline "$3")'"
    fi
}


oneline() { printf '%s' "$1" | tr '\n' ';' | cut -c1-400; }

finish() {
    printf '\n%s passed, %s failed\n' "$PASSED" "$FAILED"
    [ "$FAILED" -eq 0 ]
}

# wait_for SECONDS COMMAND... : polls until COMMAND succeeds.
wait_for() {
    local deadline=$((SECONDS + $1))
    shift
    until "$@" >/dev/null 2>&1; do
        [ "$SECONDS" -ge "$deadline" ] && return 1
        sleep 0.2
    done
}

# --- Isolated Perdeon environment ------------------------------------------------------------

sandbox() {
    export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/run
    export XDG_CONFIG_HOME=$HOME/.config XDG_STATE_HOME=$HOME/.local/state
    export XDG_DATA_HOME=$HOME/.local/share XDG_CACHE_HOME=$HOME/.cache
    export PERDEON_STATE_DIR=/tmp/perdeon-state PERDEON_IPC_ENDPOINT=/tmp/run/perdeon-qa.sock
    # These scenarios own the manual restart after a crash.
    export PERDEON_EXTERNAL_SUPERVISOR=1
    mkdir -p "$XDG_CONFIG_HOME" "$XDG_STATE_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
    mkdir -p -m 0700 "$XDG_RUNTIME_DIR" "$PERDEON_STATE_DIR"
    unset DISPLAY WAYLAND_DISPLAY SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE XDG_CURRENT_DESKTOP
    CFG=/tmp/perdeon-qa.toml
    poster_image /tmp/poster-a.png '#d02020' '#20b020' '#2040d0' '#d0c020'
    poster_image /tmp/poster-b.png '#20b0b0' '#b020b0' '#e08020' '#808080'
    : >"$OUT/results.tsv"
}

# Synthetic four-quadrant artwork: each corner has its own colour, so a screenshot proves coverage,
# orientation and scaling at once.
poster_image() { # file, top-left, top-right, bottom-left, bottom-right
    magick -size 960x540 "xc:$2" "xc:$3" +append /tmp/.top.png
    magick -size 960x540 "xc:$4" "xc:$5" +append /tmp/.bottom.png
    magick /tmp/.top.png /tmp/.bottom.png -append "$1"
}

# write_config [KEY=VALUE...] : keys are primary, outputs, background, protection, window, pointer,
# evacuate, restore, placement.
write_config() {
    local primary='"auto"' outputs='"auto"' background=/tmp/poster-a.png protection=standard
    local window=ewmh-below pointer=block_poster_outputs evacuate=false restore=snapshot
    local placement=right_of_primary arg
    for arg in "$@"; do local "${arg%%=*}=${arg#*=}"; done
    cat >"$CFG" <<EOF
schema_version = 1
[general]
primary = $primary
poster_outputs = $outputs
pointer_jail = true
pointer_policy = "$pointer"
[poster]
background = "$background"
background_color = "#ff00ff"
fit = "zoom"
protection_mode = "$protection"
window_mode = "$window"
evacuate_windows = $evacuate
[mirror]
restore_mode = "$restore"
placement = "$placement"
[triggers]
processes = ["perdeon-qa-no-such-process"]
EOF
}

pd() { timeout 20 "$PERDEON" --config "$CFG" "$@"; }
status() { pd --json status | jq -r "$1"; }
daemon_ready() { [ "$(status .ok 2>/dev/null)" = true ]; }

# daemon_start LOGNAME [ARGS...]
daemon_start() {
    local log=$OUT/daemon-$1.log
    shift
    "$PERDEON" daemon --config "$CFG" --log-level debug "$@" >"$log" 2>&1 &
    DAEMON_PID=$!
    wait_for 15 daemon_ready
}

daemon_alive() { [ -n "$DAEMON_PID" ] && kill -0 "$DAEMON_PID" 2>/dev/null; }
daemon_gone() { ! daemon_alive; }

# daemon_signal SIGNAL : sends SIGNAL, waits for the exit and sets DAEMON_RC (124 = still running).
daemon_signal() {
    kill "-$1" "$DAEMON_PID" 2>/dev/null
    daemon_reap
}

# daemon_reap : waits for the daemon to exit by itself and sets DAEMON_RC (124 = still running).
daemon_reap() {
    if wait_for 10 daemon_gone; then
        wait "$DAEMON_PID" 2>/dev/null
        DAEMON_RC=$?
    else
        DAEMON_RC=124
    fi
}

# Leaves no daemon and no recovery state behind, so cases cannot influence each other.
daemon_reset() {
    if daemon_alive; then
        kill -9 "$DAEMON_PID" 2>/dev/null
        wait "$DAEMON_PID" 2>/dev/null
    fi
    DAEMON_PID=
    rm -rf "${PERDEON_STATE_DIR:?}"/* "$PERDEON_IPC_ENDPOINT"
}

# --- Screenshot assertions -------------------------------------------------------------------

# pixel FILE X Y -> RRGGBB
pixel() {
    magick "$1" -crop "1x1+$2+$3" +repage -depth 8 txt:- | grep -oE '#[0-9A-Fa-f]{6}' | head -1 |
        tr -d '#' | tr '[:upper:]' '[:lower:]'
}

near() { # RRGGBB RRGGBB : equal within a small per-channel tolerance (dithering, scaling)
    local i a b
    [ -n "$1" ] || return 1
    for i in 0 2 4; do
        a=$((16#${1:i:2})) b=$((16#${2:i:2}))
        [ $((a > b ? a - b : b - a)) -le 12 ] || return 1
    done
}

# shows_poster FILE X Y W H NAME : checks the four corners (4 px inset) of an output and four points
# around its centre against the quadrant colours of poster NAME (a or b). The centre catches a
# poster that covers the output but was drawn for another size.
shows_poster() {
    local file=$1 x=$2 y=$3 w=$4 h=$5 want i column row ok=0
    case $6 in
        a) want=(d02020 20b020 2040d0 d0c020) ;;
        b) want=(20b0b0 b020b0 e08020 808080) ;;
    esac
    local left=$((w * 45 / 100)) right=$((w * 55 / 100)) top=$((h * 45 / 100)) bottom=$((h * 55 / 100))
    local points=(
        "4 4" "$((w - 5)) 4" "4 $((h - 5))" "$((w - 5)) $((h - 5))"
        "$left $top" "$right $top" "$left $bottom" "$right $bottom"
    )
    SEEN=
    for i in "${!points[@]}"; do
        read -r column row <<<"${points[i]}"
        SEEN+="$(pixel "$file" $((x + column)) $((y + row))) "
        near "$(cut -d' ' -f$((i + 1)) <<<"$SEEN")" "${want[i % 4]}" || ok=1
    done
    return $ok
}

# check_poster TEXT FILE X Y W H NAME
check_poster() {
    local text=$1
    shift
    if shows_poster "$@"; then pass "$text"; else fail "$text" "corners, centre: $SEEN"; fi
}

check_no_poster() { # TEXT FILE X Y W H NAME
    local text=$1
    shift
    if shows_poster "$@"; then fail "$text" "corners, centre: $SEEN"; else pass "$text"; fi
}

# --- Cases shared by every target ------------------------------------------------------------
#
# A scenario provides layout: the normalised native layout on stdout.

record_layout() { layout >"$OUT/layout-$1.txt"; }

same_layout() { # TEXT BEFORE AFTER
    local before=$OUT/layout-$2.txt after=$OUT/layout-$3.txt
    if [ "$(<"$before")" = "$(<"$after")" ]; then
        pass "$1"
    else
        fail "$1" "was: $(oneline "$(comm -23 <(sort "$before") <(sort "$after"))") now: $(oneline "$(comm -13 <(sort "$before") <(sort "$after"))")"
    fi
}

# An explicit endpoint must never fall back to whichever daemon owns the session bus name: test
# instances would otherwise control the daemon the user depends on.
isolation_case() {
    PERDEON_IPC_ENDPOINT=$XDG_RUNTIME_DIR/absent.sock pd quit >"$OUT/foreign-quit.out" 2>&1
    sleep 1
    if daemon_ready; then
        pass "a client bound to another endpoint cannot stop this daemon"
    else
        fail "a client bound to another endpoint cannot stop this daemon" \
            "$(oneline "$(cat "$OUT/foreign-quit.out")")"
        daemon_reset
        daemon_start restarted
    fi
}

# harness_case : runs the perdeon-qa layout stage when run.sh mounted it. It has to leave the layout
# alone, also when it refuses to start because the session offers no independent way back.
harness_case() {
    [ -x /opt/perdeon/perdeon-qa ] || return 0
    begin perdeon-qa
    record_layout qa-before
    env -u PERDEON_STATE_DIR -u PERDEON_IPC_ENDPOINT \
        timeout 300 /opt/perdeon/perdeon-qa layout --perdeon "$PERDEON" \
        --rescue /opt/perdeon/perdeon-rescue.sh --out "$OUT/perdeon-qa-layout.txt" --lang en \
        --non-interactive --yes-change-layout >"$OUT/perdeon-qa.log" 2>&1
    local code=$?
    if [ "$code" = 3 ]; then
        skip "perdeon-qa layout" "it refused to start, see perdeon-qa.log"
    else
        equal "perdeon-qa layout passes" 0 "$code"
    fi
    record_layout qa-after
    same_layout "perdeon-qa leaves the layout untouched" qa-before qa-after
}
