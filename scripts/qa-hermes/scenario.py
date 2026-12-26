"""Sandbox side: every check of the Hermes <-> Perdeon run. Started by sandbox.py, never directly."""

from __future__ import annotations

import json
import random
import re
import shutil
import subprocess
import sys
import threading
import time
import tomllib
import traceback
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))  # python -I leaves it out
from lab import (  # noqa: E402
    BACKUP, CONFIG, FIXTURE, HERMES_CONFIG, SKILL, WORK, HermesClient, ToolResult, cli, comments, digest, flat, headline,
    hermes, hermes_config, kill_server_during_next_call, live_daemon, on_disk, opened_client, private_display, report,
    reset_config, server_pids, views, wait_until,
)
from stub_llm import PREFIX, Call, Policy, StubModel  # noqa: E402

NEW_COLOR = "#0B5FFF"
TWO_FIELDS = {"mirror.grace_ms", "poster.background_color"}


def registration() -> str:
    report.group("registration: the documented hermes commands")
    version = re.search(r"Hermes Agent v(\S+)", hermes("--version").stdout)
    # Hermes lists the tools it found and asks "Enable all N tools? [Y/n/select]".
    added = hermes("mcp", "add", "perdeon", "--command", "perdeon", "--args", "mcp", answer="y\n")
    enabled = re.search(r"(\d+)/(\d+) tools enabled", added.stdout)
    report.check("hermes mcp add perdeon --command perdeon --args mcp", HERMES_CONFIG.is_file()
                 and enabled is not None and enabled[1] == enabled[2], hermes_said=(enabled or [added.stdout[-200:]])[0])
    tested = hermes("mcp", "test", "perdeon")
    report.check("hermes mcp test perdeon", tested.returncode == 0 and "get_config" in tested.stdout)
    return version[1] if version else "unknown"


# -- layer 1: Hermes' MCP client and dispatcher ----------------------------------------------------


def change_and_roll_back(client: HermesClient) -> None:
    report.group("L1 change, verify, roll back (no daemon)")
    original = reset_config()
    own = [tool for tool in client.tools if tool.startswith(PREFIX)]
    report.check("Hermes registers the Perdeon tools", PREFIX + "get_config" in own, registered=len(own))

    before = client.call("get_config").data
    report.check("get_config returns the file's non-default values", headline(before) == [7350, "#1A2B3C"]
                 and before["general"]["pointer_policy"] == "primary_only", read=headline(before))

    target = [before["mirror"]["grace_ms"] + 1500, NEW_COLOR]
    patch = {"mirror": {"grace_ms": target[0]}, "poster": {"background_color": target[1]}}
    preview = client.call("preview_config_changes", {"patch": patch})
    report.check("the preview shows exactly the two requested fields", set(preview.changes) == TWO_FIELDS,
                 diff=preview.changes)
    dry = client.call("apply_config", {"patch": patch, "dry_run": True})
    report.check("dry_run writes nothing", dry.changes == preview.changes and digest(CONFIG) == original
                 and not BACKUP.exists())

    applied = client.call("apply_config", {"patch": patch})
    after = client.call("get_config").data
    seen = {"mcp": headline(after), **views()}
    report.check("the applied values are visible through MCP, the CLI and the file",
                 applied.changes == preview.changes and all(v == target for v in seen.values()), seen=seen)
    old, new = flat(before), flat(after)
    changed = {key for key in old.keys() | new.keys() if old.get(key) != new.get(key)}
    report.check("no other setting changed", changed == TWO_FIELDS, changed=sorted(changed))
    kept = comments(CONFIG.read_text())
    lost = [comment for comment in comments(FIXTURE) if comment not in kept]
    report.check("every comment survives the change", not lost, lost=lost)

    edited = CONFIG.read_bytes() + b"# edited by hand after the agent's change\n"
    CONFIG.write_bytes(edited)
    first = client.call("rollback").data
    report.check("rollback restores the file byte for byte", first["rolled_back"] is True and digest(CONFIG) == original,
                 sha256_before=original, sha256_after=digest(CONFIG))
    replaced = Path(first["replaced_config_path"])
    report.check("the replaced file is kept, with the edit made by hand", replaced.read_bytes() == edited,
                 kept_as=replaced.name)
    second = client.call("rollback").data
    report.check("a second rollback changes nothing", second["rolled_back"] is False and digest(CONFIG) == original,
                 rolled_back=second["rolled_back"])


def errors_reach_hermes(client: HermesClient) -> None:
    report.group("L1 errors reach Hermes and change nothing")
    original = reset_config()
    for name, tool, arguments in (
        ("unknown field", "apply_config", {"patch": {"posters": 2}}),
        ("unknown nested field", "apply_config", {"patch": {"poster": {"colour": "#FFFFFF"}}}),
        ("wrong value type", "apply_config", {"patch": {"mirror": {"grace_ms": "soon"}}}),
        ("malformed color", "apply_config", {"patch": {"poster": {"background_color": "blue-ish"}}}),
        ("unknown enum value", "apply_config", {"patch": {"general": {"pointer_policy": "everywhere"}}}),
        ("value out of range", "apply_config", {"patch": {"general": {"poll_ms": 1}}}),
        ("a bad field next to a good one", "apply_config", {"patch": {"grace_ms": 1, "poster": {"fit": "huge"}}}),
        ("missing patch", "apply_config", {}),
        ("missing required argument", "add_trigger", {"grace_ms": 100}),
        ("unknown argument", "set_poster", {"backgroundcolor": "#000000"}),
        ("wrong argument type, number", "set_automation_policy", {"grace_ms": "soon"}),
        ("wrong argument type, string", "set_poster", {"background_color": 255}),
        ("dry_run that is not a boolean", "apply_config", {"patch": {"grace_ms": 1}, "dry_run": "yes"}),
        ("unknown mode", "set_mode", {"mode": "sideways"}),
        ("live tool without a daemon", "get_status", {}),
        ("rollback without a backup", "rollback", {}),
        ("a tool Perdeon does not have", "format_disk", {}),
    ):
        result = client.refused(tool, arguments)
        unchanged = digest(CONFIG) == original and not BACKUP.exists()
        report.check(f"{name}: {tool}", result.error is not None and unchanged, code=result.code,
                     file_unchanged=unchanged, hermes_saw=result.brief(160))
        reset_config()


def tool_contract(client: HermesClient) -> None:
    report.group("L1 promises of the tool descriptions and the guide")
    reset_config()
    described = client.raw("tool_describe", {"names": [PREFIX + "apply_config"]})
    schema = json.loads(described)["tools"][PREFIX + "apply_config"]["parameters"]["properties"]["patch"]["properties"]
    rejected = []
    for field, spec in schema.items():
        for value in sample_values(field, spec):
            if client.call("preview_config_changes", {"patch": {field: value}}).error:
                rejected.append(f"{field}={value}")
                client.call("get_config")
    report.check("every advertised patch field and enum value is accepted", not rejected, fields=len(schema),
                 rejected=rejected)
    nested = client.call("preview_config_changes", {"patch": {
        "general": {"poll_ms": 800}, "mirror": {"placement": "left_of_primary"},
        "ui": {"language": "tr", "theme": "dark", "tray": True, "notify": True}}})
    report.check("the nested sections accept the same settings", len(nested.changes) == 6, changed=sorted(nested.changes))

    listed = client.raw(PREFIX + "list_resources")
    schema_text = client.raw(PREFIX + "read_resource", {"uri": "perdeon://config/schema"})
    offline = client.raw(PREFIX + "read_resource", {"uri": "perdeon://status"})
    client.call("get_config")
    report.check("Hermes lists and reads the three resources", all(f"perdeon://{name}" in listed for name in (
        "status", "capabilities", "config/schema")) and "schema_version" in schema_text and "error" in json.loads(offline),
        status_without_daemon=offline[:160])

    client.call("apply_config", {"patch": {"poster": {"logo": str(WORK / "welcome.png")}}})
    cleared = client.call("preview_config_changes", {"patch": {"logo": None}})
    report.check("logo: null clears the logo", "poster.logo" in cleared.changes, changed=sorted(cleared.changes))
    dropped = client.call("set_poster", {"clear_logo": True, "dry_run": True})
    report.check("clear_logo: true clears the logo", "poster.logo" in dropped.changes, changed=sorted(dropped.changes))

    original = reset_config()
    for _ in range(2):  # an agent repeats a call whose answer it did not get
        client.call("apply_config", {"patch": {"grace_ms": 9000}})
    client.call("rollback")
    report.check("repeating an identical apply keeps the rollback target", digest(CONFIG) == original,
                 grace_ms_before=7350, grace_ms_after_rollback=on_disk()["mirror"]["grace_ms"])

    reset_config()
    CONFIG.chmod(0o600)
    client.call("apply_config", {"patch": {"grace_ms": 9000}})
    mode = CONFIG.stat().st_mode & 0o777
    report.check("a private (0600) config stays private", mode == 0o600, mode_after=oct(mode))

    reset_config()
    target = CONFIG.with_name("dotfiles.toml")
    CONFIG.rename(target)
    CONFIG.symlink_to(target)
    client.call("apply_config", {"patch": {"grace_ms": 9000}})
    report.check("a symlinked config stays a symlink", CONFIG.is_symlink())


def sample_values(field: str, spec: dict[str, Any]) -> list[Any]:
    """All enum values, or one value that the advertised type and minimum allow."""
    if "enum" in spec:
        return spec["enum"]
    by_type = {"boolean": True, "integer": spec.get("minimum", 0), "number": spec.get("minimum", 0), "object": {},
               "array": ["example-viewer"]}
    by_name = {"logo_width": "20%", "logo_position": "center", "background_color": "#010203", "restore_mode": "snapshot"}
    kind = spec.get("type")
    return [by_type[kind] if isinstance(kind, str) and kind in by_type else by_name.get(field, "auto")]


def daemon_through_hermes(client: HermesClient) -> None:
    report.group("L1 live daemon on a private virtual display")
    original = reset_config()

    def live() -> list[str]:
        status = cli("status")["data"]
        return [status["jail"]["policy"], status["protection_mode"], status["automation_policy"]]

    patch = {"general": {"pointer_policy": "disabled"}, "poster": {"protection_mode": "strict"},
             "triggers": {"policy": "disabled"}}
    changed = ["disabled", "strict", "disabled"]
    with live_daemon():
        first = client.call("get_status").data
        report.check("get_status reaches the daemon", (first["mode"], first["auto"]) == ("poster", True),
                     mode=first["mode"], auto=first["auto"], poster_outputs=len(first["poster_outputs"]))
        sessions = {name: (found.get("capabilities") or found)["display_server"] for name, found in (
            ("get_capabilities", client.call("get_capabilities").data), ("diagnose", client.call("diagnose").data))}
        report.check("get_capabilities and diagnose describe the daemon's session", "headless" not in sessions.values(),
                     display_server=sessions)
        for requested, expected in (("mirror", ["mirror", False]), ("poster", ["poster", False]), ("auto", ["poster", True])):
            client.call("set_mode", {"mode": requested})
            seen = {name: [status["mode"], status["auto"]] for name, status in
                    (("mcp", client.call("get_status").data), ("cli", cli("status")["data"]))}
            report.check(f"set_mode {requested}", all(v == expected for v in seen.values()), seen=seen)

        before = live()
        applied = client.call("apply_config", {"patch": patch}).data
        report.check("apply_config takes effect in the daemon", applied["daemon_reloaded"] is True and live() == changed,
                     before=before, after=live())
        rolled = client.call("rollback").data
        report.check("rollback takes effect in the daemon", rolled["daemon_reloaded"] is True and live() == before
                     and digest(CONFIG) == original, after=live())
        client.call("apply_config", {"patch": patch, "reload": False})
        waiting = live()
        client.call("reload")
        report.check("reload: false waits for an explicit reload", waiting == before and live() == changed,
                     before_reload=waiting, after_reload=live())
        client.call("rollback")

        broken = client.call("set_poster", {"background": "/nonexistent/poster.png"}).data
        report.check("a failed live reload is reported and the daemon survives", broken["daemon_reloaded"] is False
                     and bool(broken["reload_error"]) and cli("status")["ok"], reload_error=broken["reload_error"])
        recovered = client.call("rollback").data
        report.check("rollback recovers from it", recovered["daemon_reloaded"] is True and digest(CONFIG) == original)

        cli("quit")
        report.check("once the daemon stops, Hermes gets DAEMON_NOT_RUNNING",
                     wait_until(lambda: client.refused("get_status").code == "DAEMON_NOT_RUNNING", 10))


def concurrent_writers(client: HermesClient) -> None:
    report.group("L1 two writers at once: Hermes and the CLI")
    rounds = 40
    reset_config()
    done, reads, torn, refused = threading.Event(), [0], [], []

    def read_continuously() -> None:
        while not done.is_set():
            try:
                on_disk()
                reads[0] += 1
            except (OSError, ValueError) as exc:
                torn.append(str(exc))

    def write_colors() -> None:
        for i in range(rounds):
            answer = cli("config", "apply", "--patch-json", json.dumps({"background_color": f"#0000{i:02X}"}))
            refused.extend([] if answer["ok"] else [answer["error"]])

    threads = [threading.Thread(target=read_continuously), threading.Thread(target=write_colors)]
    for thread in threads:
        thread.start()
    for i in range(rounds):
        result = client.call("apply_config", {"patch": {"grace_ms": 10_000 + i}})
        refused.extend([result.brief()] if result.error else [])
    threads[1].join()
    done.set()
    threads[0].join()
    report.check("different fields: both last values survive", not refused
                 and headline(on_disk()) == [10_000 + rounds - 1, f"#0000{rounds - 1:02X}"],
                 writes_per_side=rounds, final=headline(on_disk()), refused=refused[:3])
    report.check("a reader never sees a partial file", not torn, reads=reads[0], torn=torn[:3])

    reset_config()
    adding = threading.Thread(target=lambda: [cli("trigger", "add", f"cli-{i}") for i in range(rounds)])
    adding.start()
    for i in range(rounds):
        client.call("add_trigger", {"process": f"mcp-{i}"})
    adding.join()
    expected = {f"{side}-{i}" for side in ("cli", "mcp") for i in range(rounds)}
    lost = expected - set(on_disk()["triggers"]["processes"])
    report.check("same list: add_trigger and `trigger add` lose nothing", not lost, added=len(expected), lost=len(lost))


def killed_server(client: HermesClient) -> None:
    report.group("L1 MCP server killed during a call")
    original = reset_config()
    client.call("get_config")
    server, started = kill_server_during_next_call(), time.monotonic()
    lost = client.call("apply_config", {"patch": {"grace_ms": 9000}})
    report.check("Hermes gets an error", lost.error is not None, seconds=round(time.monotonic() - started, 1),
                 hermes_saw=lost.brief(300))
    report.check("the config is untouched", digest(CONFIG) == original and not BACKUP.exists())
    report.check("Hermes starts a new server for the next call",
                 wait_until(lambda: client.call("get_config").error is None, 90) and server not in server_pids(),
                 seconds=round(time.monotonic() - started, 1))


def hermes_specifics(_client: HermesClient) -> None:
    report.group("L1 Hermes behaviour the guide has to mention")
    reset_config()
    with private_display() as env:
        with opened_client(env) as client:
            session = client.call("get_capabilities").data["display_server"]
            hidden = client.call("list_displays")
            report.check("Hermes withholds DISPLAY from MCP servers", hidden.code == "DISPLAY_BACKEND_ERROR"
                         and session == "headless", display_server=session, hermes_saw=hidden.brief())
            for _ in range(2):
                client.call("list_displays")
            paused = client.call("get_config")
            report.check("three failures in a row pause every Perdeon tool for about a minute", paused.error is not None
                         and paused.code is None, hermes_saw=paused.brief())
        with hermes_config(forward="DISPLAY"), opened_client(env) as client:
            session = client.call("get_capabilities").data["display_server"]
            shown = client.call("list_displays")
            report.check("env: {DISPLAY: ${DISPLAY}} brings both back", shown.error is None and session != "headless",
                         display_server=session, outputs=[o["name"] for o in (shown.data or {}).get("outputs", [])])


def killed_while_writing(_client: HermesClient) -> None:
    report.group("raw MCP client (no Hermes): SIGKILL across a write")

    def start_apply(grace_ms: int) -> subprocess.Popen[str]:
        process = subprocess.Popen(["perdeon", "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        for number, method, params in (
            (0, "initialize", {"protocolVersion": "2025-06-18"}),
            (1, "tools/call", {"name": "apply_config", "arguments": {"patch": {"grace_ms": grace_ms}}}),
        ):
            process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method, "params": params}) + "\n")
            process.stdin.flush()
            if number == 0:
                process.stdout.readline()
        return process

    reset_config()
    started = time.monotonic()
    calibration = start_apply(19_999)
    calibration.stdout.readline()
    full_write = time.monotonic() - started
    calibration.kill()
    calibration.communicate()

    kills, outcomes, broken = 100, {"old version": 0, "new version": 0}, []
    for attempt in range(kills):
        before, wanted = headline(on_disk())[0], 20_000 + attempt
        process = start_apply(wanted)
        time.sleep(full_write * 1.2 * attempt / kills)
        process.kill()
        process.communicate()
        try:
            value = headline(on_disk())[0]
            tomllib.loads(BACKUP.read_text())
            if value not in (before, wanted):
                raise ValueError(f"unexpected value {value}")
            outcomes["new version" if value == wanted else "old version"] += 1
        except (OSError, ValueError, KeyError) as exc:
            broken.append(f"kill {attempt}: {exc}")
    leftovers = [p for p in CONFIG.parent.iterdir() if p not in (CONFIG, BACKUP) and "lock" not in p.name]
    report.check("the file is always one complete version", not broken and all(outcomes.values()), kills=kills,
                 outcomes=outcomes, broken=broken[:3], temporary_files_left_behind=len(leftovers))
    report.check("the dead writer's lock does not block the next one", cli("config", "rollback")["ok"])


# -- layer 2: the whole Hermes agent loop ----------------------------------------------------------


def agent_loop(*, tool_search: bool) -> None:
    mode = "default Tool Search" if tool_search else "Tool Search off"
    report.group(f"L2 hermes chat, {mode}")
    grace = random.randrange(3000, 9000)  # the scripted model can only learn it from get_config
    original = reset_config(grace)

    def policy() -> Policy:
        if tool_search:
            found = yield Call("tool_search", {"queries": ["perdeon preview config changes"]}, raw=True)
            names = [PREFIX + "preview_config_changes", PREFIX + "apply_config"]
            schema = yield Call("tool_describe", {"names": names}, raw=True)
            report.check("the agent discovers the tools and their schemas", names[0] in found and "dry_run" in schema)
        current = ToolResult((yield Call("get_config"))).data
        target = [current["mirror"]["grace_ms"] + 1500, NEW_COLOR]
        patch = {"mirror": {"grace_ms": target[0]}, "poster": {"background_color": target[1]}}
        preview = ToolResult((yield Call("preview_config_changes", {"patch": patch}))).changes
        report.check("it previews a change computed from the value it read", set(preview) == TWO_FIELDS
                     and preview["mirror.grace_ms"] == [str(grace), str(grace + 1500)] and digest(CONFIG) == original,
                     diff=preview)
        applied = ToolResult((yield Call("apply_config", {"patch": patch}))).data
        seen = {"mcp": headline(ToolResult((yield Call("get_config"))).data), **views()}
        report.check("it applies the change and reads it back", applied["daemon_reloaded"] is True
                     and all(v == target for v in seen.values()), seen=seen)
        yield Call("set_mode", {"mode": "mirror"})
        status = ToolResult((yield Call("get_status"))).data
        report.check("it switches the daemon to mirror", status["mode"] == "mirror"
                     and cli("status")["data"]["mode"] == "mirror", mode=status["mode"])
        yield Call("set_mode", {"mode": "auto"})

        applied_hash = digest(CONFIG)
        invalid = ToolResult((yield Call("apply_config", {"patch": {"poster": {"background_color": "blue-ish"}}})))
        report.check("an invalid patch comes back as a structured error", invalid.code == "CONFIG_VALIDATION_ERROR"
                     and digest(CONFIG) == applied_hash, code=invalid.code)
        invented = "format_disk" if tool_search else "defragment_every_disk"
        unknown = ToolResult((yield Call(invented)))
        report.check("an unknown tool comes back as an error", unknown.error is not None, hermes_saw=unknown.brief(120))
        if not tool_search:
            swapped = ToolResult((yield Call("format_disk")))
            report.check("Hermes runs the closest real tool for a similar invented name (the guide warns)",
                         swapped.data["reloaded"] is True, called="format_disk", hermes_saw=swapped.brief(80))

        yield Call("rollback")
        restored = headline(ToolResult((yield Call("get_config"))).data)
        report.check("it rolls back to the original bytes", digest(CONFIG) == original and restored[0] == grace,
                     sha256_before=original, sha256_after=digest(CONFIG))
        yield f"Rolled back. The mirror grace delay is {restored[0]} ms again."

    with live_daemon():
        answer = run_chat(policy(), "Raise the Perdeon mirror grace delay by 1.5 seconds, make the poster background "
                                    "blue, check the result, then undo everything.", tool_search)
    report.check("hermes chat ends with the agent's answer", f"is {grace} ms again" in answer, answer=answer[-120:])


def agent_loop_with_killed_server() -> None:
    report.group("L2 hermes chat, MCP server killed during apply_config")
    original = reset_config()

    def policy() -> Policy:
        yield Call("get_config")
        kill_server_during_next_call()
        lost = ToolResult((yield Call("apply_config", {"patch": {"grace_ms": 9000}})))
        report.check("the agent is told that the call was lost", lost.error is not None, hermes_saw=lost.brief(300))
        state = ToolResult((yield Call("get_config")))
        report.check("it re-reads the state through a new server", state.error is None and headline(state.data)[0] == 7350
                     and digest(CONFIG) == original)
        yield Call("apply_config", {"patch": {"grace_ms": 9000}})
        report.check("the repeated change is applied", headline(on_disk())[0] == 9000)
        yield Call("rollback")
        yield "Recovered and rolled back."

    # The bundled skill is preloaded here the way a user would do it.
    shutil.copytree(SKILL, WORK / "hermes-home" / "skills" / "perdeon", dirs_exist_ok=True)
    answer = run_chat(policy(), "Set the Perdeon mirror grace delay to 9 seconds, then undo it.",
                      tool_search=True, skill="perdeon")
    report.check("hermes chat ends with the agent's answer", "Recovered and rolled back." in answer
                 and digest(CONFIG) == original)


def run_chat(policy: Policy, prompt: str, tool_search: bool, skill: str | None = None) -> str:
    """One `hermes chat -q` run with only the Perdeon toolset; returns what Hermes prints."""
    with StubModel(policy) as model, hermes_config(model_url=model.base_url, tool_search=tool_search):
        preload = ["-s", skill] if skill else []
        done = hermes("chat", "-q", prompt, "--oneshot", "-Q", "-t", "perdeon", "--max-turns", "40", *preload)
    if skill:
        report.check(f"hermes chat -s {skill} loads the bundled skill", "Non-Negotiable Safety Rules" in model.context,
                     context_characters=len(model.context))
    steps = [step["tool"].removeprefix(PREFIX) for step in model.transcript]
    report.check("the scripted conversation ran to its end", model.error is None and done.returncode == 0,
                 error=model.error, exit_code=done.returncode, streamed=model.streamed,
                 tools_offered=len(model.offered_tools), tool_calls=steps)
    return done.stdout.strip()


# -- run -------------------------------------------------------------------------------------------


def main() -> int:
    def guarded(step: Any, *args: Any, **kwargs: Any) -> None:
        try:
            step(*args, **kwargs)
        except Exception as exc:  # one broken group must not cost the evidence of the others
            traceback.print_exc()
            report.check("the group ran to its end", False, error=f"{type(exc).__name__}: {exc}")

    version = registration()
    with opened_client() as client:
        for step in (change_and_roll_back, errors_reach_hermes, tool_contract, daemon_through_hermes,
                     concurrent_writers, killed_server, hermes_specifics, killed_while_writing):
            guarded(step, client)
    guarded(agent_loop, tool_search=True)
    guarded(agent_loop, tool_search=False)
    guarded(agent_loop_with_killed_server)

    interfaces = [line.split(":")[0].strip() for line in Path("/proc/net/dev").read_text().splitlines()[2:]]
    checks = [check for group in report.groups.values() for check in group]
    failed = report.failed()
    (WORK / "report.json").write_text(json.dumps({
        "status": "failed" if failed else "passed",
        "passed": len(checks) - len(failed),
        "failed": failed,
        "hermes": {"version": version},
        "perdeon": {"version": subprocess.run(["perdeon", "--version"], capture_output=True, text=True).stdout.strip()},
        "not_real": ["language model: a scripted server on 127.0.0.1 chose every tool call",
                     "display: one Xvfb screen, so no monitor, poster window or pointer confinement was exercised"],
        "isolation": {"network_interfaces": interfaces, "hermes_home": "fresh, temporary", "credentials": "none"},
        "groups": report.groups,
    }, ensure_ascii=False))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
