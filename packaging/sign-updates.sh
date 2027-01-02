#!/usr/bin/env bash
# Offline finalization. Run only on a reviewed release directory on the signing machine.
set -euo pipefail
export LC_ALL=C
version=${1:?usage: sign-updates.sh VERSION ASSET_DIRECTORY EXTERNAL_PRIVATE_KEY}
assets=${2:?missing release directory}
key=${3:?missing external Minisign key file}
public=${PERDEON_UPDATE_PUBLIC_KEY:?set the base64 public key used at build time}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || exit 2
[[ "$public" =~ ^RW[A-Za-z0-9+/]{54}$ ]] || exit 2
root=$(cd "$(dirname "$0")/.." && pwd -P)
printf '%s\n' "$public" | sha256sum --strict -c "$root/packaging/update-key.sha256"
key=$(realpath "$key")
assets=$(cd "$assets" && pwd -P)
[[ -f "$key" && "$key" != "$root/"* && "$key" != "$assets/"* ]] || {
    echo 'Keep the private key outside both the repository and release directory.' >&2
    exit 2
}
cd "$assets"
manifest=SHA256SUMS.txt
[[ -s $manifest && ! -L $manifest && ! -e $manifest.minisig && ! -L $manifest.minisig ]] || exit 2
# Reject paths, duplicates and versions from another release before reading any listed file.
awk -v v="$version" '
    NF != 2 || length($1) != 64 || $1 !~ /^[a-f0-9]+$/ ||
    $2 !~ /^[A-Za-z0-9][A-Za-z0-9_+.-]*$/ || names[$2]++ { exit 1 }
    $2 == "media-source.tar.gz" { media = 1; next }
    index($2,"-" v "-") == 0 && index($2,"_" v "_") == 0 { exit 1 }
    $2 ~ /\.(dmg|zip|exe|AppImage)$/ || $2 ~ /-linux-.*\.tar\.gz$/ { bundled = 1 }
    { packages++ }
    END {
        if (!packages) exit 1
        if (bundled && !media) {
            print "Include media-source.tar.gz in the signed manifest." > "/dev/stderr"
            exit 1
        }
    }
' "$manifest"
while read -r _ name || [[ -n "$name" ]]; do
    [[ -f "$name" && ! -L "$name" ]] || exit 2
    if [[ "$name" == media-source.tar.gz ]]; then
        "$root/packaging/media/verify-source.sh" "$name"
    fi
done < "$manifest"
sha256sum --strict -c "$manifest"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
minisign -S -s "$key" -m "$manifest" -x "$tmp/signature" -t "perdeon v$version"
minisign -V -P "$public" -m "$manifest" -x "$tmp/signature"
install -m 0644 "$tmp/signature" "$manifest.minisig"
