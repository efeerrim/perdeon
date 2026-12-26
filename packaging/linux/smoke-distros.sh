#!/usr/bin/env bash
# Smoke-test finished Linux packages on clean distributions, each in a throwaway container with its
# own virtual X server (Xvfb, one virtual display). This proves start-up, libraries, launchers and
# the package life cycle; it is not a hardware test.
#
#   packaging/linux/smoke-distros.sh [--kit KIT.tar.gz] [--deb PACKAGE.deb] [--reports DIR]
#
# The kit runs on every distribution below, the .deb on Debian 11 and Ubuntu 24.04.
set -euo pipefail

KIT="" DEB="" REPORTS=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --kit) KIT="$(realpath "${2:?}")" ;;
        --deb) DEB="$(realpath "${2:?}")" ;;
        --reports) mkdir -p "${2:?}" && REPORTS="$(realpath "$2")" ;;
        *) echo "Usage: $0 [--kit KIT.tar.gz] [--deb PACKAGE.deb] [--reports DIR]" >&2; exit 2 ;;
    esac
    shift 2
done
if [[ -z "$KIT$DEB" ]]; then
    echo "Usage: $0 [--kit KIT.tar.gz] [--deb PACKAGE.deb] [--reports DIR]" >&2
    exit 2
fi

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
if ENGINE="$(command -v docker)"; then
    USER_ARGS=(--user "$(id -u):$(id -g)")
elif ENGINE="$(command -v podman)"; then
    USER_ARGS=(--userns=keep-id)
else
    echo "Error: neither docker nor podman is installed." >&2
    exit 1
fi
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

APT_INSTALL='apt-get update && apt-get install -y --no-install-recommends xvfb x11-xserver-utils procps'
# Debian 11 packages now live in the archive; see Dockerfile.glibc231.
DEBIAN11_SOURCES="printf 'deb [check-valid-until=no] http://archive.debian.org/%s main\n' \
'debian bullseye' 'debian-security bullseye-security' > /etc/apt/sources.list"

# name | base image | preparation
DISTROS=(
    "debian11|debian:11|$DEBIAN11_SOURCES && $APT_INSTALL"
    "ubuntu2204|ubuntu:22.04|$APT_INSTALL"
    "ubuntu2404|ubuntu:24.04|$APT_INSTALL"
    "fedora|fedora:latest|dnf -y install xorg-x11-server-Xvfb xrandr procps-ng tar gzip findutils"
)

FAILED=()
for entry in "${DISTROS[@]}"; do
    IFS='|' read -r name base prepare <<<"$entry"
    image="perdeon-rc-smoke-$name:local"
    echo "### $name ($base)"
    if ! printf 'FROM %s\nRUN %s\n' "$base" "$prepare" |
        "$ENGINE" build --quiet -t "$image" - >/dev/null; then
        FAILED+=("$name: image")
        continue
    fi
    common=(run --rm --name "perdeon-rc-smoke-$name-$$" -v "$REPO_ROOT/packaging:/packaging:ro")

    if [[ -n "$KIT" ]]; then
        out="${REPORTS:-$WORK}/$name"
        mkdir -p "$out"
        code=0
        # The kit runs as an ordinary user with a home of its own, like on a real desktop.
        "$ENGINE" "${common[@]}" "${USER_ARGS[@]}" -e HOME=/tmp/home -e XDG_RUNTIME_DIR=/tmp/run \
            -v "$KIT:/kit/$(basename "$KIT"):ro" -v "$out:/reports" "$image" bash -c '
                mkdir -p "$HOME" && mkdir -m 0700 "$XDG_RUNTIME_DIR"
                Xvfb :88 -screen 0 1920x1080x24 -nolisten tcp >/dev/null 2>&1 &
                sleep 1
                DISPLAY=:88 /packaging/rc/smoke-kit.sh "/kit/$1" /reports
            ' _ "$(basename "$KIT")" >"$out/smoke.txt" 2>&1 || code=$?
        grep -E '^(ok|checks|::error|::warning)' "$out/smoke.txt" || true
        [[ $code -eq 0 ]] || FAILED+=("$name: kit (exit code $code)")
    fi

    if [[ -n "$DEB" && "$name" =~ ^(debian11|ubuntu2404)$ ]]; then
        "$ENGINE" "${common[@]}" -v "$DEB:/deb/$(basename "$DEB"):ro" "$image" \
            /packaging/linux/smoke-deb.sh "/deb/$(basename "$DEB")" || FAILED+=("$name: deb")
    fi
done

if [[ ${#FAILED[@]} -gt 0 ]]; then
    printf 'Distribution smoke test FAILED: %s\n' "${FAILED[@]}" >&2
    exit 1
fi
echo "Distribution smoke test PASSED."
