# shellcheck shell=bash
# Shared assertions for the rescue tool tests. Sourced; bash 3.2 compatible.

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
RESCUE=${RESCUE:-$(cd "$HERE/../.." && pwd)/perdeon-rescue.sh}
PASSED=0
FAILED=0

pass() {
    PASSED=$((PASSED + 1))
    printf '  ok    %s\n' "$1"
}

fail() {
    FAILED=$((FAILED + 1))
    printf '  FAIL  %s\n' "$1"
    [ -z "${2:-}" ] || printf '%s\n' "$2" | sed 's/^/        /'
}

section() { printf '\n%s\n' "$1"; }

# expect_exit CODE NAME COMMAND... - runs the command, checks its exit code, keeps output in $OUTPUT.
expect_exit() {
    local want=$1 name=$2 got
    shift 2
    OUTPUT=$("$@" 2>&1)
    got=$?
    if [ "$got" -eq "$want" ]; then pass "$name"; else fail "$name (exit $got, expected $want)" "$OUTPUT"; fi
}

expect_equal() { # NAME EXPECTED ACTUAL
    if [ "$2" = "$3" ]; then pass "$1"; else fail "$1" "expected: $2
actual:   $3"; fi
}

expect_contains() { # NAME NEEDLE TEXT
    case $3 in *"$2"*) pass "$1" ;; *) fail "$1" "missing: $2
in: $3" ;; esac
}

# wait_for SECONDS COMMAND... - polls until the command succeeds.
wait_for() {
    local tries=$(($1 * 5))
    shift
    while ! "$@" >/dev/null 2>&1; do
        tries=$((tries - 1))
        [ $tries -gt 0 ] || return 1
        sleep 0.2
    done
}

summary() {
    printf '\n%s: %d passed, %d failed\n' "$1" "$PASSED" "$FAILED"
    [ "$FAILED" -eq 0 ]
}
