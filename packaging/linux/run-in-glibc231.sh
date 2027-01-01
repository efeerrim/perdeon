#!/usr/bin/env bash
# Run a command inside the Debian 11 (GLIBC 2.31) build container with the repository mounted.
#
#   packaging/linux/run-in-glibc231.sh packaging/linux/build-release.sh 0.4.0-beta.1 amd64
#   packaging/linux/run-in-glibc231.sh packaging/rc/build-kit-unix.sh linux-x86_64
#
# The command runs as the calling user, so build output is never root-owned. Cargo's home stays in a
# container volume (PERDEON_CARGO_VOLUME) and the target directory defaults to the git-ignored
# target-glibc231/ (PERDEON_TARGET_DIR may point outside the repository).
set -euo pipefail

if [[ $# -eq 0 ]]; then
    echo "Usage: $0 COMMAND [ARGS...]" >&2
    exit 2
fi

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
IMAGE_TAG="${PERDEON_BUILDER_IMAGE:-perdeon-builder-glibc231:local}"
CARGO_VOLUME="${PERDEON_CARGO_VOLUME:-perdeon-builder-cargo}"
TARGET_DIR="${PERDEON_TARGET_DIR:-$REPO_ROOT/target-glibc231}"

if command -v docker >/dev/null 2>&1; then
    ENGINE="docker"
    USER_ARGS=(--user "$(id -u):$(id -g)")
elif command -v podman >/dev/null 2>&1; then
    ENGINE="podman"
    USER_ARGS=(--userns=keep-id)
else
    echo "Error: neither docker nor podman is installed." >&2
    exit 1
fi

# The Dockerfile copies nothing from the tree, so it is built with an empty context.
"$ENGINE" build -t "$IMAGE_TAG" - < "$REPO_ROOT/packaging/linux/Dockerfile.glibc231"

# A git worktree's metadata lives outside the mount; resolve what the build needs out here.
GIT_COMMIT="${PERDEON_GIT_COMMIT:-$(git -C "$REPO_ROOT" rev-parse HEAD 2>/dev/null || echo unknown)}"
GIT_DIRTY="${PERDEON_GIT_DIRTY:-$([[ -z "$(git -C "$REPO_ROOT" status --porcelain 2>/dev/null)" ]] && echo 0 || echo 1)}"
SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$REPO_ROOT" log -1 --format=%ct 2>/dev/null || echo 0)}"

JOB_ARGS=()
if [[ -n "${CARGO_BUILD_JOBS:-}" ]]; then
    JOB_ARGS=(-e "CARGO_BUILD_JOBS=$CARGO_BUILD_JOBS")
fi

mkdir -p "$TARGET_DIR"
exec "$ENGINE" run --rm --name "${IMAGE_TAG%%:*}-$$" "${USER_ARGS[@]}" \
    -v "$REPO_ROOT:/src" \
    -v "$TARGET_DIR:/target" \
    -v "$CARGO_VOLUME:/cargo-home" \
    -w /src \
    -e HOME=/tmp \
    -e CARGO_HOME=/cargo-home \
    -e CARGO_TARGET_DIR=/target \
    -e PERDEON_UPDATE_PUBLIC_KEY \
    ${JOB_ARGS[@]+"${JOB_ARGS[@]}"} \
    -e "PERDEON_GIT_COMMIT=$GIT_COMMIT" \
    -e "PERDEON_GIT_DIRTY=$GIT_DIRTY" \
    -e "SOURCE_DATE_EPOCH=$SOURCE_DATE_EPOCH" \
    "$IMAGE_TAG" "$@"
