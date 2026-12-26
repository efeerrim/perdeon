#!/usr/bin/env bash
# End-to-end check of `perdeon mcp` with the real Hermes Agent client on a temporary configuration.
#
#   scripts/qa-hermes/run.sh --perdeon PATH [--hermes PATH] [--out FILE] [--keep]
#
# Real: Hermes (CLI, agent loop, MCP client), Perdeon (MCP server, daemon, CLI), files and IPC.
# Not real: the language model (a scripted local server) and the display (a private Xvfb screen).
# Needs Linux, python3, bubblewrap and Xvfb. Uses no network and no credentials.
# Exit codes: 0 passed or skipped (the reason is printed), 1 a check failed, 2 usage.
set -euo pipefail

if ! command -v python3 >/dev/null 2>&1; then
  echo '{"status": "skipped", "reason": "python3 is not installed"}'
  exit 0
fi
exec python3 -I "$(dirname -- "$(readlink -f -- "${BASH_SOURCE[0]}")")/sandbox.py" "$@"
