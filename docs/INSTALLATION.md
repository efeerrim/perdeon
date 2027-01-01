# Installing Perdeon

[Türkçe](INSTALLATION.tr.md)

No step on this page needs a terminal. Your settings and posters stay where they are when you update or remove Perdeon.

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

Microsoft and Apple have not signed these packages, because the certificates cost money. So Windows and macOS warn once.
The warning means that the maker is unknown to them. It does not say that they found anything. Download only from the
releases page above. If you want to be sure that the file arrived unchanged, [compare its checksum](#checking-a-download).

## Windows

1. Open `Perdeon-0.3.0-beta.2-windows-x64-setup.exe`.
2. At *Windows protected your PC* choose **More info**, then **Run anyway**.
3. Choose whether Perdeon starts with the computer, then **Install**. No administrator password is needed.
4. Leave **Launch Perdeon** checked on the last page. Perdeon opens and finds your screens.

Perdeon is in the Start menu afterwards.

- **Update:** when the displays can safely be uncovered, quit Perdeon and run the new installer. It keeps your settings.
- **Remove:** *Settings*, *Apps*, *Installed apps*, Perdeon, *Uninstall*. Settings and posters stay in `%APPDATA%\Perdeon`; delete that folder if you want them gone too.
- **Without installing:** unpack `Perdeon-0.3.0-beta.2-windows-x64-portable.zip` anywhere and open `perdeonw.exe`.

## macOS

1. Open `Perdeon-0.3.0-beta.2-macos-universal.dmg` and drag **Perdeon** onto **Applications**.
2. Open Perdeon from *Applications*. macOS refuses the first time. Close the message with *Done*.
3. Open *System Settings*, *Privacy & Security*, scroll down to *Security* and choose **Open Anyway** next to Perdeon.
4. Perdeon opens and finds your screens.

Perdeon asks for no permission in the beginning. Two functions need one, and the window says so when you switch them on:

- The **strict pointer guard** in the advanced settings needs *Accessibility*. macOS 27.3 calls it *System & App Protection Override*. The standard guard needs nothing.
- Permissions belong to one version of Perdeon while it is not signed by Apple. After an update, grant them again.

Put the poster screen beside or above yours in *System Settings*, *Displays*. macOS keeps the Dock on the lowest screen, so with the poster screen below yours the Dock would be behind the poster.

- **Update:** close the window, choose *Quit Perdeon* in its menu bar item, then drag the new version onto *Applications* and choose *Replace*.
- **Remove:** switch off *Start Perdeon with the computer* in its settings, choose *Quit Perdeon*, then move Perdeon from *Applications* to the Trash. Settings and posters stay in `~/Library/Application Support/Perdeon`.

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

`SHA256SUMS.txt` on the releases page lists the checksum of every file.

- Windows: `Get-FileHash .\Perdeon-0.3.0-beta.2-windows-x64-setup.exe`
- macOS: `shasum -a 256 Perdeon-0.3.0-beta.2-macos-universal.dmg`
- Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`

## Video and updates in 0.4.0-beta.1

The seven built-in posters work immediately. For your own local MP4, M4V, MOV, WebM or MKV, use an up-to-date,
trusted FFmpeg distribution. Put `ffmpeg` and `ffprobe` on the application's PATH. Playback with sound also
requires `ffplay`. macOS also checks `/opt/homebrew/bin` and `/usr/local/bin`. Restart Perdeon when safe after
changing the environment. The available codecs and hardware acceleration depend on your FFmpeg build and driver.
GNOME on Wayland uses a still preview. Scaling a small video cannot recover missing detail.

The two first-run choices are independent and off by default. Change either in Settings. Automatic checks run
about once a day. With only automatic downloads enabled, clicking *Check for updates* can start a download.
Checks require the system `curl` and use GitHub Releases. Perdeon never runs the downloaded file. When the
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
| Windows portable archive | `pwsh -File packaging\windows\build-portable.ps1 -Version 0.4.0-beta.1` | Windows |
| Windows installer | `iscc packaging\windows\perdeon.iss`, after the portable archive | Windows with Inno Setup 6.3 or later |
| macOS disk image | `packaging/macos/build-app-dmg.sh 0.4.0-beta.1` | macOS with both Rust targets |

`cargo build --release --locked` builds the program alone; `--no-default-features` leaves out the window and the tray icon.
With `CODESIGN_IDENTITY` and `NOTARY_PROFILE` set, the macOS script signs and notarizes.
