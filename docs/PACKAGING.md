# Packages and Package Managers

How each package manager is prepared, what is still missing, and how a release reaches them. For installing Perdeon see
[Installation](INSTALLATION.md).

## Status

The commands to copy are in the [README](../README.md#install-with-a-package-manager).

| Package manager | State | Waiting for |
|---|---|---|
| Homebrew | Homebrew 7.0.25 loaded the [Cask](../Casks/perdeon.rb) and matched the notarized 0.4.0-beta.1 DMG hash on macOS 27.3. | Test installation and removal of this beta. |
| APT | **Works.** [Repository script](../packaging/repo/build-repo.sh); installed from the public address on Debian 13 and Ubuntu 22.04 | |
| DNF | **Works.** The same script; installed from the public address on Fedora 44 | |
| AUR | [PKGBUILD](../packaging/aur/PKGBUILD) works with `makepkg -si`, built and installed on Arch Linux. Not in the AUR | An AUR account; new registrations were closed in December 2026 |
| WinGet | Microsoft [merged 0.3.0-beta.2](https://github.com/microsoft/winget-pkgs/pull/517962). That version was tested with WinGet 1.30 on Windows Server 2025. | Validate the [new manifests](../packaging/winget) on Windows and submit them after this version is public. |
| Flatpak | Not offered, reasons below | |

The short forms `brew install --cask perdeon` without a tap, and `apt` or `dnf` without adding a repository, need Homebrew,
Debian, Ubuntu or Fedora to take Perdeon into their own collections. Homebrew requires a Gatekeeper assessment for eligible Mac apps.
The project tap is separate from Homebrew’s official collection.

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

Attestations are a release check for maintainers. The client also requires the independent signature below.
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

### Mac beta without a membership

For a small, approved test group use a universal DMG with ad hoc signatures on the app and each helper.
The plain layout uses only Apple tools. Verify both slices, the macOS deployment floor, nested signatures,
the Applications link and the final DMG. Sign its checksum with the same offline key as the other packages.
Send the [Mac instructions](INSTALLATION.md#macos) with the download. Authenticate the full verification
key over a separate channel. For a tester without Minisign, provide the exact final DMG hash over that
channel after verifying the signed list. Recheck every replacement. Do not mix test and release artifacts.

Ad hoc signing checks bundle integrity. Neither that signature, Minisign nor a Homebrew tap grants Apple
publisher trust. Keep quarantine and [Gatekeeper](https://support.apple.com/en-us/102445) enabled. Verify
the user experience on a clean Mac with a browser download that retains quarantine. A local command line
launch cannot stand in for that test. If the device blocks the beta, stop. A build from reviewed source
on the user's own Mac is an option for developers. Keep the public tap on the last published DMG until
the next release and checksum are approved. Do not submit a beta that fails Gatekeeper to
[Homebrew Cask](https://docs.brew.sh/Acceptable-Casks).

### Developer ID and Apple notarization

For 0.4.0-beta.1, the app and each helper were signed with the hardened runtime and secure timestamps.
The first accepted DMG passed Gatekeeper. To pass the standalone app check as well, we stapled the app
ticket from that submission, verified that all four executables were unchanged, and created a new DMG.
We signed and notarized that new disk image and stapled its ticket. Validate both tickets with
`xcrun stapler validate` and run `syspolicy_check distribution` on the app inside the final image.
Only then update the cask SHA-256 and sign the final DMG and checksum list with Minisign.

For Apple-verified distribution, the team needs active Apple Developer Program membership
(including an approved [fee waiver](https://developer.apple.com/help/account/membership/fee-waivers) if eligible),
a [Developer ID Application](https://developer.apple.com/help/account/certificates/create-developer-id-certificates/)
certificate with its private key in the signing Mac's Keychain, and a local
[notarytool profile](https://developer.apple.com/documentation/technotes/tn3147-migrating-to-the-latest-notarization-tool)
using an Apple Account, team ID and app-specific password or an authorized App Store Connect API key.
The Account Holder creates the identity. Keep credentials on the signing machine. Verify the signed
helpers, app, hardened runtime, timestamp and stapled DMG on a clean Mac. Sign the checksum list **after**
stapling. This drag-and-drop DMG does not need a Developer ID Installer certificate.

## Developer signature

The trusted input is the one-line base64 [Minisign](https://jedisct1.github.io/minisign/) public key.
Set `PERDEON_UPDATE_PUBLIC_KEY` **before** building all clients, including the repository variable of
that name for manual workflow builds. Changing the environment of an installed app cannot rotate its key.
An unconfigured build can display release information but will reject downloads. Authenticate the first
key out of band. `packaging/update-key.sha256` pins the SHA-256 of exactly the base64 line and one LF.
Both the manual workflow and the offline signer reject a different public key. The public verification
file may be shared. Keep the signing key and its passphrase off GitHub, including Actions secrets.
Distribute the verification file through a channel users can authenticate. A key and download obtained
from the same untrusted server cannot establish the initial trust relationship.

Keep the encrypted key on separate offline storage and its passphrase in a separate vault. Test a restore
by deriving the public key with `minisign -R`, comparing it to the pin and signing a fresh challenge.
For a planned rotation, ship a reviewed migration build authenticated with the old key and containing the
new verification key. Document the two distinct pins for this transition before changing either gate.
After suspected compromise, suspend signing, notify users out of band and require a verified reinstall.

Keep the encrypted secret key offline outside the source checkout, assets and CI. After validating build
provenance and final platform signatures, create a flat list of final assets with GNU sha256sum. On the
signing machine run the following from the reviewed checkout. Replace the paths with local paths.

```bash
export PERDEON_UPDATE_PUBLIC_KEY="$(tail -n1 /trusted/perdeon.pub)"
printf '%s\n' "$PERDEON_UPDATE_PUBLIC_KEY" | sha256sum --strict -c packaging/update-key.sha256
packaging/sign-updates.sh 0.4.0-beta.1 /reviewed/assets /offline/perdeon.key
cd /reviewed/assets
minisign -Vm SHA256SUMS.txt -P "$PERDEON_UPDATE_PUBLIC_KEY"
sha256sum --strict -c SHA256SUMS.txt
```

Check the authenticated comment for the intended version, for example `perdeon v0.4.0-beta.1`,
and check that the exact file name is listed. Ship `SHA256SUMS.txt` and `SHA256SUMS.txt.minisig`
together. The app verifies the signature, version, name, size and digest before accepting a package.
Changing any package, even to add a platform signature, requires a fresh manifest and signature.

## Video tools

The DEB, RPM and AUR recipes resolve FFmpeg through the distribution. Check that the target repository
provides ffmpeg, ffprobe and ffplay and the required codecs. Both Linux tarballs and AppImages,
Windows Setup and ZIP, and macOS bundles ship these as separate executables. Perdeon never fetches
codecs at runtime. The Windows builder uses MSYS2 UCRT64. A Linux x86_64 packaging host with
MinGW-w64 can use `PERDEON_MEDIA_MINGW_CROSS=1 bash packaging/media/build.sh dist/media/windows`.
Check each helper with `-version` and `-L` in a Windows environment without MinGW on PATH.
Keep the installer and portable ZIP on the same pair of executables and the same media directory.
The macOS builder creates two slices per helper and signs the helpers before the bundle.

For the optional AppImage, pass a verified runtime to `appimagetool --runtime-file` when packing the
staged AppDir. Retain the runtime licenses and the matching sources, including the libfuse patch
and build instructions. Include the AppImage and its runtime source archive in the signed list.
The portable Linux tarball remains the direct download used by the updater.

`packaging/media/build.sh` checks the pinned upstream archives for [FFmpeg](https://ffmpeg.org/legal.html)
and [SDL2](https://www.libsdl.org/license.php). The restricted build disables networking, GPL, version 3
and nonfree components. Include the notices and licenses with the binaries and distribute the matching
`media-source.tar.gz` from the Linux build alongside every release, with both upstream sources and the build
script. The [FFmpeg checklist](https://ffmpeg.org/legal.html) and
[LGPL 2.1, sections 4–6](https://spdx.org/licenses/LGPL-2.1-or-later.html) inform the checks below.

- Perdeon launches replaceable CLI tools. The tools include static library code. Keep the complete,
  unchanged FFmpeg and SDL source archives, their licenses, notices and matching build recipe accessible
  for as long as their binaries are offered, from the same release with equivalent access. Supply the
  sources with offline bundles too. If the build changes, update sources and instructions together.
- `packaging/media/verify-source.sh media-source.tar.gz` checks the archive list, recipe and notice
  against this checkout and hashes both upstream archives without executing them. The signing script
  requires this check when bundled packages are listed. Confirm the actual binaries came from these
  sources using build records. A digest alone cannot establish that relationship.
- Check `-L`, `-version`, build flags, replaceability and notices for all three helpers in every final
  bundle. For a local modified Mac app, re-sign helpers and then the app. Preserve users' rights to
  modify and debug. Avoid extra restrictions in installers or download terms. Link to the corresponding
  sources on the download page. Retain the zlib notice and mark any modified SDL sources.
- Check rights for enabled codecs and distribution territories separately. These copyright licenses
  provide no general clearance for codec patents. Recheck after each change of codec, source or toolchain.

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
2. Write `SHA256SUMS.txt` for all final assets including `media-source.tar.gz`, [sign it](#developer-signature),
   then run `packaging/update-manifests.py VERSION SHA256SUMS.txt` and
   `scripts/verify-packaging.sh`. Commit the result.
3. Run `scripts/privacy-scan.sh` on the source and `scripts/audit-bundle.py` on every package except the source archive.
4. After release approval, publish those exact files, the checksum list and its detached signature.
5. Build the package site with `packaging/repo/build-repo.sh` and commit it to the `packages` branch, which GitHub Pages serves.
6. Copy `packaging/winget/*.yaml` to `manifests/p/Perdeon/Perdeon/VERSION/` in a fork of `microsoft/winget-pkgs`, check with
   `winget validate` on Windows and open a pull request. An old WinGet warns about the schema line. With a local manifest Windows asks
   about the unsigned installer, and a silent installation waits for that answer without showing it; packages from WinGet's own
   source are marked as trusted.
7. Copy `packaging/aur/PKGBUILD` and `.SRCINFO` to the AUR repository `perdeon` and push.

Keep the installation text consistent between both resolutions of the Finder background and the guides.
