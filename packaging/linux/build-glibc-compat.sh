#!/usr/bin/env bash
# Build GLIBC 2.31-compatible Linux release artifacts (.tar.gz GUI + headless, .deb, SHA-256)
# inside a Debian 11 (bullseye) container using Docker or Podman.
# Usage: build-glibc-compat.sh [VERSION] [DEB_ARCH]
set -euo pipefail

VERSION="${1:-0.4.0-beta.1}"
ARCH="${2:-amd64}"
HERE="$(cd "$(dirname "$0")" && pwd)"

"$HERE/run-in-glibc231.sh" packaging/linux/build-release.sh "$VERSION" "$ARCH"
echo "GLIBC 2.31-compatible Linux artifacts built in dist/linux/."
