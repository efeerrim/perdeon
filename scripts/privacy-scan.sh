#!/usr/bin/env bash
# Perdeon privacy, PII, and secret hygiene scanner for repository files, tracked or about to be
# (untracked and not ignored), and optionally Git commit history via `--history`.
#
# Exits non-zero if any secret tokens, personal home paths, private network IPs,
# personal emails, image metadata, images that are not on the allowlist, or optional local denylist
# patterns are found. Secret patterns and the image allowlist are shared with audit-bundle.py, which
# checks finished packages.
# Optional local denylist (never committed; ignored by .gitignore):
#   - file: .privacy-denylist.local (one regex per line; `#` comments ignored)
#   - env:  PRIVACY_DENYLIST_REGEX
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
cd "$ROOT"

exec python3 - "$ROOT" "$@" <<'PY'
import hashlib
import importlib.util
import os
import re
import subprocess
import sys
from pathlib import Path

root = Path(sys.argv[1])
args = set(sys.argv[2:])
scan_history = "--history" in args

SKIP_FILES = {
    "Cargo.lock",
    "THIRD_PARTY_LICENSES.md",
    "scripts/privacy-scan.sh",
}

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("audit_bundle", root / "scripts/audit-bundle.py")
audit_bundle = importlib.util.module_from_spec(spec)
sys.modules["audit_bundle"] = audit_bundle
spec.loader.exec_module(audit_bundle)
SECRET_PATTERNS = audit_bundle.SECRET_PATTERNS
ALLOWED_EMAIL_DOMAINS = audit_bundle.ALLOWED_EMAIL_DOMAINS

# Placeholder accounts; "firstn" is the 8.3 short form FIRSTN~1 used in test data.
ALLOWED_HOME_USERS = {
    "user", "alice", "bob", "runner", "example", "demo", "username", "youruser", "myuser", "you",
    "tester", "firstn",
}
LINUX_HOME_RE = re.compile(r"/home/([A-Za-z0-9_.-]+)")
MACOS_HOME_RE = re.compile(r"/Users/([A-Za-z0-9_.-]+)")
WINDOWS_HOME_RE = re.compile(r"[A-Za-z]:\\Users\\([A-Za-z0-9_.-]+)")

PRIVATE_IPV4_RE = re.compile(
    r"\b("
    r"192\.168\.\d{1,3}\.\d{1,3}|"
    r"10\.\d{1,3}\.\d{1,3}\.\d{1,3}|"
    r"172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3}|"
    r"100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.\d{1,3}\.\d{1,3}"
    r")\b"
)
PRIVATE_IPV6_RE = re.compile(r"\b(?:fd[0-9a-fA-F]{2}|fe80):[0-9a-fA-F:]{2,}\b")

EMAIL_RE = re.compile(r"\b[A-Za-z0-9._%+-]+@([A-Za-z0-9.-]+\.[A-Za-z]{2,})\b")
extra_patterns = []
denylist_file = root / ".privacy-denylist.local"
if denylist_file.is_file():
    for raw in denylist_file.read_text(encoding="utf-8", errors="replace").splitlines():
        line = raw.strip()
        if line and not line.startswith(("#", "sha256:")):
            extra_patterns.append(("local-denylist", re.compile(line, re.IGNORECASE)))
env_rx = os.environ.get("PRIVACY_DENYLIST_REGEX", "").strip()
if env_rx:
    extra_patterns.append(("env-denylist", re.compile(env_rx, re.IGNORECASE)))


# Pictures of the README files, each one looked at before its checksum was added. They are in no package.
README_IMAGES = {
    line.split()[0] for line in (root / "docs/images/REVIEWED.sha256").read_text(encoding="utf-8").splitlines()
}


def check_image(path: Path) -> list[str]:
    data = path.read_bytes()
    findings = []
    digest = hashlib.sha256(data).hexdigest()
    if digest not in audit_bundle.ALLOWED_IMAGES and digest not in README_IMAGES:
        findings.append("image-not-allowlisted")
    if any(metadata for _, _, metadata in audit_bundle.carve_images(data)):
        findings.append("image-metadata")
    return findings


def scan_text(label: str, text: str) -> list[str]:
    hits = []
    for lineno, line in enumerate(text.splitlines(), 1):
        for tag, rx in SECRET_PATTERNS:
            if rx.search(line):
                hits.append(f"FAIL [{tag}]: {label}:{lineno}")
        for tag, rx in extra_patterns:
            if rx.search(line):
                hits.append(f"FAIL [{tag}]: {label}:{lineno}")
        for rx_name, rx in (
            ("linux-home-path", LINUX_HOME_RE),
            ("macos-home-path", MACOS_HOME_RE),
            ("windows-home-path", WINDOWS_HOME_RE),
        ):
            for m in rx.finditer(line):
                user = m.group(1)
                if user.lower() not in ALLOWED_HOME_USERS:
                    hits.append(f"FAIL [{rx_name}]: {label}:{lineno}")
        if PRIVATE_IPV4_RE.search(line):
            hits.append(f"FAIL [private-ipv4]: {label}:{lineno}")
        if PRIVATE_IPV6_RE.search(line):
            hits.append(f"FAIL [private-ipv6]: {label}:{lineno}")
        for m in EMAIL_RE.finditer(line):
            domain = m.group(1).lower()
            if domain not in ALLOWED_EMAIL_DOMAINS:
                hits.append(f"FAIL [email-address]: {label}:{lineno}")
    return hits


failures: list[str] = []
listed = subprocess.check_output(
    ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
).split(b"\x00")
for raw_path in listed:
    if not raw_path:
        continue
    rel = raw_path.decode("utf-8", errors="replace")
    if rel in SKIP_FILES:
        continue
    full = root / rel
    if not full.is_file():
        continue
    low = rel.lower()
    if low.endswith(audit_bundle.IMAGE_SUFFIXES):
        for tag in check_image(full):
            failures.append(f"FAIL [{tag}]: {rel}")
        continue
    if low.endswith((".ttf", ".otf")):
        continue
    try:
        text = full.read_text(encoding="utf-8")
    except UnicodeDecodeError:
        continue
    failures.extend(scan_text(rel, text))

if scan_history:
    revs = subprocess.check_output(["git", "rev-list", "--all"]).decode().splitlines()
    for rev in revs:
        msg = subprocess.check_output(["git", "show", "-s", "--format=%B", rev]).decode("utf-8", errors="replace")
        failures.extend(scan_text(f"commit:{rev[:8]}", msg))

if failures:
    for f in failures:
        print(f)
    print(f"Privacy scan FAILED ({len(failures)} finding(s)). Remove sensitive references before committing or releasing.")
    sys.exit(1)

print("Privacy scan PASSED (0 findings across repository files and image metadata).")
PY
