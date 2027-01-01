# Installing Perdeon

[Türkçe](INSTALLATION.tr.md)

The table lists public downloads. The verification steps below cover the first signed beta.
Keep your configuration and original poster files when replacing an older copy.

| System | Status | File on the [releases page](https://github.com/efeerrim/perdeon/releases) |
|---|---|---|
| Windows 11 | Beta | `Perdeon-0.3.0-beta.2-windows-x64-setup.exe` |
| Windows 10 (1607 or later) | Experimental | the same |
| macOS 12 or later, Apple Silicon and Intel | Experimental | `Perdeon-0.3.0-beta.2-macos-universal.dmg` |
| Debian, Ubuntu, Linux Mint | Beta | `perdeon_0.3.0-beta.2_amd64.deb` |
| Fedora | Beta | `perdeon-0.3.0-beta.2-1.x86_64.rpm` |
| Other Linux systems (x86-64) | Beta | `perdeon-0.3.0-beta.2-linux-x86_64.tar.gz` |

What does not work yet is in the [known limitations](KNOWN_LIMITATIONS.md). The commands for Homebrew, APT,
DNF and the AUR recipe, and the state of WinGet, are in the [README](../README.md#install-with-a-package-manager).

## Before the First Start

**Moving from 0.3.0-beta.2 to 0.4.0-beta.1.** The old app has no updater or developer signature check.

1. If your package manager installed Perdeon, wait for its update. For a direct install,
   [verify the new package](#checking-a-download) yourself. The old beta cannot do it for you.
2. Save your work and back up your settings and original poster files. End sharing, disconnect the
   audience screen if needed and **quit Perdeon**. Closing just the settings window leaves the service running.
3. Replace the app or the **whole** portable folder. Keep the previous version separately. Open Perdeon,
   check the selected displays and poster, then choose automatic checks and downloads separately.
   Confirm the audience display before opening private work. If the upgrade fails, keep it disconnected
   while you restore the previous program and your backup.

## Windows

1. Open `Perdeon-0.3.0-beta.2-windows-x64-setup.exe`.
2. Stop if Windows reports malware or you cannot verify the publisher and file. Follow your organization’s policy.
3. Choose whether Perdeon starts with the computer, then **Install**. No administrator password is needed.
4. Leave **Launch Perdeon** checked on the last page. Perdeon opens and finds your screens.

Perdeon is in the Start menu afterwards.

- **Update:** when the displays can safely be uncovered, quit Perdeon and run the new installer. It keeps your settings.
- **Remove:** *Settings*, *Apps*, *Installed apps*, Perdeon, *Uninstall*. Settings and posters stay in `%APPDATA%\Perdeon`; delete that folder if you want them gone too.
- **Without installing:** unpack `Perdeon-0.3.0-beta.2-windows-x64-portable.zip` anywhere and open `perdeonw.exe`.

## macOS

1. [Check the DMG](#checking-a-download) **before mounting it**. In a private test, if you have no
   Minisign, ask the developer for the exact DMG’s SHA-256 through a separate authenticated channel.
   In Terminal, type `shasum -a 256 ` with a trailing space, drag the DMG in, press Return and compare all
   64 characters. A hash from the same download page alone cannot establish who published the file.
2. Open the verified DMG, drag **Perdeon** to **Applications**, eject the image and launch the installed
   copy. For an update, first choose *Quit Perdeon* in the menu bar, then choose *Replace* when copying.
3. This beta is signed ad hoc and lacks Developer ID and Apple notarization. Leave Gatekeeper enabled.
   If the **only** issue is an unidentified developer and you trust this verified copy, macOS may offer
   **Open Anyway** in *System Settings → Privacy & Security* after the first launch attempt. Use the
   exception for Perdeon alone. Older systems use *System Preferences → Security & Privacy*.
   Stop if the file is damaged, malware is reported, or policy blocks it. [Apple’s guidance](https://support.apple.com/en-us/102445)

The standard pointer guard needs no Accessibility access. Only enable Accessibility if you choose
the strict pointer guard. After replacing the beta, macOS may ask you to review permissions again.
Check both screens, including the Dock and notifications, before sharing. Real dual-display mirroring
on macOS remains unverified.

**Remove Perdeon** by disabling login launch, quitting from the menu bar and moving the app to the Trash.
Settings and posters stay in `~/Library/Application Support/Perdeon`.

## Linux

**Debian, Ubuntu, Linux Mint:** open the `.deb` file. The software center or package installer of your system installs it.
**Fedora:** open the `.rpm` file the same way. Other systems with rpm packages were not tried.

Then open Perdeon from the application menu. It finds your screens and asks what it needs to know.

- **GNOME on Wayland** shows a poster only with a small extension. Perdeon contains it and offers to switch it on. Sign out and in again once afterwards.
- **KDE Plasma on Wayland** shares the screen through `kscreen-doctor`, which belongs to Plasma.
- **Update:** open the package of the new version.
- **Remove:** remove Perdeon in the software center. Settings and posters stay in `~/.config/perdeon` and `~/.local/share/perdeon`.

**Any other system:** unpack the `.tar.gz` file and open `perdeon`. When you switch on *Start Perdeon with the computer*, Perdeon is added to the application menu too. The `headless` archive has no window and is meant for servers and scripts.

## Checking a Download

For 0.4.0-beta.1 direct installations, save the package, `SHA256SUMS.txt` and `SHA256SUMS.txt.minisig`
from the same release in one folder. Obtain the Perdeon Ed25519 verification file `perdeon.pub` separately
from a trusted source. Check the full key with the developer over another channel. In that folder run
[Minisign](https://jedisct1.github.io/minisign/).

```sh
minisign -Vm SHA256SUMS.txt -p perdeon.pub -x SHA256SUMS.txt.minisig
```

Continue only if the signature is valid **and** the trusted comment is exactly `perdeon v0.4.0-beta.1`.
Find exactly one line for your package in the authenticated list. Compare its entire hash with the output
of the appropriate command. Use the exact name you downloaded. A missing file, unexpected name, duplicate,
wrong version or mismatch means stop.

- Windows PowerShell · `Get-FileHash .\Perdeon-0.4.0-beta.1-windows-x64-setup.exe`
- macOS · `shasum -a 256 Perdeon-0.4.0-beta.1-macos-universal.dmg`
- Linux · `sha256sum perdeon-0.4.0-beta.1-linux-x86_64.tar.gz`

The 0.3.0-beta.2 list detects transfer errors only. It has no independent signature.

## Video and updates in 0.4.0-beta.1

Perdeon plays your local MP4, M4V, MOV, WebM or MKV files. Windows and macOS packages and the portable
Linux archive include the video tools. Keep the whole folder when moving a portable copy. On Debian, Fedora
and Arch, install through the package manager so it resolves dependencies. Codec support and acceleration
depend on the package and driver. Enlarging a video cannot recover missing detail.

On GNOME Wayland, enable the bundled Curtain Bridge 1.4 in Settings. If GNOME has already loaded an older
copy, sign out and back in when safe. Older copies show a still frame.

The two first-run choices are independent and off by default. Change either in Settings. Automatic checks run
about once a day. With only automatic downloads enabled, clicking *Check for updates* can start a download.
Checks use the system `curl` and GitHub Releases. Direct downloads require a signed checksum list.
Perdeon verifies the developer signature and the package. It never runs the downloaded file. When the
download is ready, use *Show downloaded file* in Settings. Finish sharing, then quit and install when it is safe.
For managed installations, update with the package manager. Examples of published downloads on this page refer
to the previous public release.

## From a Terminal

The window does all of this too.

```bash
sudo apt install ./perdeon_0.3.0-beta.2_amd64.deb       # Debian, Ubuntu, Linux Mint
sudo dnf install ./perdeon-0.3.0-beta.2-1.x86_64.rpm    # Fedora
systemctl --user enable --now perdeon.service           # start now and with the session
```

`perdeon install-user` sets up a copy without `sudo` on any Linux system, on macOS and on Windows: the program, the entry in the
application menu and the start with the session. `--dry-run` shows the changes first. `perdeon uninstall-user` takes them back and
keeps settings, posters and the program in `~/.local/bin`. With `PERDEON_STATE_DIR` or `PERDEON_IPC_ENDPOINT` set, both refuse to
run, so a test copy cannot change the installed one.

## Building the Packages

Use current stable Rust. The locked desktop dependencies need Rust 1.89 or later. The results are in `dist/`.

| Package | Command | Runs on |
|---|---|---|
| `.deb` and `.tar.gz` for GLIBC 2.31 and later | `packaging/linux/build-glibc-compat.sh 0.4.0-beta.1` | Linux with Docker or Podman |
| Source archive | `packaging/linux/build-source.sh 0.4.0-beta.1` | any system with git |
| `.rpm` | `packaging/repo/run.sh packaging/linux/build-rpm.sh VERSION BINARY SOURCE_TARBALL` | Linux with Docker or Podman |
| AppImage | `packaging/linux/build-appimage.sh 0.4.0-beta.1 x86_64` | Linux |
| Windows portable archive | `pwsh -File packaging\windows\build-portable.ps1 -Version 0.4.0-beta.1` | Windows with MSYS2 UCRT64, GCC, make and pkgconf |
| Windows installer | `iscc packaging\windows\perdeon.iss`, after the portable archive | Windows with Inno Setup 6.3 or later |
| macOS disk image | `packaging/macos/build-app-dmg.sh 0.4.0-beta.1` | macOS with both Rust targets and Xcode command line tools |

`cargo build --release --locked` builds the program alone; `--no-default-features` leaves out the window and the tray icon.
With `CODESIGN_IDENTITY` and `NOTARY_PROFILE` set, the macOS script signs and notarizes.
