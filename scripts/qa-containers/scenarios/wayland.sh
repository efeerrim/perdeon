# shellcheck shell=bash
# Life-cycle cases shared by every Wayland compositor. Sourced after lib.sh.
#
# A scenario provides
#   PRIMARY, SECONDARY        output names
#   MIRROR                    native | unsupported   (what docs/PLATFORM_MATRIX.md promises)
#   CURTAIN                   native | unsupported   (likewise)
#   compositor_start          starts the compositor and waits until it answers
#   compositor_kill           kills it without a chance to clean up
#   PRIMARY_MODE, SECONDARY_MODE, RESIZED_MODE   WxH@HZ; an empty RESIZED_MODE skips mode changes
#   arrange KEY=VALUE...      sets the native layout; keys: secondary=WxH@HZ, at=X,Y, primary_at=X,Y,
#                             scale=N, transform=N
#   layout                    prints the normalised native layout
#   shot_output NAME FILE     screenshot of a single output
# and optionally
#   NEGATIVE=0                skips the case with an output left of 0,0 where that cannot exist
#   app_on_secondary          fills the secondary output with the window of solid_app
#   output_off / output_on    switches the secondary output off and on again (monitor unplugged)
#   mirrored                  succeeds when the native layout shows both outputs mirrored
#   arrange_pair              needed by pair_case: a third output mirrors the secondary one
#   pictures                  place and outputs of every picture, where one of the outputs is its source

# First compositor socket in the private runtime directory.
wayland_socket() {
    local socket
    for socket in "$XDG_RUNTIME_DIR"/wayland-?; do
        [ -S "$socket" ] && basename "$socket" && return
    done
    return 1
}

defined() { declare -F "$1" >/dev/null; }

shoots_poster() { # OUTPUT POSTER
    local file=$OUT/.wait-$1.png w h
    rm -f "$file"
    shot_output "$1" "$file" || { SEEN="no screenshot"; return 1; }
    read -r w h <<<"$(magick identify -format '%w %h' "$file")"
    shows_poster "$file" 0 0 "$w" "$h" "$2"
}

covered() { # TEXT EVIDENCE [POSTER] : the secondary output shows the poster within 8 s
    local ok=1
    wait_for 8 shoots_poster "$SECONDARY" "${3:-a}" && ok=0
    cp "$OUT/.wait-$SECONDARY.png" "$OUT/$2.png" 2>/dev/null
    if [ "$ok" = 0 ]; then pass "$1"; else fail "$1" "corners, centre: $SEEN"; fi
}

uncovered() { # TEXT OUTPUT EVIDENCE
    sleep 0.5
    if shoots_poster "$2" a || shoots_poster "$2" b; then
        fail "$1" "corners, centre: $SEEN"
    elif [ "$SEEN" = "no screenshot" ]; then
        fail "$1" "$SEEN"
    elif [ -z "${SEEN//ff00ff /}" ]; then
        fail "$1" "covered by a curtain without artwork"
    else
        pass "$1"
    fi
    cp "$OUT/.wait-$2.png" "$OUT/$3.png" 2>/dev/null
}

# app_pixel FILE -> colour at a quarter of the secondary output (inside the top-left quadrant)
app_pixel() {
    local w h
    shot_output "$SECONDARY" "$1" || return 1
    read -r w h <<<"$(magick identify -format '%w %h' "$1")"
    pixel "$1" $((w / 4)) $((h / 4))
}

# Opens a terminal with app id qa-app and a plain #123456 surface.
solid_app() {
    local plain=()
    # Linear blending needs colour management that software rendering ignores.
    foot --check-config --override=gamma-correct-blending=no >/dev/null 2>&1 &&
        plain=(--override=gamma-correct-blending=no)
    foot "${plain[@]}" --app-id=qa-app sh -c 'printf "\033]11;#123456\007\033[?25l"; exec sleep 600' >/dev/null 2>&1 &
    APP_PID=$!
}
app_close() { kill "$APP_PID"; }

native_mode() { pd mode "$1" >"$OUT/mode-$1.out" 2>&1; }

wayland_cases() {
    local explicit=("primary=\"$PRIMARY\"" "outputs=[\"$SECONDARY\"]")
    local primary_size=${PRIMARY_MODE%@*} secondary_size=${SECONDARY_MODE%@*}
    local right=${primary_size%x*} width=${secondary_size%x*}
    local beside=("secondary=$SECONDARY_MODE" "at=$right,200")

    begin discovery
    arrange "${beside[@]}"
    write_config
    pd --json displays >"$OUT/displays.json"
    pd --json capabilities >"$OUT/capabilities.json"
    equal "displays agree with the compositor" \
        "$PRIMARY true $primary_size+0+0 ${PRIMARY_MODE#*@};$SECONDARY false $secondary_size+$right+200 ${SECONDARY_MODE#*@}" \
        "$(jq -r '[.data.outputs | sort_by(.name)[] | select(.geometry != null) |
            "\(.name) \(.is_primary) \(.geometry.width)x\(.geometry.height)+\(.geometry.x)+\(.geometry.y) \(.current_mode.refresh_hz | round)"]
            | join(";")' "$OUT/displays.json")"
    equal "capabilities promise the documented mirroring" "$MIRROR" "$(promised mirroring)"
    equal "capabilities promise the documented curtain" "$CURTAIN" "$(promised poster_surface)"

    begin poster
    record_layout start
    check "daemon starts" daemon_start poster
    if [ "$CURTAIN" = native ]; then
        covered "poster pixels cover the secondary output" poster
        uncovered "primary output is not covered" "$PRIMARY" poster-primary
        equal "status lists the covered output" "$SECONDARY" \
            "$(status '.data.poster_windows | join(",")')"
    else
        uncovered "nothing is drawn without a curtain protocol" "$SECONDARY" poster
        equal "status does not claim a poster" "" "$(status '.data.poster_windows | join(",")')"
    fi
    record_layout poster
    same_layout "starting does not change the layout" start poster

    if [ "$CURTAIN" = native ] && defined app_on_secondary; then
        begin protection
        app_on_secondary
        sleep 1
        equal "standard protection keeps applications usable above the poster" 123456 \
            "$(app_pixel "$OUT/standard.png")"
        write_config protection=strict
        check "reload succeeds" pd reload
        sleep 1.5
        equal "strict protection covers the application" d02020 "$(app_pixel "$OUT/strict.png")"
        app_close
        write_config
        pd reload >/dev/null
    fi

    begin mirror
    if [ "$MIRROR" = native ]; then
        check "mode mirror succeeds" native_mode mirror
        check "the compositor mirrors the outputs" wait_for 5 mirrored
        record_layout mirror
        equal "status reports mirror" mirror "$(status .data.mode)"
        uncovered "poster is gone in mirror mode" "$PRIMARY" mirror
        if [ "$CURTAIN" = native ]; then
            check "mode poster succeeds" native_mode poster
            covered "poster is painted again" returned
        else
            if native_mode poster; then
                fail "mode poster admits that there is no curtain" "exit 0"
            else
                check "mode poster admits that there is no curtain" \
                    grep -qi 'unsupported\|desteklen' "$OUT/mode-poster.out"
            fi
        fi
        record_layout returned
        same_layout "return restores the exact layout" start returned
        arrange "secondary=$SECONDARY_MODE" "at=$right,0" scale=1.5 transform=90
        sleep 2.5
        record_layout scaled-before
        native_mode mirror
        check "a scaled and rotated output can be mirrored" wait_for 5 mirrored
        native_mode poster
        record_layout scaled-returned
        same_layout "return restores scale and rotation" scaled-before scaled-returned
        arrange "${beside[@]}"
        sleep 2.5
    else
        if native_mode mirror; then
            fail "mode mirror is refused" "exit 0"
        else
            pass "mode mirror is refused"
        fi
        check "the refusal says that mirroring is unsupported" \
            grep -qi 'unsupported\|desteklen' "$OUT/mode-mirror.out"
        env -u DBUS_SESSION_BUS_ADDRESS timeout 20 "$PERDEON" --config "$CFG" mode mirror \
            >"$OUT/mode-mirror-no-dbus.out" 2>&1
        check "the refusal is the same without a session bus" \
            grep -qi 'unsupported\|desteklen' "$OUT/mode-mirror-no-dbus.out"
        equal "status stays in poster mode" poster "$(status .data.mode)"
        record_layout refused
        same_layout "a refused mirror leaves the layout alone" start refused
        [ "$CURTAIN" = native ] && covered "the poster stays after a refused mirror" refused
    fi

    if [ "$CURTAIN" = native ]; then
        begin reload
        write_config background=/tmp/poster-b.png
        kill -HUP "$DAEMON_PID"
        covered "SIGHUP repaints the new artwork" sighup b
        if [ "$MIRROR" = native ]; then
            # A compositor that keeps pictures in memory may show the old one, though not every time.
            local poster
            for poster in a b a b; do
                native_mode mirror
                write_config "background=/tmp/poster-$poster.png"
                kill -HUP "$DAEMON_PID"
                sleep 0.5
                native_mode poster
                covered "artwork changed in the mirror shows on return ($poster)" "mirror-$poster" "$poster"
            done
        fi
        write_config
        pd reload >/dev/null

        if [ -n "$RESIZED_MODE" ]; then
            begin resize
            arrange "secondary=$RESIZED_MODE" "at=$right,0"
            covered "poster covers the output after a resolution change" resized
            equal "the new resolution is kept" "${RESIZED_MODE%@*}" "$(current_size)"
        fi

        begin scale
        arrange "secondary=$SECONDARY_MODE" "at=$right,0" scale=2
        covered "poster follows a change to scale 2" scale-2
        arrange "secondary=$SECONDARY_MODE" "at=$right,0" scale=1.5
        covered "poster follows a change to scale 1.5" scale-1.5

        begin transform
        arrange "secondary=$SECONDARY_MODE" "at=$right,0" transform=90
        covered "poster follows a rotation" transform-90
        arrange "${beside[@]}"
    fi

    if defined output_off; then
        begin hotplug
        output_off
        sleep 3
        check "daemon survives losing the output" daemon_ready
        equal "status lists no poster while the output is gone" "" \
            "$(status '.data.poster_windows | join(",")')"
        output_on
        arrange "${beside[@]}"
        if [ "$CURTAIN" = native ]; then
            covered "poster returns with the output" hotplug
        fi
    fi

    begin double-start
    timeout 10 "$PERDEON" daemon --config "$CFG" >"$OUT/second-daemon.log" 2>&1
    local second=$?
    check "second daemon refuses to start" [ "$second" -ne 0 -a "$second" -ne 124 ]
    check "first daemon keeps working" daemon_ready
    isolation_case

    begin quit
    arrange "${beside[@]}"
    sleep 2.5
    check "quit succeeds" pd quit
    daemon_reap
    equal "daemon exits with 0" 0 "$DAEMON_RC"
    uncovered "the poster is removed" "$SECONDARY" quit
    record_layout quit
    same_layout "quit leaves the original layout" start quit

    begin signal-TERM
    daemon_reset
    daemon_start sigterm
    [ "$MIRROR" = native ] && native_mode mirror
    sleep 1
    daemon_signal TERM
    equal "SIGTERM exits with 0" 0 "$DAEMON_RC"
    record_layout sigterm
    same_layout "SIGTERM leaves the original layout" start sigterm

    begin crash
    daemon_reset
    daemon_start crash-before
    [ "$MIRROR" = native ] && native_mode mirror
    sleep 1
    kill -9 "$DAEMON_PID"
    wait "$DAEMON_PID" 2>/dev/null
    uncovered "a killed daemon leaves no poster behind" "$SECONDARY" crash-killed
    check "daemon starts again" daemon_start crash-after
    [ "$CURTAIN" = native ] && covered "the poster is back after a crash" crash-after
    record_layout crash
    same_layout "the layout is intact after a crash and restart" start crash
    pd quit >/dev/null
    daemon_reap

    if [ "$CURTAIN" = native ]; then
        begin scaled-start
        local scale
        for scale in 2 1.5; do
            daemon_reset
            arrange "secondary=$SECONDARY_MODE" "at=$right,0" "scale=$scale"
            record_layout "scaled-$scale"
            daemon_start "scaled-$scale"
            covered "poster fits an output that already has scale $scale" "scaled-start-$scale"
            record_layout "scaled-$scale-started"
            same_layout "scale $scale is left alone" "scaled-$scale" "scaled-$scale-started"
            pd quit >/dev/null
            daemon_reap
        done
    fi

    begin secondary-left
    daemon_reset
    arrange "secondary=$SECONDARY_MODE" at=0,0 "primary_at=$width,0"
    record_layout left
    write_config "${explicit[@]}"
    daemon_start left
    [ "$CURTAIN" = native ] && covered "the configured secondary is covered on the left" left
    uncovered "the configured primary stays free" "$PRIMARY" left-primary
    record_layout left-started
    same_layout "a secondary on the left keeps its place" left left-started
    pd quit >/dev/null
    daemon_reap

    if [ "${NEGATIVE:-1}" = 1 ]; then
        begin negative-coordinates
        daemon_reset
        arrange "secondary=$SECONDARY_MODE" "at=-$width,0" primary_at=0,0
        record_layout negative
        write_config
        equal "the output at 0,0 is the primary" "$PRIMARY" \
            "$(pd --json displays | jq -r '.data.outputs[] | select(.is_primary) | .name')"
        daemon_start negative
        sleep 3
        if [ "$CURTAIN" = native ]; then
            covered "the poster stays on the secondary output" negative
            uncovered "the main output is never covered" "$PRIMARY" negative-primary
        fi
        record_layout negative-started
        same_layout "negative coordinates are preserved" negative negative-started
        pd quit >/dev/null
        daemon_reap
        record_layout negative-quit
        same_layout "quit leaves negative coordinates alone" negative negative-quit
    fi

    begin compositor-death
    daemon_reset
    arrange "${beside[@]}"
    write_config
    daemon_start death
    compositor_kill
    daemon_reap
    check "daemon exits by itself with an error" [ "$DAEMON_RC" -ne 0 -a "$DAEMON_RC" -ne 124 ]
    note "exit status after compositor death (124 = still running)" "$DAEMON_RC"
    daemon_reset
}

# The audience sees one picture on two monitors, and has to see it there again after Perdeon showed
# the main monitor on both.
pair_case() {
    local way mode name
    # Poster mode places the two side by side. As both have the same size, nothing tells afterwards
    # which one was the source.
    record_pair() {
        if [ "$way" != mirror ] && defined pictures; then
            pictures >"$OUT/layout-$1.txt"
        else
            record_layout "$1"
        fi
    }
    begin mirrored-pair
    for way in mirror "mirror poster"; do
        name=pair-${way/ /-}
        arrange_pair
        record_pair "$name-before"
        write_config
        daemon_start "$name"
        check "all three monitors show the main one" native_mode mirror
        for mode in ${way#mirror}; do native_mode "$mode"; done
        sleep 1
        pd quit >/dev/null
        daemon_reap
        record_pair "$name-after"
        same_layout "two monitors mirror only each other again after: $way, quit" \
            "$name-before" "$name-after"
        daemon_reset
    done
}

# promised CAPABILITY : what `perdeon capabilities` claims, reduced to native | unsupported
promised() {
    case $(jq -r ".data.$1.state" "$OUT/capabilities.json") in
        supported | degraded) echo native ;;
        *) echo unsupported ;;
    esac
}

current_size() {
    pd --json displays |
        jq -r --arg n "$SECONDARY" '.data.outputs[] | select(.name == $n).current_mode | "\(.width)x\(.height)"'
}
