#!/usr/bin/env python3
"""Assemble or verify a Perdeon release-candidate test kit.

    kit.py assemble --platform PLATFORM --bin-dir DIR --target TRIPLE [--app Perdeon.app] [--out DIR]
    kit.py verify KIT_DIR
    kit.py label

One implementation for every platform, so that the kits cannot drift apart. The archives are
reproducible: sorted entries, one fixed timestamp (SOURCE_DATE_EPOCH), no account names or ids.
Python 3.9+, standard library only. Build side only; a kit never needs Python.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
import os
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parent.parent

# The label exists only on kits and manifests; Cargo.toml has the version of the release.
RC_SUFFIX = "rc.1"
LICENSES = ["LICENSE", "LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_LICENSES.md"]
REPORTS_DIR = "raporlar"

# file stem -> (perdeon-qa subcommand, title, notice shown before it starts)
STAGES = {
    "1-SALT-OKUNUR-TEST": (
        "readonly",
        "Salt okunur test",
        "Bu adım hiçbir şeyi değiştirmez, yalnızca okur.",
    ),
    "2-EKRAN-DUZENI-TESTI": (
        "layout",
        "Ekran düzeni testi",
        "DİKKAT: Bu adım ekran düzenini kısa süre DEĞİŞTİRİR, sonra eski haline getirir.",
    ),
    "3-IMLEC-TESTI": (
        "pointer",
        "İmleç testi",
        "DİKKAT: Bu adım ekranı DEĞİŞTİRİR ve imleci kısa süre tek ekranda tutar.",
    ),
}


class Platform:
    def __init__(self, folder: str, extension: str, binaries: list[str], rescue: str, archive: str):
        self.folder = folder
        self.extension = extension
        self.binaries = binaries
        self.rescue = rescue
        self.archive = archive
        self.windows = folder == "windows"


PLATFORMS = {
    "windows-x64": Platform(
        "windows", ".cmd", ["perdeon.exe", "perdeonw.exe", "perdeon-qa.exe"], "perdeon-rescue.ps1", ".zip"
    ),
    "macos-arm64": Platform("macos", ".command", ["perdeon-qa"], "perdeon-rescue.sh", ".zip"),
    "macos-x86_64": Platform("macos", ".command", ["perdeon-qa"], "perdeon-rescue.sh", ".zip"),
    "linux-x86_64": Platform("linux", ".sh", ["perdeon", "perdeon-qa"], "perdeon-rescue.sh", ".tar.gz"),
}


class KitError(Exception):
    """A kit that cannot be built or does not match its manifest."""


def rc_label() -> str:
    return f"{cargo_version().split('-')[0]}-{RC_SUFFIX}"


def cargo_version() -> str:
    text = (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
    package = text.split("[package]", 1)[1].split("\n[", 1)[0]
    match = re.search(r'^version\s*=\s*"([^"]+)"', package, re.MULTILINE)
    if not match:
        raise KitError("no package version in Cargo.toml")
    return match.group(1)


def git(*args: str) -> str:
    try:
        return subprocess.run(
            ["git", "-C", str(REPO_ROOT), *args], check=True, capture_output=True, text=True
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return ""


def source_state() -> tuple[str, bool]:
    """(commit, has uncommitted changes). A build container passes both in the environment."""
    commit = os.environ.get("PERDEON_GIT_COMMIT") or git("rev-parse", "HEAD") or "unknown"
    dirty = os.environ.get("PERDEON_GIT_DIRTY")
    return commit, dirty == "1" if dirty else bool(git("status", "--porcelain"))


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


# ------------------------------------------------------------------------------------- assemble

def write_text(path: Path, text: str, windows: bool) -> None:
    """Text as the target platform expects it.

    Batch files need CRLF and must not start with a byte order mark. Notepad on older Windows 10
    builds and Windows PowerShell 5.1 do need the mark to recognise UTF-8.
    """
    text = text.lstrip("\ufeff").replace("\r\n", "\n")
    if windows:
        text = text.replace("\n", "\r\n")
        if path.suffix.lower() in (".txt", ".ps1"):
            text = "\ufeff" + text
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text.encode("utf-8"))


def fill(template: str, values: dict[str, str]) -> str:
    text = re.sub(r"@([A-Z_]+)@", lambda m: values.get(m.group(1), m.group(0)), template)
    leftover = re.search(r"@[A-Z_]+@", text)
    if leftover:
        raise KitError(f"unfilled placeholder {leftover.group(0)}")
    return text


def copy_program(source: Path, target: Path) -> None:
    if not source.is_file():
        raise KitError(f"missing build output: {source.name}")
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(0o755)


def stage_kit(root: Path, name: str, args: argparse.Namespace, label: str) -> None:
    platform = PLATFORMS[name]
    templates = HERE / platform.folder
    values = {"LABEL": label, "ARCH": "Apple Silicon" if name.endswith("arm64") else "Intel"}

    for binary in platform.binaries:
        copy_program(args.bin_dir / binary, root / "bin" / binary)
    if platform.folder == "macos":
        if not args.app or not (args.app / "Contents/MacOS/perdeon").is_file():
            raise KitError("macOS kits need --app Perdeon.app")
        shutil.copytree(args.app, root / "Perdeon.app", symlinks=True)
        info = plistlib.loads((args.app / "Contents/Info.plist").read_bytes())
        values["MIN_MACOS"] = info["LSMinimumSystemVersion"]

    rescue = root / "rescue" / platform.rescue
    write_text(rescue, (REPO_ROOT / "scripts/rescue" / platform.rescue).read_text("utf-8"), platform.windows)
    rescue.chmod(0o755)

    launcher = root / f"0-KURTARMA{platform.extension}"
    write_text(launcher, (templates / launcher.name).read_text("utf-8"), platform.windows)
    launcher.chmod(0o755)

    template = (templates / f"stage{platform.extension}.in").read_text("utf-8")
    separator = "\\" if platform.windows else "/"
    for stem, (command, title, notice) in STAGES.items():
        launcher = root / f"{stem}{platform.extension}"
        rescue_args = "" if command == "readonly" else f'--rescue "rescue{separator}{platform.rescue}" '
        text = fill(template, {
            **values, "COMMAND": command, "TITLE": title, "NOTICE": notice, "RESCUE_ARGS": rescue_args,
        })
        write_text(launcher, text, platform.windows)
        launcher.chmod(0o755)

    readme = (templates / "BENI-OKU.txt").read_text("utf-8")
    write_text(root / "BENI-OKU.txt", fill(readme, values), platform.windows)
    for license_name in LICENSES:
        target = root / "LISANSLAR" / license_name
        target.parent.mkdir(exist_ok=True)
        shutil.copyfile(REPO_ROOT / license_name, target)
    (root / REPORTS_DIR).mkdir()


def write_manifest(root: Path, name: str, args: argparse.Namespace, label: str) -> None:
    commit, dirty = source_state()
    files = [p for p in sorted(root.rglob("*")) if p.is_file()]
    manifest = {
        "product": "Perdeon",
        "label": label,
        "cargo_version": cargo_version(),
        "platform": name,
        "target": args.target,
        "git_commit": commit,
        "git_dirty": dirty,
        "files": [
            {"path": p.relative_to(root).as_posix(), "size": p.stat().st_size, "sha256": sha256(p)}
            for p in files
        ],
    }
    text = json.dumps(manifest, indent=2, ensure_ascii=False) + "\n"
    (root / "MANIFEST.json").write_bytes(text.encode("utf-8"))


def entries(root: Path) -> list[Path]:
    return [root, *sorted(root.rglob("*"))]


def executable(path: Path) -> bool:
    if path.suffix in (".sh", ".command", ".cmd", ".exe"):
        return True
    return path.parent.name in ("bin", "MacOS")


def write_zip(archive: Path, root: Path, epoch: int) -> None:
    stamp = time.gmtime(epoch)[:6]
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as out:
        for path in entries(root):
            arcname = path.relative_to(root.parent).as_posix()
            directory = path.is_dir()
            info = zipfile.ZipInfo(arcname + ("/" if directory else ""), stamp)
            info.create_system = 3  # Unix: lets macOS restore the executable bits.
            mode = 0o40755 if directory else 0o100755 if executable(path) else 0o100644
            info.external_attr = (mode << 16) | (0x10 if directory else 0)
            info.compress_type = zipfile.ZIP_STORED if directory else zipfile.ZIP_DEFLATED
            out.writestr(info, b"" if directory else path.read_bytes())


def write_tar_gz(archive: Path, root: Path, epoch: int) -> None:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w", format=tarfile.GNU_FORMAT) as out:
        for path in entries(root):
            info = tarfile.TarInfo(path.relative_to(root.parent).as_posix())
            info.mtime = epoch
            if path.is_dir():
                info.type, info.mode = tarfile.DIRTYPE, 0o755
                out.addfile(info)
            else:
                data = path.read_bytes()
                info.size, info.mode = len(data), 0o755 if executable(path) else 0o644
                out.addfile(info, io.BytesIO(data))
    with open(archive, "wb") as raw, gzip.GzipFile("", "wb", 9, raw, mtime=0) as packed:
        packed.write(buffer.getvalue())


def assemble(args: argparse.Namespace) -> None:
    label = rc_label()
    platform = PLATFORMS[args.platform]
    epoch = max(int(os.environ.get("SOURCE_DATE_EPOCH") or git("log", "-1", "--format=%ct") or 0), 315619200)
    top = f"Perdeon-{label}-test-{args.platform}"
    args.out.mkdir(parents=True, exist_ok=True)
    archive = args.out / f"{top}{platform.archive}"
    with tempfile.TemporaryDirectory(prefix="perdeon-kit-") as temp:
        root = Path(temp) / top
        root.mkdir()
        stage_kit(root, args.platform, args, label)
        write_manifest(root, args.platform, args, label)
        verify(root)
        write = write_zip if platform.archive == ".zip" else write_tar_gz
        write(archive, root, epoch)
    checksum = archive.with_name(archive.name + ".sha256")
    checksum.write_bytes(f"{sha256(archive)}  {archive.name}\n".encode("ascii"))
    print(f"Built: {archive} ({archive.stat().st_size / 1048576:.1f} MiB)")


# --------------------------------------------------------------------------------------- verify

def verify(root: Path) -> None:
    """Contract check: the promised files exist and every file matches the manifest."""
    manifest = json.loads((root / "MANIFEST.json").read_text("utf-8"))
    name = manifest["platform"]
    platform = PLATFORMS[name]
    listed = {entry["path"]: entry for entry in manifest["files"]}
    required = [f"{stem}{platform.extension}" for stem in ("0-KURTARMA", *STAGES)]
    required += [f"bin/{binary}" for binary in platform.binaries]
    required += ["BENI-OKU.txt", f"rescue/{platform.rescue}"]
    required += [f"LISANSLAR/{license_name}" for license_name in LICENSES]
    if platform.folder == "macos":
        required += ["Perdeon.app/Contents/MacOS/perdeon", "Perdeon.app/Contents/Info.plist"]
    problems = [f"missing {path}" for path in required if path not in listed]
    if not (root / REPORTS_DIR).is_dir():
        problems.append(f"missing {REPORTS_DIR}/")

    for path, entry in listed.items():
        file = root / path
        if not file.is_file():
            problems.append(f"listed but absent: {path}")
        elif sha256(file) != entry["sha256"]:
            problems.append(f"content differs from the manifest: {path}")
    present = {p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()}
    extra = {p for p in present - set(listed) - {"MANIFEST.json"} if not p.startswith(f"{REPORTS_DIR}/")}
    problems += [f"not listed: {path}" for path in sorted(extra)]

    if os.name == "posix" and platform.folder != "windows":
        for path in required:
            file = root / path
            if executable(file) and file.is_file() and not os.access(file, os.X_OK):
                problems.append(f"not executable: {path}")
    if platform.windows:
        for launcher in root.glob("*.cmd"):
            data = launcher.read_bytes()
            if data.startswith(b"\xef\xbb\xbf") or data.count(b"\n") != data.count(b"\r\n"):
                problems.append(f"needs CRLF line endings and no byte order mark: {launcher.name}")
    if problems:
        raise KitError("kit check failed:\n  " + "\n  ".join(problems))
    dirty = " + uncommitted changes" if manifest["git_dirty"] else ""
    print(f"Kit ok: {manifest['label']} {name}, {len(listed)} files, commit {manifest['git_commit'][:12]}{dirty}")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Assemble or verify a Perdeon test kit.")
    commands = parser.add_subparsers(dest="command", required=True)
    build = commands.add_parser("assemble", help="build a kit archive from finished binaries")
    build.add_argument("--platform", required=True, choices=sorted(PLATFORMS))
    build.add_argument("--bin-dir", required=True, type=Path, help="directory with the built programs")
    build.add_argument("--target", required=True, help="Rust target triple, recorded in the manifest")
    build.add_argument("--app", type=Path, help="signed Perdeon.app (macOS only)")
    build.add_argument("--out", type=Path, default=REPO_ROOT / "dist/rc", help="default: dist/rc")
    check = commands.add_parser("verify", help="check an unpacked kit against its manifest")
    check.add_argument("kit", type=Path)
    commands.add_parser("label", help="print the release-candidate label")
    args = parser.parse_args(argv)
    try:
        if args.command == "assemble":
            assemble(args)
        elif args.command == "verify":
            verify(args.kit)
        else:
            print(rc_label())
    except (KitError, OSError, KeyError, ValueError) as error:
        print(f"kit: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
