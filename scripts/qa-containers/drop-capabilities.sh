#!/bin/sh
# Distributions grant compositors file capabilities (cap_sys_nice). The kernel refuses to execute
# such files in a container without capabilities, and a plain copy does not carry them over.
set -eu
for name in "$@"; do
    binary=$(command -v "$name")
    cp "$binary" "$binary.plain"
    mv "$binary.plain" "$binary"
done
