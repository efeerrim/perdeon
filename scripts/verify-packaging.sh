#!/usr/bin/env bash
# Verify packaging scripts, manifests, version alignment, license inclusion, test-kit assembly, the
# bundle audit, and Linux .deb/AppDir staging. Builds nothing with cargo and leaves dist/ untouched.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

CARGO_VER="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml","rb"))["package"]["version"])')"
echo "Checking packaging alignment against Cargo.toml version ${CARGO_VER}..."

# 1. Script syntax checks: shell everywhere, PowerShell where pwsh exists (it does on CI runners)
for sh_file in \
    packaging/lib/*.sh packaging/linux/*.sh packaging/aur/PKGBUILD packaging/repo/*.sh packaging/macos/*.sh \
    packaging/rc/*.sh packaging/rc/linux/*.sh packaging/rc/linux/*.sh.in \
    packaging/rc/macos/*.command packaging/rc/macos/*.command.in \
    packaging/media/*.sh packaging/sign-updates.sh scripts/privacy-scan.sh; do
    bash -n "$sh_file"
    echo "  [OK] bash -n $sh_file"
done
if command -v pwsh >/dev/null 2>&1; then
    for ps_file in packaging/lib/*.ps1 packaging/rc/*.ps1 packaging/windows/*.ps1; do
        # shellcheck disable=SC2016 # PowerShell variables, not shell ones
        PS_FILE="$ps_file" pwsh -NoProfile -NonInteractive -Command '
            $errors = $null
            $path = (Resolve-Path $env:PS_FILE).Path
            [void][Management.Automation.Language.Parser]::ParseFile($path, [ref]$null, [ref]$errors)
            $errors | ForEach-Object { Write-Host $_.ToString() }
            exit [int]($errors.Count -gt 0)'
        echo "  [OK] PowerShell syntax $ps_file"
    done
else
    echo "  [SKIP] PowerShell syntax (pwsh is not installed)"
fi

# 2. Spec, PKGBUILD, Inno Setup, Info.plist, and Homebrew version & license notice checks
source packaging/lib/release-env.sh
[[ "$(perdeon_macos_build_number 0.4.0-beta.1)" == 400.1.1 ]]
[[ "$(perdeon_macos_build_number 0.4.0-rc.2)" == 400.2.2 ]]
[[ "$(perdeon_macos_build_number 0.4.0)" == 400.3.0 ]]
[[ "$(perdeon_macos_build_number 0.4.1-beta.1)" == 401.1.1 ]]
python3 - "$CARGO_VER" "$(perdeon_macos_build_number "$CARGO_VER")" <<'PY'
import pathlib, re, sys, plistlib

# The build and its metadata advance first. Recipes/download links stay on real assets
# until packaging/update-manifests.py receives the new release checksums.
build = sys.argv[1]
rpm_ver = build.replace("-", "~", 1)
ver = re.search(r'^  version "([0-9]+\.[0-9]+\.[0-9]+(?:-[\w.]+)?)"$',
                pathlib.Path("Casks/perdeon.rb").read_text(), re.M).group(1)
if ver != build:
    assert "-" in build, "A final build must point to its published assets"
    print(f"  [INFO] Building {build}, published downloads use {ver}")
arch_ver = ver.replace("-", "", 1)
checks = [
    ("packaging/linux/perdeon.spec", [
        f"Version:        {rpm_ver}",
        f"%global tag {build}",
        "License:        GPL-3.0-or-later",
        "%license LICENSE THIRD_PARTY_LICENSES.md",
        "%prep", "%build", "%install", "%files",
    ]),
    ("packaging/aur/PKGBUILD", [
        f"pkgver={arch_ver}\n",
        f"_tag={ver}\n",
        "LICENSE",
        "THIRD_PARTY_LICENSES.md",
    ]),
    ("packaging/windows/perdeon.iss", [
        f'#define MyAppVersion "{build}"',
        "CloseApplications=no", "RestartApplications=no", "PerdeonManaged",
        "perdeon.exe",
        "perdeonw.exe",
        "LICENSE",
        "THIRD_PARTY_LICENSES.md",
    ]),
    ("packaging/windows/build-portable.ps1", [
        "perdeon.exe",
        "perdeonw.exe",
        "LICENSE",
        "THIRD_PARTY_LICENSES.md",
    ]),
    ("packaging/aur/.SRCINFO", [f"pkgver = {arch_ver}\n", f"/v{ver}/perdeon-{ver}-source.tar.gz\n"]),
    ("Casks/perdeon.rb", [f'version "{ver}"']),
    ("packaging/winget/Perdeon.Perdeon.yaml", [f"PackageVersion: {ver}\n"]),
    ("packaging/winget/Perdeon.Perdeon.installer.yaml", [f"PackageVersion: {ver}\n", f"/v{ver}/Perdeon-{ver}-windows-x64-setup.exe\n"]),
    ("packaging/winget/Perdeon.Perdeon.locale.en-US.yaml", [f"PackageVersion: {ver}\n"]),
    ("packaging/winget/Perdeon.Perdeon.locale.tr-TR.yaml", [f"PackageVersion: {ver}\n"]),
    ("contrib/io.github.efeerrim.perdeon.metainfo.xml", [f'version="{rpm_ver}"']),
]

for rel, needles in checks:
    text = pathlib.Path(rel).read_text(encoding="utf-8")
    for n in needles:
        assert n in text, f"Missing expected token `{n}` in {rel}"
    print(f"  [OK] {rel} metadata & license notices")

# The README files link to the packages of this version, and to files that exist
import re
packages = {
    f"perdeon_{ver}_amd64.deb", f"perdeon-{ver}-1.x86_64.rpm", f"perdeon-{ver}-linux-x86_64.tar.gz",
    f"Perdeon-{ver}-windows-x64-setup.exe", f"Perdeon-{ver}-windows-x64-portable.zip", f"Perdeon-{ver}-macos-universal.dmg",
}
for rel in ("README.md", "README.tr.md"):
    text = pathlib.Path(rel).read_text(encoding="utf-8")
    links = re.findall(r'(?:\]\(|href="|src="|srcset=")([^)"]+)', text)
    linked = {link.split("/releases/download/")[1] for link in links if "/releases/download/" in link}
    assert linked == {f"v{ver}/{name}" for name in packages}, f"{rel}: wrong download links: {linked}"
    for link in links:
        if not link.startswith(("https://", "#")):
            assert pathlib.Path(link.split("#")[0]).is_file(), f"{rel}: {link} does not exist"
    print(f"  [OK] {rel} download links and files")

# Validate macOS XML plists cleanly
for pl in ["packaging/macos/Info.plist", "packaging/macos/io.perdeon.agent.plist"]:
    with open(pl, "rb") as f:
        data = plistlib.load(f)
    assert isinstance(data, dict) and data, f"Empty/invalid plist: {pl}"
    print(f"  [OK] {pl} valid XML plist")

# The app icon that Info.plist names, up to 1024 pixels
info = plistlib.loads(pathlib.Path("packaging/macos/Info.plist").read_bytes())
assert info["CFBundleShortVersionString"] == build.split("-")[0]
assert re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", info["CFBundleVersion"])
assert info["CFBundleVersion"] == sys.argv[2]
icon = pathlib.Path("packaging/macos", info["CFBundleIconFile"] + ".icns")
data = icon.read_bytes()
assert data[:4] == b"icns" and b"ic10" in data, f"{icon} is not a complete icon"
assert icon.name in pathlib.Path("packaging/macos/make-app.sh").read_text(), "make-app.sh leaves the icon out"
print(f"  [OK] {icon} app icon")

# Validate optional GNOME Shell extension metadata
import json
ext_meta = json.loads(
    pathlib.Path("contrib/gnome-shell-extension/perdeon-curtain@perdeon.dev/metadata.json").read_text()
)
assert ext_meta["uuid"] == "perdeon-curtain@perdeon.dev"
assert "45" in ext_meta["shell-version"]
print("  [OK] GNOME Shell extension metadata.json")

# packaging/update-manifests.py writes the checksums of the finished packages. All zeros or SKIP mean
# that this step is still missing.
for rel in ("packaging/aur/PKGBUILD", "Casks/perdeon.rb", "packaging/winget/Perdeon.Perdeon.installer.yaml"):
    text = pathlib.Path(rel).read_text(encoding="utf-8")
    found = re.findall(r"\b[0-9a-fA-F]{64}\b", text)
    assert len(found) == 1 and set(found[0]) != {"0"}, f"{rel} has no checksum of a finished package"
    print(f"  [OK] {rel} names one finished package")
PY

# 3. Bundle audit self-test, then every test kit assembled around stub programs. This proves the
# launchers, manifest, line endings and archive hygiene; real binaries are checked by the kit builds.
python3 scripts/audit-bundle.py --self-test
STUBS="$WORK/stubs"
mkdir -p "$STUBS/Perdeon.app/Contents/MacOS"
for program in perdeon perdeon-qa perdeon.exe perdeonw.exe perdeon-qa.exe Perdeon.app/Contents/MacOS/perdeon; do
    printf '#!/bin/sh\nexit 0\n' > "$STUBS/$program"
    chmod +x "$STUBS/$program"
done
cp packaging/macos/Info.plist "$STUBS/Perdeon.app/Contents/Info.plist"
for platform in windows-x64 macos-arm64 macos-x86_64 linux-x86_64; do
    python3 packaging/rc/kit.py assemble --platform "$platform" --target stub --bin-dir "$STUBS" \
        --app "$STUBS/Perdeon.app" --out "$WORK/kits" >/dev/null
    echo "  [OK] $platform test kit assembly"
done
python3 scripts/audit-bundle.py "$WORK/kits"

# 4. Verify real .deb build and AppDir staging when release binary exists
BIN_PATH="${1:-target/release/perdeon}"
if [[ -x "$BIN_PATH" ]] && command -v dpkg-deb >/dev/null 2>&1; then
    export PERDEON_DIST_DIR="$WORK/dist"
    ./packaging/linux/build-deb.sh "$CARGO_VER" amd64 "$BIN_PATH"
    dpkg-deb --info "$PERDEON_DIST_DIR/perdeon_${CARGO_VER}_amd64.deb" >/dev/null
    dpkg-deb -f "$PERDEON_DIST_DIR/perdeon_${CARGO_VER}_amd64.deb" Depends | grep -qw ffmpeg
    CONTENTS="$(dpkg-deb --contents "$PERDEON_DIST_DIR/perdeon_${CARGO_VER}_amd64.deb")"
    for required in usr/bin/perdeon usr/lib/systemd/user/perdeon.service doc/perdeon/copyright THIRD_PARTY_LICENSES.md; do
        grep -q "$required" <<<"$CONTENTS" || { echo "Missing $required in .deb!" >&2; exit 1; }
    done
    (cd "$PERDEON_DIST_DIR" && sha256sum -c "perdeon_${CARGO_VER}_amd64.deb.sha256")
    echo "  [OK] .deb build, contents, and SHA-256 verified"

    # This check only stages files. Release builds compile and run the actual helpers.
    if [[ -z "${PERDEON_MEDIA_DIR:-}" ]]; then
        export PERDEON_MEDIA_DIR="$WORK/media"
        mkdir -p "$PERDEON_MEDIA_DIR"
        touch "$PERDEON_MEDIA_DIR"/{ffmpeg,ffprobe,ffplay,NOTICE.txt,FFmpeg-LGPL.txt,SDL2-LICENSE.txt}
    fi
    ./packaging/linux/build-appimage.sh "$CARGO_VER" x86_64 "$BIN_PATH"
    for tool in ffmpeg ffprobe ffplay; do
        test -x "$PERDEON_DIST_DIR/Perdeon.AppDir/usr/bin/media/$tool"
    done
    test -x "$PERDEON_DIST_DIR/Perdeon.AppDir/AppRun"
    test -x "$PERDEON_DIST_DIR/Perdeon.AppDir/usr/bin/perdeon"
    test -f "$PERDEON_DIST_DIR/Perdeon.AppDir/usr/share/doc/perdeon/LICENSE"
    test -f "$PERDEON_DIST_DIR/Perdeon.AppDir/usr/share/doc/perdeon/THIRD_PARTY_LICENSES.md"
    echo "  [OK] AppImage AppDir staging verified"
fi

echo "All packaging checks PASSED."
