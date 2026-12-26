"""Building blocks for scenario.py: evidence, the temporary config, Hermes, and an isolated daemon."""

from __future__ import annotations

import hashlib
import json
import os
import re
import select
import signal
import struct
import subprocess
import sys
import threading
import time
import tomllib
import zlib
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Any

from stub_llm import MODEL, PREFIX

HERE = Path(__file__).resolve().parent
WORK = Path(os.environ["PERDEON_QA_SANDBOX"])
HERMES = os.environ["PERDEON_QA_HERMES"]
SKILL = Path(os.environ["PERDEON_QA_SKILL"])
# Perdeon's default location inside the sandbox, so the documented registration needs no --config.
CONFIG = WORK / "config" / "perdeon" / "config.toml"
BACKUP = CONFIG.with_name("config.toml.bak")
HERMES_CONFIG = WORK / "hermes-home" / "config.yaml"
FIXTURE = (HERE / "fixture.toml").read_text()
DISPLAY = ":5"  # private: the X socket directory exists only in this sandbox


# -- evidence --------------------------------------------------------------------------------------


class Report:
    def __init__(self) -> None:
        self.groups: dict[str, list[dict[str, Any]]] = {}
        self._current: list[dict[str, Any]] = []

    def group(self, name: str) -> None:
        self._current = self.groups[name] = []
        print(f"== {name}", file=sys.stderr, flush=True)

    def check(self, name: str, ok: bool, **evidence: Any) -> None:
        self._current.append({"check": name, "ok": bool(ok), **evidence})
        print("ok  " if ok else "FAIL", name, json.dumps(evidence, default=str)[:600], file=sys.stderr, flush=True)

    def failed(self) -> list[str]:
        return [f"{group}: {c['check']}" for group, checks in self.groups.items() for c in checks if not c["ok"]]


report = Report()


def wait_until(condition: Callable[[], bool], seconds: float) -> bool:
    deadline = time.monotonic() + seconds
    while not condition():
        if time.monotonic() > deadline:
            return False
        time.sleep(0.05)
    return True


# -- the temporary configuration -------------------------------------------------------------------


def reset_config(grace_ms: int = 7350) -> str:
    """Install a pristine fixture, without backup or leftovers, and return its hash."""
    CONFIG.parent.mkdir(parents=True, exist_ok=True)
    for leftover in CONFIG.parent.iterdir():
        leftover.unlink()
    background = WORK / "welcome.png"
    background.write_bytes(solid_png(64, 36, (24, 34, 48)))
    CONFIG.write_text(FIXTURE.replace("@BACKGROUND@", str(background)).replace("@GRACE_MS@", str(grace_ms)))
    return digest(CONFIG)


def solid_png(width: int, height: int, rgb: tuple[int, int, int]) -> bytes:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = (b"\0" + bytes(rgb) * width) * height
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def on_disk() -> dict[str, Any]:
    return tomllib.loads(CONFIG.read_text())


def comments(text: str) -> list[str]:
    return re.findall(r"# .*", text)


def flat(table: dict[str, Any], prefix: str = "") -> dict[str, Any]:
    """{"mirror": {"grace_ms": 1}} -> {"mirror.grace_ms": 1}"""
    out: dict[str, Any] = {}
    for key, value in table.items():
        out.update(flat(value, f"{prefix}{key}.") if isinstance(value, dict) else {prefix + key: value})
    return out


def cli(*args: str) -> dict[str, Any]:
    """`perdeon --json ...`: a second view of the same state that does not involve MCP or Hermes."""
    done = subprocess.run(["perdeon", "--json", *args], capture_output=True, text=True, timeout=30)
    return json.loads(done.stdout)


def views() -> dict[str, list[Any]]:
    """Grace delay and poster color as the CLI and the bare file show them."""
    sources = {"cli": cli("config", "get")["data"], "file": on_disk()}
    return {name: headline(config) for name, config in sources.items()}


def headline(config: dict[str, Any]) -> list[Any]:
    return [config["mirror"]["grace_ms"], config["poster"]["background_color"].upper()]


# -- Hermes ----------------------------------------------------------------------------------------


def hermes(*args: str, answer: str = "") -> subprocess.CompletedProcess[str]:
    return subprocess.run([HERMES, *args], capture_output=True, text=True, timeout=300, input=answer)


class ToolResult:
    """The text Hermes hands to the model, split into Perdeon's payload or an error."""

    def __init__(self, text: str):
        self.error: str | None = None
        self.code: str | None = None  # Perdeon's structured error code, if the error came from Perdeon
        self.data: Any = None
        # The agent loop wraps external content in a "treat as data" envelope.
        wrapped = re.fullmatch(r"<untrusted_tool_result[^>]*>.*?\n\n(.*)\n</untrusted_tool_result>\s*", text, re.S)
        try:
            outer = json.loads(wrapped[1] if wrapped else text)
        except ValueError:
            self.error = text
            return
        if "error" in outer:
            self.error = str(outer["error"])
            code = re.search(r'"code":\s*"([A-Z_]+)"', self.error)
            self.code = code[1] if code else None
        else:
            inner = outer.get("result", outer)
            self.data = json.loads(inner) if isinstance(inner, str) else inner

    @property
    def changes(self) -> dict[str, list[str]]:
        """Field-level diff of a preview or apply answer: {"mirror.grace_ms": ["7350", "8850"]}"""
        entries = (self.data or {}).get("report", self.data or {}).get("changes", [])
        return {c["key"]: [c["before"].strip('"'), c["after"].strip('"')] for c in entries}

    def brief(self, length: int = 200) -> str:
        return re.sub(r"\s+", " ", self.error or json.dumps(self.data, ensure_ascii=False))[:length]


class HermesClient:
    """Hermes' MCP client and dispatcher, in Hermes' own interpreter (see hermes_bridge.py)."""

    def __init__(self, env: dict[str, str] | None = None) -> None:
        # The launcher publishes its interpreter and bootstrap; only the final module is swapped.
        command = json.loads(hermes("--print-runtime-command").stdout)
        bootstrap, marker, _ = command[-1].rpartition("runpy.run_module(")
        if not marker:
            raise RuntimeError("unexpected `hermes --print-runtime-command` output")
        command[-1] = f"{bootstrap}runpy.run_path({str(HERE / 'hermes_bridge.py')!r}, run_name='__main__')"
        self._process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                         stderr=sys.stderr, text=True, env=env)
        self.tools: list[str] = self._read()["tools"]

    def _read(self) -> dict[str, Any]:
        ready, _, _ = select.select([self._process.stdout], [], [], 150)
        line = self._process.stdout.readline() if ready else ""
        if not line:
            raise RuntimeError("no answer from the Hermes process")
        return json.loads(line)

    def raw(self, tool: str, arguments: dict[str, Any] | None = None) -> str:
        self._process.stdin.write(json.dumps({"tool": tool, "arguments": arguments or {}}) + "\n")
        self._process.stdin.flush()
        return self._read()["result"]

    def call(self, tool: str, arguments: dict[str, Any] | None = None) -> ToolResult:
        return ToolResult(self.raw(PREFIX + tool, arguments))

    def refused(self, tool: str, arguments: dict[str, Any] | None = None) -> ToolResult:
        """A call that should fail. Hermes pauses a server after three failures in a row, so a
        successful read follows each one, as an agent that corrects itself would do."""
        result = self.call(tool, arguments)
        self.call("get_config")
        return result

    def close(self) -> None:
        self._process.stdin.close()
        try:
            self._process.wait(15)
        except subprocess.TimeoutExpired:
            self._process.kill()


@contextmanager
def opened_client(env: dict[str, str] | None = None) -> Iterator[HermesClient]:
    client = HermesClient(env)
    try:
        yield client
    finally:
        client.close()


@contextmanager
def hermes_config(*, forward: str | None = None, model_url: str | None = None,
                  tool_search: bool = True) -> Iterator[None]:
    """Temporarily extend the config.yaml that `hermes mcp add` wrote."""
    registered = text = HERMES_CONFIG.read_text()
    if forward:
        entry = "    command: perdeon\n"
        text = text.replace(entry, f"{entry}    env:\n      {forward}: ${{{forward}}}\n", 1)
    if model_url:
        model = {"provider": "custom", "default": MODEL, "base_url": model_url, "api_key": "unused"}
        text += f"\nmodel: {json.dumps(model)}\n"
    if not tool_search:
        text += '\ntools: {"tool_search": {"enabled": "off"}}\n'
    HERMES_CONFIG.write_text(text)
    try:
        yield
    finally:
        HERMES_CONFIG.write_text(registered)


# -- processes -------------------------------------------------------------------------------------


def server_pids() -> list[int]:
    """Running `perdeon mcp` processes; the sandbox has its own PID namespace, so all are ours."""
    pids = []
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                argv = (entry / "cmdline").read_bytes().split(b"\0")
            except OSError:
                continue
            if argv[0].endswith(b"perdeon") and b"mcp" in argv:
                pids.append(int(entry.name))
    return pids


def kill_server_during_next_call() -> int:
    """Freeze the server so that the next request can never be answered, then SIGKILL it."""
    (server,) = server_pids()
    os.kill(server, signal.SIGSTOP)
    threading.Timer(1.0, os.kill, (server, signal.SIGKILL)).start()
    return server


@contextmanager
def private_display() -> Iterator[dict[str, str]]:
    xvfb = subprocess.Popen(["Xvfb", DISPLAY, "-screen", "0", "1280x720x24", "-nolisten", "tcp"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        if not wait_until(Path(f"/tmp/.X11-unix/X{DISPLAY[1:]}").exists, 10):
            raise RuntimeError("the private Xvfb did not start")
        yield {**os.environ, "DISPLAY": DISPLAY}
    finally:
        stop(xvfb)


@contextmanager
def live_daemon() -> Iterator[dict[str, str]]:
    """`perdeon daemon` on a private Xvfb. Yields the environment that includes DISPLAY."""
    with private_display() as env, (WORK / "daemon.log").open("a") as log:
        daemon = subprocess.Popen(["perdeon", "--config", str(CONFIG), "daemon"], env=env, stdout=log, stderr=log)
        try:
            if not wait_until(lambda: cli("status")["ok"], 15):
                raise RuntimeError("the isolated daemon did not start; run with --keep and read daemon.log")
            yield env
        finally:
            stop(daemon)


def stop(process: subprocess.Popen[Any]) -> None:
    process.terminate()
    try:
        process.wait(10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
