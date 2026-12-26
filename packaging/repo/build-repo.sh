#!/usr/bin/env bash
# Write the package repository for apt and dnf as a folder of plain files, ready for a web server.
#
#   PERDEON_GPG_HOME=... packaging/repo/run.sh packaging/repo/build-repo.sh NEW_FOLDER DEB RPM
#
# Everything is signed with the first secret key in GNUPGHOME. apt and dnf refuse anything else.
set -euo pipefail
umask 022

SITE="${1:?usage: build-repo.sh NEW_FOLDER DEB RPM}"
DEB="${2:?missing DEB}"
RPM="${3:?missing RPM}"
URL="${PERDEON_REPO_URL:-https://efeerrim.github.io/perdeon}"
HERE="$(cd "$(dirname "$0")" && pwd)"
KEY="$(gpg --batch --list-secret-keys --with-colons | awk -F: '$1 == "fpr" { print $10; exit }')"
[[ -n "$KEY" ]] || { echo "Error: GNUPGHOME holds no secret key." >&2; exit 1; }
[[ ! -e "$SITE" ]] || { echo "Error: $SITE exists already." >&2; exit 1; }
if rpm -qpi "$RPM" 2>/dev/null | grep -q '^Signature *: (none)'; then
    echo "Error: $RPM is not signed." >&2
    exit 1
fi
sign() { gpg --batch --yes --local-user "$KEY" --digest-algo SHA256 "$@"; }

mkdir -p "$SITE/apt" "$SITE/rpm"
gpg --batch --armor --export "$KEY" > "$SITE/perdeon.asc"

# apt: one folder without suites, because one package serves all releases of Debian and Ubuntu.
cp "$DEB" "$SITE/apt/"
(
    cd "$SITE/apt"
    dpkg-scanpackages --multiversion . /dev/null > Packages
    gzip -kn9 Packages
    {
        echo "Origin: Perdeon"
        echo "Label: Perdeon"
        echo "Architectures: amd64"
        echo "Date: $(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S +0000')"
        echo "SHA256:"
        for file in Packages Packages.gz; do
            echo " $(sha256sum "$file" | cut -d' ' -f1) $(stat -c %s "$file") $file"
        done
    } > Release
    sign --clearsign --output InRelease Release
    sign --armor --detach-sign --output Release.gpg Release
)
# The key is part of this file, so adding the repository is one download.
{
    echo "Types: deb"
    echo "URIs: $URL/apt"
    echo "Suites: ./"
    echo "Architectures: amd64"
    echo "Signed-By:"
    sed 's/^$/./; s/^/ /' "$SITE/perdeon.asc"
} > "$SITE/perdeon.sources"

# dnf
cp "$RPM" "$SITE/rpm/"
createrepo_c --quiet "$SITE/rpm"
sign --armor --detach-sign --output "$SITE/rpm/repodata/repomd.xml.asc" "$SITE/rpm/repodata/repomd.xml"
cat > "$SITE/perdeon.repo" <<EOF
[perdeon]
name=Perdeon
baseurl=$URL/rpm
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$URL/perdeon.asc
EOF

cp "$HERE/index.html" "$SITE/"
# GitHub Pages would otherwise process the files.
touch "$SITE/.nojekyll"
echo "Built: $SITE (key $KEY)"
