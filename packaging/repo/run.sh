#!/usr/bin/env bash
# Run a command in the container with the rpm and repository tools, with the repository mounted.
#
#   packaging/repo/run.sh packaging/linux/build-rpm.sh VERSION BINARY SOURCE_TARBALL
#   packaging/repo/run.sh packaging/repo/build-repo.sh SITE_DIR DEB RPM
#
# PERDEON_GPG_HOME names a GnuPG folder with the signing key. It is mounted, never copied.
set -euo pipefail

[[ $# -gt 0 ]] || { echo "Usage: $0 COMMAND [ARGS...]" >&2; exit 2; }
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
IMAGE="perdeon-repo-tools:local"
ENGINE="$(command -v docker || command -v podman)" || { echo "Error: docker or podman is needed." >&2; exit 1; }
if [[ "$ENGINE" == */podman ]]; then USER_ARGS=(--userns=keep-id); else USER_ARGS=(--user "$(id -u):$(id -g)"); fi

"$ENGINE" build -q -t "$IMAGE" - < "$REPO_ROOT/packaging/repo/Dockerfile" >/dev/null
KEY_ARGS=()
if [[ -n "${PERDEON_GPG_HOME:-}" ]]; then
    KEY_ARGS=(-v "$PERDEON_GPG_HOME:/gnupg" -e GNUPGHOME=/gnupg)
fi
exec "$ENGINE" run --rm "${USER_ARGS[@]}" ${KEY_ARGS[@]+"${KEY_ARGS[@]}"} \
    -v "$REPO_ROOT:/src" -w /src -e HOME=/tmp "$IMAGE" "$@"
