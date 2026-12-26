#!/usr/bin/env python3
"""Check that a Windows executable starts on a clean Windows 10/11.

    check-pe.py FILE.exe...

Requires an x64 image, no imports from redistributable runtimes that a clean Windows lacks, and the
right subsystem: perdeonw.exe must be windowed (no console flash at sign-in), everything else must
be a console program. The programs people start need an icon. Python 3.9+, standard library only.
"""

from __future__ import annotations

import re
import struct
import sys
from pathlib import Path

MACHINE_AMD64 = 0x8664
SUBSYSTEMS = {2: "windowed", 3: "console"}
REDISTRIBUTABLE = re.compile(
    r"^(?:vcruntime|msvcp|msvcr\d|concrt|vcomp|mfc|vccorlib|libgcc|libstdc\+\+|libwinpthread)", re.IGNORECASE
)
IMPORT_DIRECTORY, RESOURCE_DIRECTORY, DELAY_IMPORT_DIRECTORY = 1, 2, 13
GROUP_ICON = 14
# What people see in the Start menu and in Explorer. The test tools need no icon.
WITH_ICON = {"perdeon", "perdeonw"}


def read_pe(data: bytes) -> tuple[int, int, list[str], bool]:
    """(machine, subsystem, imported DLL names, has an icon) of a PE32+ image."""
    if data[:2] != b"MZ":
        raise ValueError("not a Windows executable")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe : pe + 4] != b"PE\0\0":
        raise ValueError("no PE header")
    machine, section_count = struct.unpack_from("<HH", data, pe + 4)
    optional_size = struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        raise ValueError("not a 64-bit image")
    subsystem = struct.unpack_from("<H", data, optional + 68)[0]
    directory_count = struct.unpack_from("<I", data, optional + 108)[0]

    sections = []
    for index in range(section_count):
        base = optional + optional_size + 40 * index
        sections.append(struct.unpack_from("<IIII", data, base + 8))

    def offset(rva: int) -> int:
        for virtual_size, address, raw_size, raw in sections:
            if address <= rva < address + max(virtual_size, raw_size):
                return raw + rva - address
        raise ValueError("address outside every section")

    names = []
    # (directory, descriptor size, offset of the name field)
    for directory, step, field in ((IMPORT_DIRECTORY, 20, 12), (DELAY_IMPORT_DIRECTORY, 32, 4)):
        if directory >= directory_count:
            continue
        rva = struct.unpack_from("<I", data, optional + 112 + 8 * directory)[0]
        if not rva:
            continue
        entry = offset(rva)
        while name_rva := struct.unpack_from("<I", data, entry + field)[0]:
            start = offset(name_rva)
            names.append(data[start : data.index(b"\0", start)].decode("ascii"))
            entry += step

    has_icon = False
    if RESOURCE_DIRECTORY < directory_count:
        rva = struct.unpack_from("<I", data, optional + 112 + 8 * RESOURCE_DIRECTORY)[0]
        if rva:
            root = offset(rva)
            named, numbered = struct.unpack_from("<HH", data, root + 12)
            kinds = [struct.unpack_from("<I", data, root + 16 + 8 * i)[0] for i in range(named + numbered)]
            has_icon = GROUP_ICON in kinds
    return machine, subsystem, names, has_icon


def check(path: Path) -> list[str]:
    try:
        machine, subsystem, imports, has_icon = read_pe(path.read_bytes())
    except (OSError, ValueError, struct.error) as error:
        return [str(error)]
    problems = []
    if machine != MACHINE_AMD64:
        problems.append(f"machine type {machine:#06x} is not x64")
    expected = "windowed" if path.stem.lower() == "perdeonw" else "console"
    if SUBSYSTEMS.get(subsystem) != expected:
        problems.append(f"subsystem {subsystem} is not {expected}")
    missing = [name for name in imports if REDISTRIBUTABLE.match(name)]
    if missing:
        problems.append(f"needs a redistributable runtime: {', '.join(missing)}")
    if path.stem.lower() in WITH_ICON and not has_icon:
        problems.append("has no icon")
    if not problems:
        print(f"PE ok: {path.name}, x64 {expected}, {len(imports)} system DLLs")
    return problems


def main(paths: list[str]) -> int:
    if not paths:
        print("Usage: check-pe.py FILE.exe...", file=sys.stderr)
        return 2
    failed = False
    for path in map(Path, paths):
        for problem in check(path):
            failed = True
            print(f"PE check failed: {path.name}: {problem}", file=sys.stderr)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
