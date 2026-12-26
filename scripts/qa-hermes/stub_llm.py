"""Scripted stand-in for the language model: an OpenAI-compatible server on 127.0.0.1.

It is the only fake part of the full-loop run. Hermes sends it the real tool catalog and the real
tool results; a policy (a generator) reads each result and decides the next call.
"""

from __future__ import annotations

import json
import threading
import time
from collections.abc import Generator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any

MODEL = "scripted-stub"
SERVER = "perdeon"
PREFIX = f"mcp__{SERVER}__"

# A policy yields Call or a final answer (str) and is sent the text of the tool result.
Policy = Generator["Call | str", str, None]


class Call:
    """One Perdeon tool invocation, or a raw Hermes tool when ``raw`` is set."""

    def __init__(self, tool: str, arguments: dict[str, Any] | None = None, *, raw: bool = False):
        self.tool = tool if raw else PREFIX + tool
        self.arguments = arguments or {}
        self.raw = raw


class StubModel:
    def __init__(self, policy: Policy):
        self._policy = policy
        self._lock = threading.Lock()
        self._answered: dict[int, dict[str, Any]] = {}
        self.offered_tools: list[dict[str, Any]] = []
        self.transcript: list[dict[str, Any]] = []
        self.context = ""  # system and user text of the first request
        self.streamed = False
        self.error: str | None = None
        self._http = ThreadingHTTPServer(("127.0.0.1", 0), self._handler())
        self._thread = threading.Thread(target=self._http.serve_forever, daemon=True)

    @property
    def base_url(self) -> str:
        return f"http://127.0.0.1:{self._http.server_address[1]}/v1"

    def __enter__(self) -> "StubModel":
        self._thread.start()
        return self

    def __exit__(self, *_exc: object) -> None:
        self._http.shutdown()
        self._http.server_close()

    # -- conversation ---------------------------------------------------------------------------

    def _reply(self, request: dict[str, Any]) -> dict[str, Any]:
        """The assistant message for this request; a retried request gets the same answer."""
        tools = request.get("tools") or []
        if not tools:  # titles, summaries and other side requests carry no tools
            return {"role": "assistant", "content": "Perdeon check"}
        results = [m for m in request["messages"] if m.get("role") == "tool"]
        with self._lock:
            self.streamed = self.streamed or bool(request.get("stream"))
            if not self.offered_tools:
                self.offered_tools = [t["function"] for t in tools]
                self.context = "\n".join(_plain_text(m.get("content")) for m in request["messages"])
            if len(results) not in self._answered:
                self._answered[len(results)] = self._next(results)
            return self._answered[len(results)]

    def _next(self, results: list[dict[str, Any]]) -> dict[str, Any]:
        try:
            if results:
                text = _plain_text(results[-1].get("content"))
                self.transcript[-1]["result"] = text
                step = self._policy.send(text)
            else:
                step = next(self._policy)
        except StopIteration:
            step = "done"
        except Exception as exc:  # a failed expectation ends the conversation, visibly
            self.error = f"{type(exc).__name__}: {exc}"
            step = f"scenario stopped: {self.error}"
        if isinstance(step, str):
            return {"role": "assistant", "content": step}

        name, arguments = step.tool, step.arguments
        bridged = not step.raw and "tool_call" in {t["name"] for t in self.offered_tools}
        if bridged:  # Hermes' default Tool Search mode defers MCP tools behind this bridge
            name, arguments = "tool_call", {"calls": [{"name": name, "arguments": arguments}]}
        self.transcript.append({"tool": step.tool, "arguments": step.arguments, "bridged": bridged})
        return {
            "role": "assistant",
            "content": None,
            "tool_calls": [{
                "id": f"call_{len(self.transcript)}",
                "type": "function",
                "function": {"name": name, "arguments": json.dumps(arguments)},
            }],
        }

    # -- HTTP -----------------------------------------------------------------------------------

    def _handler(self) -> type[BaseHTTPRequestHandler]:
        stub = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_args: object) -> None:
                pass

            def do_GET(self) -> None:
                if self.path.rstrip("/") == "/v1/models":
                    self._json({"object": "list", "data": [
                        {"id": MODEL, "object": "model", "owned_by": "local", "context_length": 200_000}]})
                else:
                    self._json({"error": {"message": "not found"}}, status=404)

            def do_POST(self) -> None:
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                if self.path.rstrip("/") != "/v1/chat/completions":
                    self._json({"error": {"message": "not found"}}, status=404)
                    return
                request = json.loads(body)
                message = stub._reply(request)
                reason = "tool_calls" if message.get("tool_calls") else "stop"
                head = {"id": "chatcmpl-stub", "created": int(time.time()), "model": MODEL}
                usage = {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
                if not request.get("stream"):
                    self._json({**head, "object": "chat.completion", "usage": usage, "choices": [
                        {"index": 0, "message": message, "finish_reason": reason}]})
                    return
                delta = dict(message)
                if calls := delta.get("tool_calls"):
                    delta["tool_calls"] = [{**call, "index": i} for i, call in enumerate(calls)]
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                for choice in ({"delta": delta, "finish_reason": None},
                               {"delta": {}, "finish_reason": reason}):
                    self._event({**head, "object": "chat.completion.chunk",
                                 "choices": [{"index": 0, **choice}]})
                self._event({**head, "object": "chat.completion.chunk", "choices": [], "usage": usage})
                self.wfile.write(b"data: [DONE]\n\n")

            def _event(self, payload: dict[str, Any]) -> None:
                self.wfile.write(b"data: " + json.dumps(payload).encode() + b"\n\n")

            def _json(self, payload: dict[str, Any], status: int = 200) -> None:
                data = json.dumps(payload).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        return Handler


def _plain_text(content: Any) -> str:
    if isinstance(content, list):
        return "".join(part.get("text", "") for part in content if isinstance(part, dict))
    return content or ""
