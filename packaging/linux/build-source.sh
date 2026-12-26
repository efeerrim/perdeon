#!/usr/bin/env bash
# Write the source archive of the current commit. The AUR and rpm recipes build from this file.
# It leaves out the recipes that carry its own checksum (see .gitattributes).
#
#   packaging/linux/build-source.sh [VERSION] [OUTPUT_DIR]
set -euo pipefail

VERSION="${1:-0.3.0-beta.2}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="${2:-${PERDEON_DIST_DIR:-$REPO_ROOT/dist/linux}}"
NAME="perdeon-${VERSION}"

mkdir -p "$DIST_DIR"
# The tree instead of the commit: the archive then depends on nothing but the files.
git -C "$REPO_ROOT" archive --format=tar --prefix="$NAME/" \
    --mtime="@$(git -C "$REPO_ROOT" log -1 --format=%ct)" 'HEAD^{tree}' \
    | gzip -n -9 > "$DIST_DIR/$NAME-source.tar.gz"
(cd "$DIST_DIR" && sha256sum "$NAME-source.tar.gz" > "$NAME-source.tar.gz.sha256")
echo "Built: $DIST_DIR/$NAME-source.tar.gz"
