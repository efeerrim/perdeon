#!/usr/bin/env python3
"""Write the version and the checksums of a release into the Homebrew, WinGet and AUR recipes, and the version
into the download links and file names of the README files and the installation guides.

    packaging/update-manifests.py VERSION SHA256SUMS.txt

SHA256SUMS.txt is the file of the release. Nothing is guessed: a missing package is an error.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def replace(path: str, *rules: tuple[str, str]) -> None:
    file = ROOT / path
    text = file.read_text(encoding="utf-8")
    for pattern, value in rules:
        text, count = re.subn(pattern, lambda m: m.group(1) + value, text, flags=re.M)
        if not count:
            sys.exit(f"{path}: nothing matches {pattern}")
    file.write_text(text, encoding="utf-8")
    print(f"updated {path}")


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    version = sys.argv[1]
    if not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?", version):
        sys.exit(f"not a version: {version}")
    sums = {}
    for line in Path(sys.argv[2]).read_text(encoding="utf-8").splitlines():
        digest, name = line.split(maxsplit=1)
        sums[name.lstrip("*")] = digest

    def digest(name: str) -> str:
        if not re.fullmatch(r"[0-9a-f]{64}", sums.get(name, "")):
            sys.exit(f"{sys.argv[2]} has no checksum for {name}")
        return sums[name]

    dmg = digest(f"Perdeon-{version}-macos-universal.dmg")
    setup = digest(f"Perdeon-{version}-windows-x64-setup.exe")
    source = digest(f"perdeon-{version}-source.tar.gz")
    download = f"https://github.com/efeerrim/perdeon/releases/download/v{version}"

    replace("Casks/perdeon.rb", (r'^(  version ).*', f'"{version}"'), (r'^(  sha256 ).*', f'"{dmg}"'))
    for name in ("", ".installer", ".locale.en-US", ".locale.tr-TR"):
        replace(f"packaging/winget/Perdeon.Perdeon{name}.yaml", (r"^(PackageVersion: ).*", version))
    replace(
        "packaging/winget/Perdeon.Perdeon.installer.yaml",
        (r"^(  InstallerUrl: ).*", f"{download}/Perdeon-{version}-windows-x64-setup.exe"),
        (r"^(  InstallerSha256: ).*", setup.upper()),
    )
    replace(
        "packaging/winget/Perdeon.Perdeon.locale.en-US.yaml",
        (r"^(ReleaseNotesUrl: ).*", f"https://github.com/efeerrim/perdeon/releases/tag/v{version}"),
    )
    # pacman allows no "-" in a version.
    arch = version.replace("-", "", 1)
    replace(
        "packaging/aur/PKGBUILD",
        (r"^(depends=\()(?:'ffmpeg' )?", "'ffmpeg' "),
        (r"^(pkgver=).*", arch),
        (r"^(_tag=).*", version),
        (r"^(sha256sums=).*", f"('{source}')"),
    )
    replace(
        "packaging/aur/.SRCINFO",
        (r"^(\tdepends = )(?:ffmpeg\n\tdepends = )?gcc-libs$", "ffmpeg\n\tdepends = gcc-libs"),
        (r"^(\tpkgver = ).*", arch),
        (r"^(\tsource = ).*", f"{download}/perdeon-{version}-source.tar.gz"),
        (r"^(\tsha256sums = ).*", source),
    )
    # GitHub's "latest" address skips pre-releases, so the download links name the version. Old releases stay online,
    # so a link never leads nowhere; verify-packaging.sh fails while one still names another version.
    semver = r"\d+\.\d+\.\d+(?:-(?:alpha|beta|rc)\.\d+)?"
    for name in ("README.md", "README.tr.md", "docs/INSTALLATION.md", "docs/INSTALLATION.tr.md"):
        replace(name, (rf"([Pp]erdeon[-_]){semver}", version))
    for name in ("README.md", "README.tr.md"):
        replace(name, (rf"(/releases/(?:download|tag)/v){semver}", version))


if __name__ == "__main__":
    main()
