# Packages and Package Managers

How each package manager is prepared, what is still missing, and how a release reaches them. For installing Perdeon see
[Installation](INSTALLATION.md).

## Status

The commands to copy are in the [README](../README.md#install-with-a-package-manager).

| Package manager | State | Waiting for |
|---|---|---|
| Homebrew | **Works.** [Cask](../Casks/perdeon.rb) installed and removed on a Mac with macOS 27.3 | |
| APT | **Works.** [Repository script](../packaging/repo/build-repo.sh); installed from the public address on Debian 13 and Ubuntu 22.04 | |
| DNF | **Works.** The same script; installed from the public address on Fedora 44 | |
| AUR | [PKGBUILD](../packaging/aur/PKGBUILD) works with `makepkg -si`, built and installed on Arch Linux. Not in the AUR | An AUR account; new registrations were closed in December 2026 |
| WinGet | [Manifests](../packaging/winget) pass `winget validate`; installed and removed with WinGet 1.30 on Windows Server 2025. [Submitted](https://github.com/microsoft/winget-pkgs/pull/517962) | The contributor agreement, which the owner accepts, and the review |
| Flatpak | Not offered, reasons below | |

The short forms `brew install --cask perdeon` without a tap, and `apt` or `dnf` without adding a repository, need Homebrew,
Debian, Ubuntu or Fedora to take Perdeon into their own collections. Homebrew accepts only apps that pass Gatekeeper, so that
way needs an Apple Developer ID first.

## The APT and DNF Repository

The package site is a folder of signed files at `https://efeerrim.github.io/perdeon`.
`perdeon.sources` contains the signing key, so the first command is all that APT needs. Fingerprint of the key:
`3941 0754 F639 D947 B735  D47B 702A 9914 1CFB 4A2C`.

## Settings and Posters

No package touches them. Installing never writes a configuration, updating replaces only the program, and removing leaves the
settings folder alone, also with `apt purge`. The one exception is asked for by name: `brew uninstall --zap`.

Removing Perdeon ends the running service. An update leaves a running service alone on Linux. It uses the new
version from the next session. The 0.4 Windows installer asks you to quit first. Finish sharing before using
Homebrew or another package manager that may stop an application during an upgrade.

## Release checks and channel ownership

Public manifests keep pointing at the last published assets until matching checksums exist. The source and packaging
scripts can target an unreleased beta. Run the manifest updater only for the corresponding published files.
System Linux prefixes, sandbox markers, the Homebrew cask receipt, WinGet and silent Inno installs are treated
as managed. The checker only fetches release information for them. A custom installation outside those
locations can resemble a portable copy. Even for a portable copy Perdeon cannot replace or execute the program.
Direct downloads select the Linux x86_64 tarball, universal DMG or Windows x64 setup or portable ZIP.

Keep the asset names and the combined `SHA256SUMS.txt` stable. The workflow produces build attestations.
For workflow-built files, verify the expected repository and workflow with the
[GitHub CLI](https://cli.github.com/manual/gh_attestation_verify) before distributing them.

```bash
gh attestation verify "$ASSET" --repo efeerrim/perdeon --signer-workflow efeerrim/perdeon/.github/workflows/release.yml
```

This is a release check for maintainers. The in-app client uses HTTPS and the API and manifest hashes.
Consider enabling [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases)
before publishing. No repository setting is changed by the checker.

For macOS, keep [CFBundleVersion](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleversion)
numeric. The internal build for `0.4.0-beta.1` is `400.1.1`. Its three parts order the release
(`major × 10000 + minor × 100 + patch`), the stage (1 beta, 2 rc, 3 final) and the iteration.
The user-facing short version is `0.4.0`.
Set `PERDEON_DMG_LAYOUT=plain` to create a disk image using the installed Apple tools without
the optional styled layout. Supply a Developer ID Application identity in `CODESIGN_IDENTITY` and an existing
Keychain profile in `NOTARY_PROFILE` to sign, submit, staple and validate the DMG. An ad hoc build is suitable
for local testing. Follow [Apple's notarization guide](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)
and verify the [Homebrew cask](https://docs.brew.sh/Cask-Cookbook) on both architectures before distribution.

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
   `winget validate` on Windows and open a pull request. An old WinGet warns about the schema line. With a local manifest Windows asks
   about the unsigned installer, and a silent installation waits for that answer without showing it; packages from WinGet's own
   source are marked as trusted.
7. Copy `packaging/aur/PKGBUILD` and `.SRCINFO` to the AUR repository `perdeon` and push.

With an Apple certificate, take the two lines about the first start out of `packaging/macos/dmg/background.svg`.
