#!/usr/bin/env bash
# Runs the live display-server scenarios against a real Perdeon binary in throwaway containers.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
perdeon=$root/target/release/perdeon
out=${TMPDIR:-/tmp}/perdeon-qa-containers
qa='' rescue=''

# target -> "image stage:scenario"
declare -A targets=(
    [xorg]=xorg:xorg [xorg-xfwm4]=xorg:xorg [xorg-muffin]=cinnamon:xorg
    [sway]=wlroots:sway [labwc]=wlroots:labwc [weston]=wlroots:weston
    [kwin]=kwin:kwin [gnome]=gnome:gnome [gnome-extension]=gnome:gnome
    [sway-arch]=arch-wlroots:sway [labwc-arch]=arch-wlroots:labwc
    [kwin-arch]=arch-kwin:kwin [gnome-arch]=arch-gnome:gnome
    [gnome-arch-extension]=arch-gnome:gnome
)
order=(xorg xorg-xfwm4 xorg-muffin sway sway-arch labwc labwc-arch weston kwin kwin-arch gnome
    gnome-extension gnome-arch gnome-arch-extension)

usage() {
    cat <<USAGE
Usage: ${0##*/} [options] <target>... | all

Targets: ${order[*]}

  --perdeon PATH   binary under test (default: target/release/perdeon)
  --out DIR        evidence directory (default: $out)
  --qa PATH        also run this perdeon-qa binary (needs --rescue)
  --rescue PATH    rescue tool used by perdeon-qa as the independent oracle

The binary must run inside Debian 13; build it with packaging/linux/build-glibc-compat.sh or on an
equally old host. Exit code: 0 all checks passed, 1 a check failed, 2 usage.
USAGE
}

die() { echo "${0##*/}: $*" >&2; exit 2; }

selected=()
while [ $# -gt 0 ]; do
    case $1 in
        --perdeon) perdeon=${2:?}; shift ;;
        --out) out=${2:?}; shift ;;
        --qa) qa=${2:?}; shift ;;
        --rescue) rescue=${2:?}; shift ;;
        -h | --help) usage; exit 0 ;;
        all) selected=("${order[@]}") ;;
        -*) die "unknown option $1 (see --help)" ;;
        *) [ -n "${targets[$1]:-}" ] || die "unknown target '$1' (see --help)"; selected+=("$1") ;;
    esac
    shift
done
[ ${#selected[@]} -gt 0 ] || { usage >&2; exit 2; }
[ -x "$perdeon" ] || die "no Perdeon binary at $perdeon (use --perdeon)"
[ -z "$qa" ] || [ -n "$rescue" ] || die "--qa needs --rescue"

container=''
trap '[ -z "$container" ] || docker rm --force "$container" >/dev/null 2>&1 || true' EXIT

failed=()
for target in "${selected[@]}"; do
    stage=${targets[$target]%%:*} scenario=${targets[$target]##*:}
    image=perdeon-rc-$stage evidence=$out/$target container=perdeon-rc-live-$target-$$
    echo "### $target"
    docker build --quiet --target "$stage" --tag "$image" --build-arg "QA_UID=$(id -u)" \
        --label perdeon.qa-containers=1 "$here" >/dev/null
    mkdir -p "$evidence"
    mounts=(--volume "$(realpath "$perdeon"):/opt/perdeon/perdeon:ro"
        --volume "$here/scenarios:/scenarios:ro" --volume "$root/contrib:/contrib:ro"
        --volume "$(realpath "$evidence"):/out")
    [ -z "$qa" ] || mounts+=(--volume "$(realpath "$qa"):/opt/perdeon/perdeon-qa:ro"
        --volume "$(realpath "$rescue"):/opt/perdeon/perdeon-rescue.sh:ro")
    # No network, no capabilities, no host devices, no host sockets: a scenario can only ever reach
    # the display server it starts itself.
    if ! timeout 1800 docker run --rm --name "$container" --network none --cap-drop ALL \
        --security-opt no-new-privileges --user "$(id -u):$(id -g)" --init --pids-limit 2048 \
        --memory 4g --shm-size 1g --tmpfs /tmp:exec,mode=1777 --env "TARGET=$target" \
        "${mounts[@]}" "$image" dbus-run-session bash "/scenarios/$scenario.sh" 2>&1 |
        tee "$evidence/run.log"; then
        failed+=("$target")
    fi
done

if [ ${#failed[@]} -gt 0 ]; then
    echo "FAILED: ${failed[*]}" >&2
    exit 1
fi
