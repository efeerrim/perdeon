#!/usr/bin/env python3
"""Audit distributable Perdeon bundles for private or unexpected content.

    python3 scripts/audit-bundle.py [--denylist FILE]... PATH...
    python3 scripts/audit-bundle.py --self-test

PATH is an archive (.zip, .tar.*, .deb, .rpm, .AppImage, .dmg on macOS), a single file or a directory.
Archives are unpacked recursively into a fresh temporary directory and EVERY file is inspected,
binaries included (UTF-8/ASCII and UTF-16 text). Anything that cannot be opened is a finding, so an
unknown container never passes silently.

Findings are printed as category + file. The sensitive value itself is never printed; path
components that contain one are redacted.

The denylist is a local file that must never be committed: one case-insensitive regex per line, or
`sha256:<hex>` to reject one exact file. `.privacy-denylist.local` in the repository root is loaded
automatically when present.

Exit codes: 0 clean, 1 findings, 2 usage error. Python 3.9+, standard library only.
"""

from __future__ import annotations

import argparse
import bz2
import getpass
import gzip
import hashlib
import io
import lzma
import os
import re
import shutil
import socket
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import zipfile
import zlib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent

MAX_DEPTH = 6
MAX_MEMBERS = 100_000
MAX_TOTAL_BYTES = 4 * 1024**3

# Images that may ship, by exact content. Everything else is rejected, including images compiled
# into an executable.
ALLOWED_IMAGES = {
    "27f958f04d91875350072b331592060cf1219ce41b246f59698230d4529767ea": "assets/posters/atrium-small.jpg",
    "3ca372f73a21d58e7faea1a411fded694cd9ff35c2f1dfbd4dff329d55728b90": "assets/posters/atrium.jpg",
    "3213a9c71782797c973c1aac0bdf9b9e27385159b0a1a03217a15e4df5401609": "assets/posters/cove-small.jpg",
    "f3d1c357896ccff2e9abf772b30f89ec1fd72d1a8b35df25bcf0e76a35af054d": "assets/posters/cove.jpg",
    "8c2d69fb381f10cf58246ab5c7f4c16d2207b17ac3016a10fce79a47b69a3dbe": "assets/posters/silk-small.jpg",
    "f6b56ff756f59fa96a9b2fbd278d0a28a15e377f0d605da8b32087524c794bf2": "assets/posters/silk.jpg",
    "2f3d4202cf58390778d2a2d0c637304ccf8bfd96b65fc02df9ae5064980b4e7d": "assets/posters/tide-small.jpg",
    "a96a810e57c8817a68a2dbd4e6c6447fa71da7a1505cf663f004de5e09296450": "assets/posters/tide.jpg",
    "35ed3a6314bfa4550a59d12886c7475ca0f8215033f28d6868f652268e9130ff": "Perdeon application icon",
    "ed061fb78aa906280c4d8992123f56f8321a50616e060fb868d63b00db244373": "the same icon in the Windows format",
    "8d352cb9b2ab243e184485f1fa493587dad40c08c8ba3749d023dd5e26ec2f4e": "its largest size, a PNG inside the Windows programs",
    "8d02ce515976635734b850b6397084ef7c12c6df9eba17ed6bb8a5eb94630b65": "the same icon in the macOS format",
    "083c905cd0d456651adf4dfd8be0020bf353948a91124edc044f012b88b2a31b": "drawing of the icon",
    "f454b6d99af44b54a93513f3166473c4fec161a43512c3ecdf7eda9b1bc24eb5": "menu bar symbol",
    "d944bdddbe950c270e86465b4965b54d166e89325c9ae3e9cb5f6f1c1112b2d2": "menu bar symbol while the screen is shared",
    "31bbc7de655ccdf16efb6adb9959b5c6b9318befa0cdae88499b072549a55e3f": "eframe 0.30 default window icon",
    "a78772f5f1e5927d976d36b5b217cd8fa309a110c5f10c11da43c805ec1f90c7": "window of the macOS disk image",
    "af2d04b1458e5fb88622463950dde5b6177ffdb592eec9d5df7a391ec2f06fcd": "drawing of that window",
    "463eae02434b126bc01fc4aa5b1efd88fcb53313b05d180a199bfe064273cefd": "Inno Setup 6.7 wizard picture, light",
    "17977f77a0efda5a90042fd103ff7128601a02011eeac8a138c0e44fad2152ff": "Inno Setup 6.7 wizard picture, dark",
}

# Only the raw outer file can contain these compressed fragments. The extracted
# executables must still contain the original, unmodified allowlisted JPEGs.
PACKED_POSTERS = {
    # Inno Setup's executable filter transforms four bytes after E9 in silk-small.jpg.
    "3a35147f2e58118a5dd8da6bc890a81129b67d35c90b43458498c469487c37d9": "-setup.exe",
    # A 12-byte zstd frame header splits atrium.jpg in the SquashFS stream.
    "3527ba625415e4216dc99ec5aefc50cf347c5cb688c5d9c70365ff7fe9f15cff": ".AppImage",
}

# Preserve upstream copyright contacts only in these exact AppImage license files.
RUNTIME_NOTICES = {
    "squashfuse.txt": "9e909cc8a8ba27b1a649c964cf9eda37de911f3138c2b64e6d2f01703904ac13",
    "zlib.txt": "845efc77857d485d91fb3e0b884aaa929368c717ae8186b66fe1ed2495753243",
}

SECRET_PATTERNS = [
    ("private-key", re.compile(r"BEGIN (?:RSA |EC |OPENSSH |DSA |PGP )?PRIVATE KEY")),
    ("github-token", re.compile(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}\b")),
    ("github-pat", re.compile(r"\bgithub_pat_[A-Za-z0-9_]{30,}\b")),
    ("aws-key", re.compile(r"\bAKIA[0-9A-Z]{16}\b")),
    ("slack-token", re.compile(r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b")),
    ("gitlab-token", re.compile(r"\bglpat-[A-Za-z0-9_-]{20,}\b")),
    ("stripe-key", re.compile(r"\b(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{20,}\b")),
    ("google-api-key", re.compile(r"\bAIza[0-9A-Za-z_-]{35}\b")),
    ("anthropic-key", re.compile(r"\bsk-ant-[A-Za-z0-9_-]{20,}\b")),
    ("openai-key", re.compile(r"\bsk-(?:proj-)?[A-Za-z0-9_-]{24,}\b")),
    ("npm-token", re.compile(r"\bnpm_[A-Za-z0-9]{30,}\b")),
    ("pypi-token", re.compile(r"\bpypi-[A-Za-z0-9_-]{30,}\b")),
    ("jwt", re.compile(r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b")),
]

# Placeholder accounts used in documentation. CI accounts are deliberately absent: inside a bundle
# they mean that a build path leaked.
PLACEHOLDER_USERS = {
    "user", "username", "youruser", "myuser", "you", "alice", "bob", "example", "demo", "public",
}
HOME_PATTERNS = [
    re.compile(r"/home/([A-Za-z0-9_.-]+)"),
    re.compile(r"/Users/([A-Za-z0-9_.-]+)"),
    re.compile(r"[A-Za-z]:[\\/]+Users[\\/]+([A-Za-z0-9_.-]+)"),
]
BUILD_PATH_PATTERN = re.compile(
    r"\.cargo[\\/]+registry"
    r"|\.rustup[\\/]+toolchains"
    r"|/usr/local/(?:cargo|rustup)/"
    r"|/cargo-home/"
    r"|/__w/"
    r"|/github/(?:home|workspace)"
    r"|/var/folders/"
    r"|\b[A-Za-z]:\\+a\\+"
    r"|[\\/][^\x00-\x1f\"<>|]{1,200}\.pdb\b"
)

IPV4_PATTERN = re.compile(r"(?<![\d.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?![\d.])")
IPV6_PATTERN = re.compile(r"\b(?:fd[0-9a-fA-F]{2}|fe80):[0-9a-fA-F:]{2,}\b")

EMAIL_TAIL = re.compile(r"@([A-Za-z0-9-]{1,63}(?:\.[A-Za-z0-9-]{1,63}){0,4}\.[A-Za-z]{2,24})\b")
# Two characters at least: in machine code a lone letter before "@" is chance, not an address.
EMAIL_LOCAL = re.compile(r"[A-Za-z0-9_%+][A-Za-z0-9._%+-]+$")
PLAUSIBLE_DOMAIN = re.compile(
    r"(?!lib)[a-z0-9.-]+\.(?:[a-z]{2}|com|net|org|edu|gov|mil|int|info|biz|name|dev|app|cloud|online|site|tech|xyz)"
)
ALLOWED_EMAIL_DOMAINS = {
    "github.com", "users.noreply.github.com", "example.com", "example.org",
    "perdeon.tr", "perdeon.io", "perdeon.org", "perdeon.dev",
}
# Exact upstream license contacts. Other addresses on those domains are findings.
UPSTREAM_CONTACTS = {("ffmpeg-devel", "ffmpeg.org"), ("slouken", "libsdl.org")}
# A printable run inside the arm64 __TEXT,__text instructions of universal
# ffplay 9.1 resembles an address. Match only the inspected machine code,
# never its apparent domain, a whole binary, or any of the other text checks.
FFPLAY_ARM64_CODE = bytes.fromhex("0c0a6f644039ce25cf9aad696e386e5840392e796ef86f0c40b9ec010c0a6f68")
# Exactly the two upstream source archives shipped for rebuilding the standalone tools.
MEDIA_SOURCES = {
    "ffmpeg-9.1.tar.xz": "1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433",
    "SDL2-2.32.10.tar.gz": "5f5993c530f084535c65a6879e9b26ad441169b3e25d789d83287040a9ca5165",
}

# What `strings` would print from a binary, extended to valid multi-byte UTF-8 (Turkish terms).
UTF8_RUN = re.compile(
    rb"(?:[\x09\x0a\x0d\x20-\x7e]|[\xc2-\xdf][\x80-\xbf]|[\xe1-\xef][\x80-\xbf]{2}){4,}"
)
# Runs of UTF-16 code units from Basic Latin, Latin-1 and Latin Extended-A (Turkish letters live
# there). Matching at any byte offset covers little- and big-endian text alike.
PACKED_TEXT_MIN = 16  # characters
UTF16_RUN = re.compile(rb"(?:[\x09\x0a\x0d\x20-\x7e\xa0-\xff]\x00|[\x00-\x7f]\x01){4,}")

FORBIDDEN_NAMES = {
    "config.toml", "state.json", ".env", ".ds_store", "thumbs.db", "desktop.ini",
    "claude.md", "agents.md", "id_rsa", "id_ed25519", "core", "daemon.pid",
}
FORBIDDEN_NAME_PATTERN = re.compile(
    r"\.(?:log|bak|orig|rej|swp|swo|pdb|pem|key|p12|pfx|mobileprovision|local\.toml)$"
    r"|\.(?:bak|corrupt|before-rollback)\.|^\.env\.|^\._|^snapshot\.|~$",
    re.IGNORECASE,
)
FORBIDDEN_DIRS = {
    "__macosx", ".git", ".claude", ".planning", "graphify-out", ".idea", ".vscode",
}
# Created by macOS on a mounted volume, not by the packager.
VOLUME_DIRS = {".fseventsd", ".trashes", ".spotlight-v100", ".temporaryitems"}

IMAGE_SUFFIXES = (
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".tif", ".tiff", ".ico", ".icns", ".heic",
    ".heif", ".avif", ".jxl", ".psd", ".svg", ".svgz", ".xcf", ".raw", ".dng",
)
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

GENERIC_IDENTITIES = {
    "root", "runner", "runneradmin", "user", "admin", "administrator", "localhost", "ubuntu",
    "debian", "fedora", "build", "builder", "nobody", "node", "home", "users",
}


class AuditError(Exception):
    """A bundle that cannot be opened safely."""


def machine_identity() -> list[str]:
    """Account and host names of this machine, without generic ones that would match prose."""
    names = {Path.home().name, socket.gethostname(), socket.gethostname().split(".")[0]}
    names.add(os.environ.get("COMPUTERNAME", ""))
    try:
        names.add(getpass.getuser())
    except (KeyError, OSError):
        pass  # A container user without a passwd entry has no name to leak.
    return sorted(n for n in names if len(n) >= 4 and n.lower() not in GENERIC_IDENTITIES)


def load_denylist(path: Path) -> tuple[list[re.Pattern[str]], set[str]]:
    patterns, hashes = [], set()
    for number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        digest = re.fullmatch(r"sha256:([0-9a-fA-F]{64})", line)
        if digest:
            hashes.add(digest.group(1).lower())
            continue
        try:
            patterns.append(re.compile(line, re.IGNORECASE))
        except re.error:
            raise AuditError(f"denylist line {number} is not a valid regular expression") from None
    return patterns, hashes


# --------------------------------------------------------------------------------------- images

def png_end(data: bytes, start: int) -> tuple[int, bool] | None:
    """(end offset, has metadata) of the valid PNG at `start`, or None."""
    pos, metadata, first = start + 8, False, True
    while pos + 12 <= len(data):
        length, kind = struct.unpack_from(">I4s", data, pos)
        end = pos + 12 + length
        if end > len(data) or (first and kind != b"IHDR"):
            return None
        if zlib.crc32(data[pos + 4 : end - 4]) != struct.unpack_from(">I", data, end - 4)[0]:
            return None
        first = False
        metadata |= kind in (b"tEXt", b"iTXt", b"zTXt", b"eXIf")
        if kind == b"IEND":
            return end, metadata
        pos = end
    return None


def jpeg_end(data: bytes, start: int) -> tuple[int, bool] | None:
    """(end offset, has metadata) of the plausible JPEG at `start`, or None."""
    pos, metadata, frame, scan = start + 2, False, False, False
    while pos + 4 <= len(data) and data[pos] == 0xFF:
        marker = data[pos + 1]
        if marker == 0xFF:  # marker fill
            pos += 1
            continue
        if scan and marker not in (0xC4, 0xCC, 0xDA, 0xDB, 0xDC, 0xDD, 0xFE) and not 0xE0 <= marker <= 0xEF:
            return None
        length = struct.unpack_from(">H", data, pos + 2)[0]
        if length < 2 or marker in (0x00, 0xFF) or 0xD0 <= marker <= 0xD9:
            return None
        metadata |= marker in (0xE1, 0xED, 0xFE)
        frame |= marker in (0xC0, 0xC1, 0xC2)
        pos += 2 + length
        if marker == 0xDA:
            # A disk image can store one part of a JPEG verbatim and the next
            # in a compressed extent. Never join a partial scan to a random EOI.
            # Continue at a real marker, including the next progressive scan.
            scan = True
            while True:
                pos = data.find(b"\xff", pos)
                if pos < 0 or pos + 1 >= len(data):
                    return None
                code = data[pos + 1]
                if code == 0xD9:
                    return (pos + 2, metadata) if frame else None
                if code == 0 or 0xD0 <= code <= 0xD7:
                    pos += 2  # escaped FF or restart
                elif code == 0xFF:
                    pos += 1
                else:
                    break
    return None


def carve_images(data: bytes) -> list[tuple[str, bytes, bool]]:
    """Complete PNG and JPEG files found anywhere in `data`."""
    found = []
    for magic, parse, kind in (
        (PNG_SIGNATURE, png_end, "png"),
        (b"\xff\xd8\xff", jpeg_end, "jpeg"),
    ):
        pos = data.find(magic)
        while pos != -1:
            parsed = parse(data, pos)
            if parsed:
                found.append((kind, data[pos : parsed[0]], parsed[1]))
            pos = data.find(magic, parsed[0] if parsed else pos + 1)
    return found


def is_image(name: str, data: bytes) -> bool:
    head = data[:256]
    return (
        name.lower().endswith(IMAGE_SUFFIXES)
        or head.startswith((PNG_SIGNATURE, b"\xff\xd8\xff", b"GIF87a", b"GIF89a", b"8BPS", b"icns"))
        or head.startswith((b"II*\x00", b"MM\x00*", b"gimp xcf", b"\xff\x0a"))
        or (head[:4] == b"RIFF" and head[8:12] == b"WEBP")
        or (head[4:8] == b"ftyp" and head[8:12] in (b"heic", b"heix", b"mif1", b"avif"))
        or (head[:2] == b"BM" and len(data) == struct.unpack_from("<I", data.ljust(6, b"\0"), 2)[0])
        or b"<svg" in head
    )


# --------------------------------------------------------------------------------------- audit

class Auditor:
    def __init__(
        self,
        identity: list[str],
        denylist: list[re.Pattern[str]],
        rejected_hashes: set[str],
    ) -> None:
        self.identity = [
            re.compile(rf"(?<![A-Za-z0-9]){re.escape(name)}(?![A-Za-z0-9])", re.IGNORECASE)
            for name in identity
        ]
        self.denylist = denylist
        self.rejected_hashes = rejected_hashes
        self.findings: set[tuple[str, str]] = set()
        self.files = 0
        self.members = 0
        self.unpacked = 0

    # ---- reporting

    def report(self, category: str, label: str) -> None:
        self.findings.add((category, self.redact(label)))

    def redact(self, label: str) -> str:
        """Hide path components that contain a sensitive value themselves."""
        if self.text_categories(label):
            parts = re.split(r"([/!])", label)
            label = "".join("[redacted]" if self.text_categories(p) else p for p in parts)
            if self.text_categories(label):  # The value spans several components.
                return "[redacted path]"
        return label

    # ---- text rules

    def text_categories(self, text: str, binary: bool = False) -> set[str]:
        hits = set()
        for tag, pattern in SECRET_PATTERNS:
            if pattern.search(text):
                hits.add(f"secret:{tag}")
        for pattern in HOME_PATTERNS:
            if any(m.group(1).lower() not in PLACEHOLDER_USERS for m in pattern.finditer(text)):
                hits.add("home-path")
        if BUILD_PATH_PATTERN.search(text):
            hits.add("build-path")
        if any(is_private_ipv4(m) for m in IPV4_PATTERN.finditer(text)) or IPV6_PATTERN.search(text):
            hits.add("private-ip")
        if has_foreign_email(text, binary):
            hits.add("email")
        if any(p.search(text) for p in self.identity):
            hits.add("build-identity")
        if any(p.search(text) for p in self.denylist):
            hits.add("denylist")
        return hits

    def scan_text(self, data: bytes, label: str, packed: bool = False) -> None:
        """`packed` data is unpacked and scanned as well. Its raw bytes are close to random, and one
        file in sixty of 4.5 MB contains what looks like an address, so one counts there only in
        a readable stretch."""
        binary = b"\0" in data
        for pattern, encoding in ((UTF8_RUN, "utf-8"), (UTF16_RUN, "utf-16-le")):
            runs = [m.group().decode(encoding, "replace") for m in pattern.finditer(data)]
            hits = self.text_categories("\n".join(runs), binary)
            if "email" in hits and not binary:
                notice = label.partition(".AppImage!AppDir/usr/share/doc/perdeon/runtime/")[2]
                if notice in RUNTIME_NOTICES and hashlib.sha256(data).hexdigest() == RUNTIME_NOTICES[notice]:
                    hits.discard("email")
            if ("email" in hits and encoding == "utf-8" and label.endswith("/ffplay")
                    and data.startswith(b"\xca\xfe\xba\xbe") and FFPLAY_ARM64_CODE in data):
                other = data.replace(FFPLAY_ARM64_CODE, b"\0")
                if not any(has_foreign_email(m.group().decode("utf-8", "replace"), True)
                           for m in UTF8_RUN.finditer(other)):
                    hits.discard("email")
            if packed and "email" in hits:
                readable = "\n".join(run for run in runs if len(run) >= PACKED_TEXT_MIN)
                if not has_foreign_email(readable, binary):
                    hits.discard("email")
                else:
                    # Enough to tell chance from text, without repeating the address in a log.
                    found = [run for run in runs if has_foreign_email(run, binary)]
                    shapes = {re.sub(r"[A-Za-z]", "a", re.sub(r"[0-9]", "9", run))[:60] for run in found}
                    print(f"note: shape of the address in {self.redact(label)}: {sorted(shapes)[:3]}")
            for category in hits:
                self.report(category, label)

    # ---- names

    def scan_name(self, relative: str, label: str) -> None:
        parts = relative.lower().split("/")
        name = parts[-1]
        # The look of the installation window. Its content is scanned like that of any other file.
        window = label.lower().endswith(".dmg!.ds_store")
        if (name in FORBIDDEN_NAMES and not window) or FORBIDDEN_NAME_PATTERN.search(name):
            self.report("forbidden-file", label)
        if FORBIDDEN_DIRS.intersection(parts[:-1]):
            self.report("forbidden-file", label)
        if "raporlar" in parts[:-1]:
            self.report("test-report", label)
        for category in self.text_categories(relative):
            self.report(category, label)

    # ---- files

    def scan_file(self, path: Path, relative: str, label: str, depth: int) -> None:
        self.files += 1
        self.scan_name(relative, label)
        data = path.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        if digest in self.rejected_hashes:
            self.report("denylisted-file", label)
        if path.name in MEDIA_SOURCES:
            if digest != MEDIA_SOURCES[path.name]:
                self.report("upstream-source-mismatch", label)
            return

        if is_image(path.name, data) and digest not in ALLOWED_IMAGES:
            self.report("image-not-allowlisted", label)
        for _, image, metadata in carve_images(data):
            image_digest = hashlib.sha256(image).hexdigest()
            if metadata:
                self.report("image-metadata", label)
            if image_digest in self.rejected_hashes:
                self.report("denylisted-file", label)
            elif image_digest not in ALLOWED_IMAGES and digest not in ALLOWED_IMAGES:
                outer = PACKED_POSTERS.get(image_digest)
                if not (outer and label.endswith(outer) and data.startswith(b"MZ" if outer == "-setup.exe" else b"\x7fELF")):
                    self.report("image-not-allowlisted", label)

        self.scan_text(data, label, packed=self.pick_unpacker(path, data) is not None)
        self.open_container(path, data, label, depth)

    def scan_tree(self, root: Path, label: str, depth: int) -> None:
        for directory, subdirs, names in os.walk(root, followlinks=False):
            here = Path(directory)
            subdirs[:] = sorted(d for d in subdirs if d.lower() not in VOLUME_DIRS)
            for name in sorted(names) + [d for d in subdirs if (here / d).is_symlink()]:
                path = here / name
                relative = path.relative_to(root).as_posix()
                member = f"{label}{relative}"
                if path.is_symlink():
                    self.scan_name(relative, member)
                    self.scan_text(os.fsencode(os.readlink(path)), member)
                elif path.is_file():
                    self.scan_file(path, relative, member, depth)
                else:
                    self.report("unsafe-archive-entry", member)

    # ---- containers

    def open_container(self, path: Path, data: bytes, label: str, depth: int) -> None:
        unpack = self.pick_unpacker(path, data)
        if unpack is None:
            return
        if depth >= MAX_DEPTH:
            self.report("uninspectable", label)
            return
        with tempfile.TemporaryDirectory(prefix="perdeon-audit-") as temp:
            target = Path(temp)
            try:
                unpack(path, target, f"{label}!")
                self.scan_tree(target, f"{label}!", depth + 1)
            except (
                AuditError, OSError, EOFError, ValueError, RuntimeError, NotImplementedError,
                struct.error, zlib.error, lzma.LZMAError, tarfile.TarError, zipfile.BadZipFile,
                subprocess.SubprocessError,
            ):
                self.report("uninspectable", label)

    def pick_unpacker(self, path: Path, data: bytes):
        name = path.name.lower()
        if name.endswith(".dmg"):
            return self.unpack_dmg
        if data[:4] == b"\x7fELF" and data[8:10] == b"AI":
            return self.unpack_appimage
        if data[:4] in (b"PK\x03\x04", b"PK\x05\x06"):
            return self.unpack_zip
        if data[:8] == b"!<arch>\n" and name.endswith(".deb"):
            return self.unpack_deb
        if data[:4] == b"\xed\xab\xee\xdb":
            return self.unpack_rpm
        if data[:2] == b"\x1f\x8b" or data[:3] == b"BZh" or data[:6] == b"\xfd7zXZ\x00":
            return self.unpack_compressed
        if data[:4] == b"\x28\xb5\x2f\xfd":
            return self.unpack_compressed
        if data[257:262] == b"ustar":
            return self.unpack_tar
        if data[:6] == b"7z\xbc\xaf\x27\x1c" or data[:4] in (b"Rar!", b"MSCF"):
            return self.unpack_unknown
        return None

    def unpack_unknown(self, path: Path, target: Path, label: str) -> None:
        raise AuditError("no reader for this container format")

    def destination(self, target: Path, name: str, label: str) -> Path | None:
        """Safe extraction path for an archive member, or None after reporting an unsafe one."""
        self.members += 1
        if self.members > MAX_MEMBERS:
            raise AuditError("too many archive members")
        clean = name.replace("\\", "/")
        parts = [p for p in clean.split("/") if p not in ("", ".")]
        if clean.startswith("/") or ".." in parts or re.match(r"[A-Za-z]:", clean) or "\0" in clean:
            self.report("unsafe-archive-entry", f"{label}{'/'.join(parts)}")
            return None
        return target.joinpath(*parts) if parts else None

    def write_member(self, source, path: Path) -> None:
        path.parent.mkdir(parents=True, exist_ok=True)
        with open(path, "wb") as sink:
            while True:
                chunk = source.read(1 << 20)
                if not chunk:
                    return
                self.unpacked += len(chunk)
                if self.unpacked > MAX_TOTAL_BYTES:
                    raise AuditError("unpacked size limit exceeded")
                sink.write(chunk)

    def unpack_zip(self, path: Path, target: Path, label: str) -> None:
        with zipfile.ZipFile(path) as archive, open(path, "rb") as raw:
            self.scan_text(archive.comment, label)
            for info in archive.infolist():
                self.scan_text(info.comment, label)
                raw.seek(info.header_offset + 26)
                name_len, extra_len = struct.unpack("<HH", raw.read(4))
                raw.seek(name_len, os.SEEK_CUR)
                if zip_owner_leaks(info.extra) or zip_owner_leaks(raw.read(extra_len)):
                    self.report("archive-owner", label)
                out = self.destination(target, info.filename, label)
                if out is None:
                    continue
                mode = info.external_attr >> 16
                if stat.S_ISLNK(mode):
                    self.scan_text(archive.read(info), f"{label}{info.filename}")
                elif info.is_dir():
                    out.mkdir(parents=True, exist_ok=True)
                else:
                    with archive.open(info) as source:
                        self.write_member(source, out)

    def unpack_tar(self, path: Path, target: Path, label: str) -> None:
        with tarfile.open(path, "r:") as archive:
            for member in archive:
                named = {member.uname, member.gname} - {"", "root", "wheel"}
                if member.uid or member.gid or named:
                    self.report("archive-owner", label)
                if any("xattr" in key.lower() for key in member.pax_headers):
                    self.report("archive-xattr", label)
                out = self.destination(target, member.name, label)
                if out is None:
                    continue
                if member.isdir():
                    out.mkdir(parents=True, exist_ok=True)
                elif member.isfile():
                    self.write_member(archive.extractfile(member), out)
                elif member.issym() or member.islnk():
                    self.scan_text(member.linkname.encode("utf-8", "replace"), f"{label}{member.name}")
                else:
                    self.report("unsafe-archive-entry", f"{label}{member.name}")

    def unpack_compressed(self, path: Path, target: Path, label: str) -> None:
        with open(path, "rb") as handle:
            magic = handle.read(4)
        inner = target / (re.sub(r"\.(gz|tgz|xz|bz2|zst)$", "", path.name, flags=re.I) or "data")
        if magic == b"\x28\xb5\x2f\xfd":
            if not shutil.which("zstd"):
                raise AuditError("zstd is not installed")
            with subprocess.Popen(["zstd", "-dc", str(path)], stdout=subprocess.PIPE) as process:
                self.write_member(process.stdout, inner)
            if process.returncode:
                raise AuditError("zstd failed")
            return
        opener = gzip.open if magic[:2] == b"\x1f\x8b" else bz2.open if magic[:3] == b"BZh" else lzma.open
        with opener(path, "rb") as source:
            self.write_member(source, inner)

    def unpack_deb(self, path: Path, target: Path, label: str) -> None:
        with open(path, "rb") as handle:
            handle.seek(8)
            while True:
                header = handle.read(60)
                if not header:
                    return
                if len(header) != 60 or header[58:] != b"`\n":
                    raise AuditError("corrupt ar header")
                name = header[:16].decode("ascii").strip().rstrip("/")
                if header[28:34].strip() not in (b"", b"0") or header[34:40].strip() not in (b"", b"0"):
                    self.report("archive-owner", label)
                size = int(header[48:58])
                out = self.destination(target, name, label)
                if out is not None:
                    self.write_member(io.BytesIO(handle.read(size)), out)
                else:
                    handle.seek(size, os.SEEK_CUR)
                handle.seek(size % 2, os.SEEK_CUR)

    def unpack_rpm(self, path: Path, target: Path, label: str) -> None:
        data = path.read_bytes()
        # Lead, signature header (padded to 8 bytes), header, then a compressed cpio archive.
        offset = 96
        for padded in (True, False):
            if data[offset : offset + 4] != b"\x8e\xad\xe8\x01":
                raise AuditError("corrupt rpm header")
            entries, size = struct.unpack(">II", data[offset + 8 : offset + 16])
            offset += 16 + 16 * entries + size
            if padded:
                offset = (offset + 7) & ~7
        subprocess.run(
            ["cpio", "--extract", "--make-directories", "--no-absolute-filenames", "--quiet"],
            input=gzip.decompress(data[offset:]), cwd=target, check=True, stdout=subprocess.DEVNULL,
        )

    def unpack_appimage(self, path: Path, target: Path, label: str) -> None:
        if not shutil.which("unsquashfs"):
            raise AuditError("unsquashfs is not installed")
        with open(path, "rb") as handle:
            header = handle.read(64)
        offset = struct.unpack_from("<Q", header, 40)[0]
        entry_size, entries = struct.unpack_from("<HH", header, 58)
        offset += entry_size * entries
        subprocess.run(
            ["unsquashfs", "-q", "-n", "-no-xattrs", "-o", str(offset), "-d", str(target / "AppDir"), str(path)],
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )

    def unpack_dmg(self, path: Path, target: Path, label: str) -> None:
        if not shutil.which("hdiutil"):
            raise AuditError("disk images can only be opened on macOS")
        mount = target / "volume"
        mount.mkdir()
        subprocess.run(
            ["hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint", str(mount), str(path)],
            check=True, stdout=subprocess.DEVNULL,
        )
        try:
            self.scan_tree(mount, label, 1)
        finally:
            subprocess.run(["hdiutil", "detach", "-force", str(mount)], check=True, stdout=subprocess.DEVNULL)

    # ---- entry point

    def audit(self, path: Path) -> None:
        if path.is_dir():
            self.scan_tree(path, f"{path.name}/", 0)
        elif path.is_file():
            self.scan_file(path, path.name, path.name, 0)
        else:
            raise AuditError(f"no such file or directory: {path.name}")


def is_private_ipv4(match: re.Match[str]) -> bool:
    a, b, c, d = (int(part) for part in match.groups())
    if max(a, b, c, d) > 255:
        return False  # A four-part version number such as 10.0.26100.1.
    return a == 10 or (a, b) == (192, 168) or (a == 172 and 16 <= b <= 31) or (a == 100 and 64 <= b <= 127)


def has_foreign_email(text: str, binary: bool) -> bool:
    for match in EMAIL_TAIL.finditer(text):
        domain = match.group(1)
        if domain.lower() in ALLOWED_EMAIL_DOMAINS:
            continue
        if binary and not PLAUSIBLE_DOMAIN.fullmatch(domain):
            continue  # A versioned linker symbol, or neighbouring strings that run together.
        local = EMAIL_LOCAL.search(text, max(0, match.start() - 64), match.start())
        if local and (local.group(), domain) not in UPSTREAM_CONTACTS:
            return True
    return False


def zip_owner_leaks(extra: bytes) -> bool:
    """True when a zip extra field records a Unix uid/gid other than root."""
    pos = 0
    while pos + 4 <= len(extra):
        kind, size = struct.unpack_from("<HH", extra, pos)
        body = extra[pos + 4 : pos + 4 + size]
        pos += 4 + size
        if kind == 0x7875 and any(body[2 : 2 + body[1]] if len(body) > 1 else b""):
            return True
        if kind == 0x5855 and any(body[8:12]):
            return True
        if kind == 0x7855 and any(body[:4]):
            return True
    return False


# ------------------------------------------------------------------------------------ self-test

def self_test() -> int:
    """Plant one violation per category and prove that each is found, and only then."""
    planted_user = "zebra" + "keeper"
    planted_host = "quokka" + "-desk"
    planted_term = "Çiğdem" + " Örnek Kurumu"
    secret = "gh" + "p_" + "A1b2" * 9
    mail = "someone" + "@" + "corp-mail.net"
    address = ".".join(["192", "168", "7", "31"])
    noise = bytes(range(256)) * 4
    icon = (REPO_ROOT / "contrib" / "ekran-modu-simgesi.png").read_bytes()
    foreign_png = make_png()
    tagged_png = make_png(b"Author\0nobody")
    jpeg = make_jpeg(b"\xff\xe0\x00\x10JFIF\0\1\1\0\0\1\0\1\0\0")
    exif_jpeg = make_jpeg(b"\xff\xe1\x00\x0eExif\0\0MM\0*\0\0")
    split_scan = jpeg[:-2] + b"\xff\x07compressed" + jpeg[-2:]
    progressive = jpeg[:-2] + b"\xff\x00\xff\xd0" + jpeg[jpeg.index(b"\xff\xda"):]
    rejected = b"a previously shipped private file"

    def new_auditor() -> Auditor:
        return Auditor(
            [planted_user, planted_host],
            [re.compile(planted_term, re.IGNORECASE)],
            {hashlib.sha256(rejected).hexdigest()},
        )

    def binary(text: str, encoding: str = "utf-8") -> bytes:
        return noise + b"\0" + text.encode(encoding) + b"\0\0" + noise

    clean = {
        "kit/bin/perdeon": binary("/cargo/registry/src/x/lib.rs /home/user/x 10.0.26100.1") + icon + noise,
        "kit/icon.png": icon,
        "kit/BENI-OKU.txt": "Ekran düzeni 192.0.2.1 noreply@github.com\n".encode(),
        "kit/config.example.toml": b"schema_version = 2\n",
        "kit/incomplete.bin": noise + split_scan + noise,
        "kit/Helpers/ffplay": b"\xca\xfe\xba\xbe\0" + FFPLAY_ARM64_CODE,
    }
    # (expected category, member name, content)
    files = [
        ("home-path", "a.bin", binary("/home/" + planted_user[:5] + "/.x")),
        ("home-path", "a.bin", binary("/Users/" + "someoneelse/Desktop")),
        ("home-path", "a.bin", binary("C:\\Users\\" + "runneradmin\\x", "utf-16-le")),
        ("build-path", "a.bin", binary("/opt/x/.cargo/registry/src/y.rs")),
        ("build-path", "a.bin", binary("D:\\a\\repo\\repo\\src\\main.rs")),
        ("build-path", "a.bin", binary("E:\\work\\target\\release\\perdeon.pdb")),
        ("build-identity", "a.txt", f"built by {planted_user}".encode()),
        ("build-identity", "a.bin", binary(planted_host.upper(), "utf-16-le")),
        ("email", "a.txt", mail.encode()),
        ("email", "ffmpeg", b"unrelated" + b"@ffmpeg.org"),
        ("email", "player.zip", make_zip({"Helpers/ffplay": b"\xca\xfe\xba\xbe\0" + FFPLAY_ARM64_CODE + b"\0" + mail.encode()})),
        ("email", "altered.zip", make_zip({"Helpers/ffplay": b"\xca\xfe\xba\xbe\0" + FFPLAY_ARM64_CODE[:-1]})),
        ("upstream-source-mismatch", "ffmpeg-9.1.tar.xz", noise),
        ("email", "a.bin", binary(mail, "utf-16-be")),
        ("private-ip", "a.txt", address.encode()),
        ("private-ip", "a.bin", binary(address, "utf-16-le")),
        ("secret:github-token", "a.bin", binary(secret)),
        ("denylist", "a.txt", planted_term.encode()),
        ("denylist", "a.bin", binary(planted_term, "utf-16-le")),
        ("denylist", f"{planted_term}.txt", b"harmless"),
        ("denylisted-file", "a.dat", rejected),
        ("image-not-allowlisted", "a.png", foreign_png),
        ("image-not-allowlisted", "a.dat", foreign_png),
        ("image-not-allowlisted", "a.bin", noise + foreign_png + noise),
        ("image-not-allowlisted", "a.bin", noise + jpeg + noise),
        ("image-not-allowlisted", "a.bin", noise + progressive + noise),
        ("image-metadata", "a.bin", split_scan + exif_jpeg),
        ("image-not-allowlisted", "a.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
        ("image-metadata", "a.png", tagged_png),
        ("image-metadata", "a.jpg", exif_jpeg),
        ("forbidden-file", "config.toml", b"x = 1\n"),
        ("forbidden-file", "state.json", b"{}"),
        ("forbidden-file", "daemon.log", b"started"),
        ("forbidden-file", ".DS_Store", b"\0"),
        ("forbidden-file", "__MACOSX/a", b"\0"),
        ("test-report", "raporlar/1.txt", b"ok"),
        ("uninspectable", "a.7z", b"7z\xbc\xaf\x27\x1c" + noise),
        ("uninspectable", "a.zip", b"PK\x03\x04" + noise),
    ]
    archives = [
        ("archive-owner", "o.tar.gz", make_tar({"a": b"x"}, uid=1000)),
        ("archive-owner", "o.tar.gz", make_tar({"a": b"x"}, uname="someone")),
        ("archive-owner", "o.deb", make_deb({"a": b"x"}, uid=1000)),
        ("archive-owner", "o.zip", make_zip({"a": b"x"}, extra=b"ux\x0b\x00\x01\x04\xe8\x03\0\0\x04\xe8\x03\0\0")),
        ("email", "o.zip", make_zip({"a": b"x"}, comment=mail.encode())),
        ("email", "o.tar.gz", with_gzip_extra(make_tar({"a": b"x"}), f"\0packed by {mail}\0".encode())),
        ("unsafe-archive-entry", "o.zip", make_zip({"../../evil": b"x"})),
        ("unsafe-archive-entry", "o.tar.gz", make_tar({"/etc/evil": b"x"})),
    ]

    failures, captured = [], []
    with tempfile.TemporaryDirectory(prefix="perdeon-audit-selftest-") as temp:
        def run(name: str, payload: bytes) -> set[tuple[str, str]]:
            path = Path(temp) / name
            path.write_bytes(payload)
            auditor = new_auditor()
            auditor.audit(path)
            captured.extend(label for _, label in auditor.findings)
            return auditor.findings

        for name, payload in (
            ("clean.zip", make_zip(clean)),
            ("clean.tar.gz", make_tar(clean)),
            ("clean.deb", make_deb(clean)),
            ("nested.zip", make_zip({"inner.tar.gz": make_tar(clean)})),
            # What compressed data looks like now and then.
            ("chance.tar.gz", with_gzip_extra(make_tar(clean), b"\x01" + b"q7" + b"@" + b"zx-yw.net\x02")),
        ):
            found = run(name, payload)
            if found:
                failures.append(f"clean bundle {name} reported {sorted(c for c, _ in found)}")

        for category, member, content in files:
            # Wrapped twice so that recursion is exercised for every category.
            payload = make_zip({"payload.tar.gz": make_tar({member: content})})
            if category not in {c for c, _ in run("planted.zip", payload)}:
                failures.append(f"{category} was not detected in a planted {Path(member).suffix or 'file'}")
        for category, name, payload in archives:
            if category not in {c for c, _ in run(name, payload)}:
                failures.append(f"{category} was not detected in {name}")
        if (Path(temp).parent / "evil").exists():
            failures.append("a planted path traversal escaped the temporary directory")

    for value in (planted_user, planted_host, planted_term, secret, mail, address):
        if any(value.lower() in label.lower() for label in captured):
            failures.append("a planted sensitive value was printed")

    for failure in failures:
        print(f"SELF-TEST FAIL: {failure}")
    if failures:
        return 1
    print(f"Bundle audit self-test PASSED ({len(files) + len(archives)} planted violations detected, 5 clean bundles).")
    return 0


def make_png(text: bytes = b"") -> bytes:
    def chunk(kind: bytes, body: bytes) -> bytes:
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    header = struct.pack(">IIBBBBB", 1, 1, 8, 0, 0, 0, 0)
    extra = chunk(b"tEXt", text) if text else b""
    return PNG_SIGNATURE + chunk(b"IHDR", header) + extra + chunk(b"IDAT", zlib.compress(b"\0\0")) + chunk(b"IEND", b"")


def make_jpeg(segment: bytes) -> bytes:
    frame = b"\xff\xc0\x00\x0b\x08\x00\x01\x00\x01\x01\x01\x11\x00"
    scan = b"\xff\xda\x00\x08\x01\x01\x00\x00\x3f\x00\x12\x34"
    return b"\xff\xd8" + segment + frame + scan + b"\xff\xd9"


def make_zip(files: dict[str, bytes], extra: bytes = b"", comment: bytes = b"") -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.comment = comment
        for name, content in files.items():
            info = zipfile.ZipInfo(name)
            info.extra = extra
            archive.writestr(info, content)
    return buffer.getvalue()


def make_tar(files: dict[str, bytes], uid: int = 0, uname: str = "") -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        for name, content in files.items():
            info = tarfile.TarInfo(name)
            info.size, info.uid, info.uname = len(content), uid, uname
            archive.addfile(info, io.BytesIO(content))
    return buffer.getvalue()


def with_gzip_extra(packed: bytes, extra: bytes) -> bytes:
    """Puts bytes into the header of a gzip file that nobody sees after unpacking it."""
    return packed[:3] + b"\x04" + packed[4:10] + struct.pack("<H", len(extra)) + extra + packed[10:]


def make_deb(files: dict[str, bytes], uid: int = 0) -> bytes:
    members = {
        "debian-binary": b"2.0\n",
        "control.tar.gz": make_tar({"./control": b"Package: demo\n"}),
        "data.tar.gz": make_tar(files, uid=uid),
    }
    out = b"!<arch>\n"
    for name, content in members.items():
        out += f"{name:<16}{0:<12}{0:<6}{0:<6}{100644:<8}{len(content):<10}`\n".encode()
        out += content + b"\n" * (len(content) % 2)
    return out


# ---------------------------------------------------------------------------------------- main

def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(
        description="Audit distributable Perdeon bundles for private or unexpected content.",
        epilog="Exit codes: 0 clean, 1 findings, 2 usage error.",
    )
    parser.add_argument("paths", nargs="*", type=Path, metavar="PATH")
    parser.add_argument("--denylist", action="append", default=[], type=Path, metavar="FILE",
                        help="local file with one regex or sha256:<hex> per line (never commit it)")
    parser.add_argument("--self-test", action="store_true", help="prove that every category is detected")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if not args.paths:
        parser.error("give at least one bundle, or --self-test")

    denylists = list(args.denylist)
    local = REPO_ROOT / ".privacy-denylist.local"
    if local.is_file():
        denylists.append(local)
    patterns: list[re.Pattern[str]] = []
    hashes: set[str] = set()
    try:
        for path in denylists:
            more_patterns, more_hashes = load_denylist(path)
            patterns += more_patterns
            hashes |= more_hashes
        auditor = Auditor(machine_identity(), patterns, hashes)
        for path in args.paths:
            auditor.audit(path)
    except (AuditError, OSError) as error:
        print(f"audit-bundle: {error}", file=sys.stderr)
        return 2

    for category, label in sorted(auditor.findings):
        print(f"FAIL [{category}] {label}")
    if auditor.findings:
        print(f"Bundle audit FAILED: {len(auditor.findings)} finding(s) in {auditor.files} file(s).")
        return 1
    print(
        f"Bundle audit PASSED: {auditor.files} file(s) inspected, "
        f"{len(patterns)} denylist pattern(s), {len(hashes)} rejected hash(es)."
    )
    return 0


if __name__ == "__main__":
    # Member names can hold characters that a legacy Windows console code page cannot encode.
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main(sys.argv[1:]))
