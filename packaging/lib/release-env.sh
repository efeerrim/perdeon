# shellcheck shell=bash
# Shared environment for distributable Unix builds. Source it; it changes nothing on disk and is
# never used by a developer's plain `cargo build`.
#
#   source packaging/lib/release-env.sh
#   perdeon_release_env "$REPO_ROOT" [TARGET_DIR]
#
# rustc embeds the absolute source path of every panic location, which would publish the build
# machine's user name and directory layout inside each binary. Paths are remapped to neutral roots.

perdeon_release_env() {
    local repo_root="$1"
    local target_dir="${2:-$repo_root/target}"
    local cargo_home="${CARGO_HOME:-$HOME/.cargo}"
    local sysroot sep=$'\x1f' flags="" from to
    sysroot="$(rustc --print sysroot)"

    # rustc applies the LAST matching prefix, so the list runs from general to specific.
    local -a remaps=(
        "$HOME=/build"
        "$repo_root=/perdeon"
        "$target_dir=/perdeon/target"
        "$sysroot=/rust"
        "$cargo_home=/cargo"
    )
    local remap
    for remap in "${remaps[@]}"; do
        from="${remap%=*}"
        to="${remap##*=}"
        [[ -n "$from" && "$from" != "/" ]] || continue
        flags+="${flags:+$sep}--remap-path-prefix=$from=$to"
    done

    # CARGO_ENCODED_RUSTFLAGS replaces RUSTFLAGS and every `rustflags` key in cargo config files, so
    # flags the caller exported are carried over explicitly. Paths containing spaces stay intact.
    local flag
    for flag in ${RUSTFLAGS:-}; do
        flags+="$sep$flag"
    done
    export CARGO_ENCODED_RUSTFLAGS="$flags"
    unset RUSTFLAGS

    # One timestamp for every packaged file: the commit being packaged, never the wall clock.
    if [[ -z "${SOURCE_DATE_EPOCH:-}" ]]; then
        SOURCE_DATE_EPOCH="$(git -C "$repo_root" log -1 --format=%ct 2>/dev/null || echo 0)"
    fi
    # Zip timestamps start in 1980; an older (or missing) commit time is lifted to that floor.
    if (( SOURCE_DATE_EPOCH < 315619200 )); then
        SOURCE_DATE_EPOCH=315619200
    fi
    export SOURCE_DATE_EPOCH
    export LC_ALL=C TZ=UTC
    umask 022
}

# CFBundleVersion accepts three numeric components. Order builds by release,
# then beta < rc < final, then the iteration within that stage.
perdeon_macos_build_number() {
    local version="$1" release stage serial
    if [[ ! "$version" =~ ^([0-9]+)\.([0-9]{1,2})\.([0-9]{1,2})(-(beta|rc)\.([1-9][0-9]*))?$ ]]; then
        echo "Expected a release, beta or rc with two-digit or shorter minor and patch versions." >&2
        return 2
    fi
    release=$((10#${BASH_REMATCH[1]} * 10000 + 10#${BASH_REMATCH[2]} * 100 + 10#${BASH_REMATCH[3]}))
    serial="${BASH_REMATCH[6]:-0}"
    case "${BASH_REMATCH[5]:-}" in
        beta) stage=1 ;;
        rc) stage=2 ;;
        *) stage=3 ;;
    esac
    printf '%s.%s.%s\n' "$release" "$stage" "$serial"
}

# perdeon_tar_gz ARCHIVE PARENT_DIR ENTRY — GNU tar archive without the builder's account or times.
perdeon_tar_gz() {
    tar --sort=name --format=gnu --owner=0 --group=0 --numeric-owner \
        --mtime="@${SOURCE_DATE_EPOCH}" -C "$2" -cf - "$3" | gzip -9n > "$1"
}

# perdeon_check_glibc BINARY [FLOOR] — fail when BINARY needs a newer GLIBC than FLOOR.
perdeon_check_glibc() {
    local binary="$1" floor="${2:-2.31}" needed
    needed="$(objdump -T "$binary" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/GLIBC_//' | sort -Vu | tail -n 1)"
    if [[ -z "$needed" ]]; then
        echo "ERROR: no GLIBC symbol versions found in $binary" >&2
        return 1
    fi
    if [[ "$(printf '%s\n%s\n' "$needed" "$floor" | sort -V | tail -n 1)" != "$floor" ]]; then
        echo "ERROR: $binary needs GLIBC $needed, newer than the supported floor $floor." >&2
        echo "       Build it with packaging/linux/run-in-glibc231.sh." >&2
        return 1
    fi
    echo "GLIBC floor ok: $(basename "$binary") needs $needed (limit $floor)"
}

# perdeon_macos_deployment_target REPO_ROOT — link for the oldest macOS that Info.plist promises.
perdeon_macos_deployment_target() {
    MACOSX_DEPLOYMENT_TARGET="$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' \
        "$1/packaging/macos/Info.plist")"
    export MACOSX_DEPLOYMENT_TARGET
}

# perdeon_check_macho BINARY ARCH... — the binary has exactly these slices, and each slice runs on
# MACOSX_DEPLOYMENT_TARGET.
perdeon_check_macho() {
    local binary="$1" arch archs minimum
    shift
    archs="$(lipo -archs "$binary" | tr ' ' '\n' | sort | xargs)"
    if [[ "$archs" != "$(printf '%s\n' "$@" | sort | xargs)" ]]; then
        echo "ERROR: $(basename "$binary") contains '$archs', expected '$*'." >&2
        return 1
    fi
    for arch in "$@"; do
        # LC_BUILD_VERSION calls it minos; the older LC_VERSION_MIN_MACOSX calls it version.
        minimum="$(otool -arch "$arch" -l "$binary" |
            awk '/LC_BUILD_VERSION|LC_VERSION_MIN_MACOSX/ { found = 1 }
                 found && ($1 == "minos" || $1 == "version") { print $2; found = 0 }' | sort -V | tail -n 1)"
        if [[ -z "$minimum" ||
            "$(printf '%s\n%s\n' "$minimum" "$MACOSX_DEPLOYMENT_TARGET" | sort -V | tail -n 1)" != "$MACOSX_DEPLOYMENT_TARGET" ]]; then
            echo "ERROR: $(basename "$binary") ($arch) needs macOS '${minimum:-unknown}', newer than $MACOSX_DEPLOYMENT_TARGET." >&2
            return 1
        fi
        echo "macOS floor ok: $(basename "$binary") ($arch) needs $minimum (limit $MACOSX_DEPLOYMENT_TARGET)"
    done
}
