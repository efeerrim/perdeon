#!/usr/bin/env bash
# Offline check against the reviewed build recipe. Never run or unpack code from the release.
set -euo pipefail
archive=${1:?usage: verify-source.sh media-source.tar.gz}
here=$(cd "$(dirname "$0")" && pwd -P)
export LC_ALL=C
mapfile -t sources < <(awk '/^fetch https:\/\// { sub(/^.*\//, "", $2); print $2, $3 }' "$here/build.sh")
[[ ${#sources[@]} == 2 ]] || { echo "Review the media source list." >&2; exit 1; }
expected=$(printf '%s\n' build.sh NOTICE.txt "${sources[@]%% *}" | sort)
[[ $(tar -tzf "$archive" | sort) == "$expected" ]] || {
    echo "Unexpected or missing media source files." >&2
    exit 1
}
for file in build.sh NOTICE.txt; do
    tar -xOzf "$archive" -- "$file" | cmp - "$here/$file"
done
for source in "${sources[@]}"; do
    read -r name digest <<< "$source"
    actual=$(tar -xOzf "$archive" -- "$name" | sha256sum)
    [[ ${actual%% *} == "$digest" ]] || { echo "Source mismatch: $name" >&2; exit 1; }
done
echo "Media source archives, build script and notice verified."
