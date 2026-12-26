#!/usr/bin/env bash
# Lints perdeon-rescue.ps1 and runs it against a simulated CCD inside a container.
# Needs Docker or Podman; touches neither the host's displays nor its configuration.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rescue_dir="$(cd "$here/../.." && pwd)"
engine="${CONTAINER_ENGINE:-docker}"
image="perdeon-rc-rescue-windows"

"$engine" build --quiet --tag "$image" "$here" >/dev/null
# shellcheck disable=SC2016 # expanded by the shell inside the container
"$engine" run --rm --init --network none --name "$image-$$" \
    --volume "$rescue_dir:/rescue:ro" --entrypoint /bin/bash "$image" -euc '
        mkdir -p /sim/native /sim/bin
        source=/rescue/tests/windows/fake-ccd.c
        gcc -Wall -Wextra -Werror -O1 -shared -fPIC -o /sim/native/user32.dll "$source"
        gcc -Wall -Wextra -Werror -O1 -DFAKE_CCD_CLI -o /sim/bin/fakeccd "$source"
        pwsh -NoProfile -File /rescue/tests/windows/lint.ps1
        exec pwsh -NoProfile -File /rescue/tests/windows/simulated-test.ps1 "$@"
    ' run "$@"
