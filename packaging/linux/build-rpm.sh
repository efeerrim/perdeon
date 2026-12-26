#!/usr/bin/env bash
# Pack a finished Linux binary as .rpm (Fedora, RHEL 9 and later, openSUSE). Needs the tools of
# packaging/repo/Dockerfile; packaging/repo/run.sh provides them.
#
#   packaging/repo/run.sh packaging/linux/build-rpm.sh VERSION BINARY SOURCE_TARBALL
#
# The payload is gzip, which every rpm and scripts/audit-bundle.py can read. Use the GLIBC 2.31 build as BINARY. Signs the package when GNUPGHOME holds a secret key.
set -euo pipefail
umask 022

VERSION="${1:?usage: build-rpm.sh VERSION BINARY SOURCE_TARBALL}"
BINARY="${2:?missing BINARY}"
SOURCE="${3:?missing SOURCE_TARBALL}"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="${PERDEON_DIST_DIR:-$REPO_ROOT/dist/linux}"
# GitHub replaces "~" in the names of downloads.
RPM_NAME="perdeon-${VERSION}-1.x86_64.rpm"
TOP="$(mktemp -d)"
trap 'rm -r "$TOP"' EXIT

mkdir -p "$TOP/SOURCES" "$DIST_DIR"
install -m 0755 "$BINARY" "$TOP/SOURCES/perdeon"
cp "$SOURCE" "$TOP/SOURCES/perdeon-${VERSION}-source.tar.gz"
rpmbuild -bb --quiet --with prebuilt \
    --define "_topdir $TOP" --define "_buildhost localhost" --define "_binary_payload w9.gzdio" \
    "$REPO_ROOT/packaging/linux/perdeon.spec"
cp "$TOP"/RPMS/x86_64/perdeon-*.rpm "$DIST_DIR/$RPM_NAME"

KEY="$(gpg --batch --list-secret-keys --with-colons 2>/dev/null | awk -F: '$1 == "fpr" { print $10; exit }')"
if [[ -n "$KEY" ]]; then
    rpmsign --define "_gpg_name $KEY" --define "_openpgp_sign_id $KEY" --define "_openpgp_sign gpg" \
        --addsign "$DIST_DIR/$RPM_NAME" >/dev/null
else
    echo "NOTE: no signing key, the package is not signed."
fi
(cd "$DIST_DIR" && sha256sum "$RPM_NAME" > "$RPM_NAME.sha256")
echo "Built: $DIST_DIR/$RPM_NAME"
