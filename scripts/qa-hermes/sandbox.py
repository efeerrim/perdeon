"""Check `perdeon mcp` end to end with the real Hermes Agent client, on a temporary configuration.

Builds a throwaway sandbox, runs scenario.py in it and prints a sanitized JSON evidence report. Only
the language model (a scripted local server) and the display (a private Xvfb) are stand-ins.

The sandbox has no network, an empty /home and a fresh HERMES_HOME. The Hermes program and its
dependency tree are mounted read-only; its personal configuration, sessions, memory and credentials
are not visible. Nothing on the host is written except the work directory and --out.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SKILL = HERE.parents[1] / "skills" / "perdeon"
INSIDE = "/tmp/qa"
TIMEOUT_S = 1200
EXIT_FAILED = 1  # argparse uses 2 for usage errors


def main() -> int:
    parser = argparse.ArgumentParser(prog="run.sh", description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--perdeon", required=True, type=Path, metavar="PATH", help="perdeon binary to test")
    parser.add_argument("--hermes", metavar="PATH", help="hermes launcher (default: the one on PATH)")
    parser.add_argument("--out", type=Path, metavar="FILE", help="also write the JSON report to FILE")
    parser.add_argument("--keep", action="store_true", help="keep the work directory for inspection")
    args = parser.parse_args()

    perdeon = args.perdeon.resolve()
    if not os.access(perdeon, os.X_OK) or not perdeon.is_file():
        parser.error(f"not an executable file: {args.perdeon}")

    if args.hermes and not Path(args.hermes).is_file():
        parser.error(f"no such file: {args.hermes}")
    hermes = args.hermes or shutil.which("hermes")
    if not hermes:
        return emit(skipped("Hermes Agent is not installed (no `hermes` on PATH)"), args.out)
    launcher, root = find_checkout(Path(hermes))
    if root is None:
        return emit(skipped(f"no Hermes source checkout behind {hermes}; only checkout installs are supported"), args.out)
    missing = [tool for tool in ("bwrap", "Xvfb") if not shutil.which(tool)]
    if missing:
        return emit(skipped(f"required for isolation but missing: {', '.join(missing)}"), args.out)

    personal_config = Path.home() / ".hermes" / "config.yaml"
    before = sha256(personal_config)
    base = Path(tempfile.gettempdir()) / "perdeon-rc" / "hermes"
    base.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="run-", dir=base))  # created 0700
    try:
        with (work / "scenario.log").open("w") as log:
            command = sandbox_command(launcher, root, perdeon, work)
            try:
                code: int | str = subprocess.run(command, stderr=log, timeout=TIMEOUT_S).returncode
            except subprocess.TimeoutExpired:  # --die-with-parent and the PID namespace take everything down
                code = f"stopped after {TIMEOUT_S} s"
        report_file = work / "report.json"
        if not report_file.is_file():
            print(sanitize(tail(work / "scenario.log")), file=sys.stderr)
            print(f"error: the scenario ended without a report (exit: {code})", file=sys.stderr)
            return EXIT_FAILED
        report = json.loads(report_file.read_text())
    finally:
        if args.keep:
            print(f"work directory kept: {work}", file=sys.stderr)
        else:
            shutil.rmtree(work, ignore_errors=True)

    untouched = before == sha256(personal_config)
    report["isolation"]["personal_hermes_config_unchanged"] = untouched if before else "no personal config present"
    report["perdeon"]["sha256"] = sha256(perdeon)
    if not untouched:
        report["status"] = "failed"
        report["failed"].append("isolation: the personal Hermes config.yaml changed during the run")
    return emit(report, args.out)


def skipped(reason: str) -> dict:
    return {"status": "skipped", "reason": reason}


def emit(report: dict, out: Path | None) -> int:
    text = sanitize(json.dumps(report, indent=2, ensure_ascii=False))
    print(text)
    if out:
        out.write_text(text + "\n", encoding="utf-8")
    if report["status"] == "skipped":
        print(f"skipped: {report['reason']}", file=sys.stderr)
    return EXIT_FAILED if report["status"] == "failed" else 0


def sanitize(text: str) -> str:
    """The sandbox already hides personal paths; this is the second line of defence."""
    text = text.replace(str(Path.home()), "~")
    for private in {Path.home().name, socket.gethostname()}:
        if len(private) > 2:
            text = re.sub(rf"(?<![\w-]){re.escape(private)}(?![\w-])", "<redacted>", text)
    return text


def sha256(path: Path) -> str | None:
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None


def tail(path: Path, lines: int = 40) -> str:
    return "\n".join(path.read_text(errors="replace").splitlines()[-lines:])


def find_checkout(launcher: Path) -> tuple[Path, Path | None]:
    """Follow `exec <next launcher>` shims to the real launcher and its source tree."""
    for _ in range(5):
        launcher = launcher.resolve()
        for parent in launcher.parents:
            if (parent / "model_tools.py").is_file() and (parent / "hermes_cli").is_dir():
                return launcher, parent
        target = re.search(r'^exec "?(/[^"\s]+)"? "\$@"$', launcher.read_text(errors="replace")[:4096], re.M)
        if not target:
            break
        launcher = Path(target[1])
    return launcher, None


def sandbox_command(launcher: Path, root: Path, perdeon: Path, work: Path) -> list[str]:
    data = root.parent  # a managed install keeps its interpreter and dependencies beside the checkout
    hermes_home = work / "hermes-home"
    hermes_home.mkdir(mode=0o700)
    for name in ("home", "runtime", "config", "state", "data", "cache"):
        (work / name).mkdir(mode=0o700)

    mounts = ["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]
    for hidden in dict.fromkeys(("/home", "/tmp", "/run", "/mnt", "/media", "/var/tmp", str(Path.home()))):
        if Path(hidden).is_dir():
            mounts += ["--tmpfs", hidden]
    mounts += ["--ro-bind", str(root), str(root)]
    if (data / "tools").is_dir():
        mounts += ["--ro-bind", str(data / "tools"), str(data / "tools")]
        (hermes_home / "tools").symlink_to(data / "tools")
    for install in sorted((data / "installs").glob("*/environments")):
        mounts += ["--ro-bind", str(install), str(install)]
        for leases in install.glob("*/.leases"):  # Hermes records which process uses a tree
            mounts += ["--tmpfs", str(leases)]
        state = hermes_home / "installs" / install.parent.name
        state.mkdir(parents=True)
        (state / "environments").symlink_to(install)
        shutil.copyfile(install.parent / "facts.json", state / "facts.json")
    mounts += [
        "--bind", str(work), f"{INSIDE}/work",
        "--ro-bind", str(HERE), f"{INSIDE}/scripts",
        "--ro-bind", str(SKILL), f"{INSIDE}/skill",
        "--ro-bind", str(perdeon), f"{INSIDE}/bin/perdeon",
    ]

    inside = f"{INSIDE}/work"
    environment = {
        "PATH": f"{INSIDE}/bin:/usr/local/bin:/usr/bin:/bin",
        "LANG": "C.UTF-8",
        "HOME": f"{inside}/home",
        "XDG_RUNTIME_DIR": f"{inside}/runtime",
        "XDG_CONFIG_HOME": f"{inside}/config",
        "XDG_STATE_HOME": f"{inside}/state",
        "XDG_DATA_HOME": f"{inside}/data",
        "XDG_CACHE_HOME": f"{inside}/cache",
        "HERMES_HOME": f"{inside}/hermes-home",
        "HERMES_DISABLE_LAZY_INSTALLS": "1",
        "PYTHONDONTWRITEBYTECODE": "1",
        "PERDEON_QA_SANDBOX": inside,
        "PERDEON_QA_HERMES": str(launcher),
        "PERDEON_QA_SKILL": f"{INSIDE}/skill",
    }
    return [
        "bwrap", *mounts, "--unshare-net", "--unshare-pid", "--unshare-ipc", "--unshare-uts",
        "--hostname", "qa", "--die-with-parent", "--new-session", "--clearenv",
        *(part for name, value in environment.items() for part in ("--setenv", name, value)),
        "--chdir", inside, "/usr/bin/python3", "-I", f"{INSIDE}/scripts/scenario.py",
    ]


if __name__ == "__main__":
    sys.exit(main())
