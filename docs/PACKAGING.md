# Packages and Package Managers

How each package manager is prepared, what is still missing, and how a release reaches them. For installing Perdeon see
[Installation](INSTALLATION.md).

## Status

**None of these commands works yet.** They are listed with what each one is waiting for.

| Package manager | Command in the end | State | Waiting for |
|---|---|---|---|
| Homebrew | `brew tap efeerrim/perdeon https://github.com/efeerrim/perdeon`, then `brew install --cask efeerrim/perdeon/perdeon` | [Cask](../Casks/perdeon.rb) ready, never installed on a Mac | This repository being public |
| APT | `sudo apt install perdeon`, after adding the repository once | [Repository script](../packaging/repo/build-repo.sh) ready, tested on a local server with Debian 13 | The package site being online |
| DNF | `sudo dnf install perdeon`, after adding the repository once | the same script, tested on a local server with Fedora 44 | The package site being online |
| WinGet | `winget install Perdeon.Perdeon` | [Manifests](../packaging/winget) match the schema, never tried on Windows | A review by the `microsoft/winget-pkgs` project |
| AUR | `yay -S perdeon` | [PKGBUILD](../packaging/aur/PKGBUILD) ready, built on Arch Linux | An AUR account; new registrations were closed in December 2026 |
| Flatpak | none | Not offered, reasons below | |

The short forms `brew install --cask perdeon` without a tap, and `apt` or `dnf` without adding a repository, need Homebrew,
Debian, Ubuntu or Fedora to take Perdeon into their own collections. Homebrew accepts only apps that pass Gatekeeper, so that
way needs an Apple Developer ID first.

## Adding the APT and DNF Repository

The package site is a folder of signed files at `https://efeerrim.github.io/perdeon`. Once it is online:

```bash
# Debian 12, Ubuntu 22.04, Linux Mint 21 and later
sudo wget -O /etc/apt/sources.list.d/perdeon.sources https://efeerrim.github.io/perdeon/perdeon.sources
sudo apt update && sudo apt install perdeon

# Fedora
sudo wget -O /etc/yum.repos.d/perdeon.repo https://efeerrim.github.io/perdeon/perdeon.repo
sudo dnf install perdeon
```

`perdeon.sources` contains the signing key, so the first command is all that APT needs. Fingerprint of the key:
`3941 0754 F639 D947 B735  D47B 702A 9914 1CFB 4A2C`.

## Settings and Posters

No package touches them. Installing never writes a configuration, updating replaces only the program, and removing leaves the
settings folder alone, also with `apt purge`. The one exception is asked for by name: `brew uninstall --zap`.

Removing Perdeon ends the running service. An update leaves a running service alone on Linux, so it uses the new version from the
next session on; the Windows installer and Homebrew end it before they replace the program.

## Decisions

**No `.pkg` for macOS.** Perdeon is one app bundle and needs no files elsewhere. A `.pkg` would ask for an administrator password,
meet the same Gatekeeper warning and give no way to remove the app by dragging it to the Trash.

**No Flatpak for now.** The sandbox takes away what Perdeon does:

- Switching on sharing while a program is open means seeing the programs of the user. A Flatpak sees only its own.
- KDE Plasma mirrors through `kscreen-doctor` and other desktops through their own sockets. Reaching these needs a hole in the
  sandbox (`flatpak-spawn --host`), which gives up the protection that a Flatpak promises. Flathub allows that only in
  exceptional cases.
- The service, its start with the session and the socket for the command line and the MCP server are outside the sandbox too.

There is no portal for changing the screen layout. If one appears, this is worth another look.

**One repository.** The Homebrew cask is in `Casks/` of this repository, so there is no separate tap to keep in step.

## Releasing

1. Build the packages from one commit ([commands](INSTALLATION.md#building-the-packages)). Sign the `.rpm`: set `PERDEON_GPG_HOME`
   for `packaging/repo/run.sh`. The key is not on GitHub.
2. Write `SHA256SUMS.txt` for all of them, then run `packaging/update-manifests.py VERSION SHA256SUMS.txt` and
   `scripts/verify-packaging.sh`. Commit the result.
3. Run `scripts/privacy-scan.sh` on the source and `scripts/audit-bundle.py` on every package except the source archive.
4. Publish the release with the same files. A file that changes afterwards breaks every checksum from step 2.
5. Build the package site with `packaging/repo/build-repo.sh` and commit it to the `packages` branch, which GitHub Pages serves.
6. Copy `packaging/winget/*.yaml` to `manifests/p/Perdeon/Perdeon/VERSION/` in a fork of `microsoft/winget-pkgs`, check with
   `winget validate` on Windows and open a pull request.
7. Copy `packaging/aur/PKGBUILD` and `.SRCINFO` to the AUR repository `perdeon` and push.

With an Apple certificate, take the two lines about the first start out of `packaging/macos/dmg/background.svg`.
