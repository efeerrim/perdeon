"""Runs inside Hermes' own Python: its MCP client and its tool dispatcher, driven by JSON lines.

stdin:  {"tool": "mcp__perdeon__get_config", "arguments": {...}}
stdout: {"result": "<the exact string Hermes would hand to the model>"}

``model_tools.handle_function_call`` is the function the Hermes agent loop itself calls.
"""

import json
import os
import sys

# Hermes and its libraries may print; keep the protocol on a private descriptor.
protocol = os.fdopen(os.dup(1), "w", encoding="utf-8")
os.dup2(2, 1)


def send(message: dict) -> None:
    protocol.write(json.dumps(message) + "\n")
    protocol.flush()


from model_tools import handle_function_call  # noqa: E402
from tools.mcp_tool_discovery import discover_mcp_tools  # noqa: E402

send({"tools": sorted(discover_mcp_tools())})
for line in sys.stdin:
    request = json.loads(line)
    send({"result": handle_function_call(request["tool"], request["arguments"])})
os._exit(0)  # Hermes keeps background threads; the server child ends when its stdin closes
