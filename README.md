<p align="center"><strong>English</strong> | <a href="README.tr.md">Türkçe</a></p>

<p align="center"><img src="packaging/macos/icon/perdeon.svg" width="128" height="128" alt="Perdeon logo: a screen next to a second screen behind a curtain"></p>

<h1 align="center">Perdeon</h1>

<p align="center"><strong>Your displays, your rules.</strong></p>
<p align="center"><a href="https://perdeon.efeer.im/">perdeon.efeer.im</a></p>

<p align="center">
  <a href="https://github.com/efeerrim/perdeon/releases"><img src="https://img.shields.io/github/v/release/efeerrim/perdeon?include_prereleases&amp;label=version&amp;color=1D5FD6" alt="Newest version"></a>
  <a href="#contributing-and-license"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-1D5FD6" alt="License: GPL-3.0-or-later"></a>
  <a href="https://github.com/efeerrim/perdeon/actions/workflows/ci.yml"><img src="https://github.com/efeerrim/perdeon/actions/workflows/ci.yml/badge.svg?branch=main" alt="Result of the automatic tests"></a>
  <a href="#platform-support"><img src="https://img.shields.io/badge/platforms-Linux%20%7C%20Windows%20%7C%20macOS-525866" alt="Platforms: Linux, Windows, macOS"></a>
</p>

<p align="center">
Perdeon shows a poster of your choice on the screen that faces other people.<br>
Sharing mirrors your entire desktop, including any visible notifications.
</p>

> **Before opening sensitive information**, check the audience display. A crash can remove the poster or
> leave mirroring on. System alerts may appear even in strict mode. Disconnect the display if disclosure
> would be unsafe. [How recovery works](docs/PRIVACY_AND_SECURITY.md#5-video-and-failure-boundaries)

<p align="center">
  <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-macos-universal.dmg"><img src="docs/images/download-macos.en.svg" width="256" height="64" alt="Download for macOS (DMG, Experimental)"></a>
  <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-setup.exe"><img src="docs/images/download-windows.en.svg" width="256" height="64" alt="Download for Windows (installer, Beta on Windows 11)"></a>
  <a href="#linux"><img src="docs/images/download-linux.en.svg" width="256" height="64" alt="Download for Linux (DEB, RPM or TAR.GZ, Beta)"></a>
</p>

<p align="center">
  Linux: <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon_0.3.0-beta.2_amd64.deb">DEB</a> · <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-1.x86_64.rpm">RPM</a> · <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-linux-x86_64.tar.gz">TAR.GZ</a> &nbsp;|&nbsp;
  Windows: <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-portable.zip">portable ZIP</a> &nbsp;|&nbsp;
  <a href="https://github.com/efeerrim/perdeon/releases/tag/v0.3.0-beta.2">All files and checksums</a>
</p>

<p align="center">Prefer a terminal? <a href="#install-with-a-package-manager">Homebrew, APT, DNF, AUR and WinGet</a></p>

<p align="center"><sub><strong>Beta:</strong> the main functions worked in our tests. <strong>Experimental:</strong> hardly tested, some things may not work. Windows 10 is Experimental too.</sub></p>

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/home.en.dark.png">
  <img src="docs/images/home.en.light.png" width="780" alt="The home page of Perdeon. It draws both screens, the second one with a welcome poster, above three choices: Show poster, Share my screen, Switch automatically.">
</picture>
</p>

## Features

**In development for [0.4.0-beta.1](docs/RELEASE_NOTES_0.4.0-beta.1.md)**
The Poster page has five stills, including pure black, and two moving scenes. A local MP4, MOV, M4V, WebM or MKV
can loop, pause or play at 25–200% speed. Sound starts off. Built-in artwork works offline without extra tools.
[Playback requirements](docs/INSTALLATION.md#video-and-updates-in-040-beta1) apply to your own files.
The links below still point to the published version.

- **Your poster on the other screen.** A picture or a plain color, with your logo where you want it.
- **Share with one click.** The other screen shows the same as yours, until you bring the poster back.
- **Switch automatically.** Sharing starts when a program you picked opens. The poster returns when you close it.
- **The pointer stays with you.** It does not wander onto the poster ([not on Wayland](docs/KNOWN_LIMITATIONS.md#linux-wayland)).
- **Your screens come back as they were.** Perdeon remembers their arrangement before it changes anything.
- **English and Turkish, light and dark.** The window follows your system or your choice.

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/setup.en.dark.png">
        <img src="docs/images/setup.en.light.png" width="100%" alt="First page of the setup: Welcome to Perdeon, step 1 of 5, with the choice of the language.">
      </picture>
      <br><strong>First setup.</strong> Five short steps find your screens and set the poster.
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/automatic.en.dark.png">
        <img src="docs/images/automatic.en.light.png" width="100%" alt="The page Automatic switching with LibreOffice in the list of apps and the delay before the poster returns.">
      </picture>
      <br><strong>Automatic switching.</strong> Pick the apps, and whether Perdeon asks first.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/poster.en.dark.png">
        <img src="docs/images/poster.en.light.png" width="100%" alt="The page Poster with a preview, the background picture, and the position and size of the logo.">
      </picture>
      <br><strong>Poster and logo.</strong> The preview shows what the other screen will show.
    </td>
    <td valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/advanced.en.dark.png">
        <img src="docs/images/advanced.en.light.png" width="100%" alt="The page Automation rules in the advanced settings with the watched processes and ready-made choices.">
      </picture>
      <br><strong>Advanced settings.</strong> Rules, profiles and diagnostics, out of the way until you need them.
    </td>
  </tr>
</table>

## Where It Helps

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens-poster.en.dark.png">
        <img src="docs/images/screens-poster.en.light.png" width="100%" alt="Two screens. The left one has private notes open, the right one shows a welcome poster.">
      </picture>
      <br>You read your notes. Your visitor sees the poster.
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens-shared.en.dark.png">
        <img src="docs/images/screens-shared.en.light.png" width="100%" alt="Two screens. Both show the same floor plan.">
      </picture>
      <br>You open the floor plan. Both of you see it.
    </td>
  </tr>
</table>

- **Meetings and offices:** switch from a welcome poster to a plan or proposal.
- **Receptions and waiting rooms:** a welcome screen, while the same computer does the work.
- **Classrooms and meeting rooms:** a title page on the projector until the presentation opens.
- **Shops and counters:** your offer on the customer screen, your till on yours.

## Installation

Connect two screens. [Verify the download](docs/INSTALLATION.md#checking-a-download) before opening it.
Perdeon asks which screen should show the poster.

Upgrading from 0.3.0-beta.2? That beta has no built-in updater or independent package signature.
For the first upgrade, [verify the 0.4 beta separately](docs/INSTALLATION.md#before-the-first-start).
Stay with your package manager if it installed Perdeon.

### macOS

[Download the DMG](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-macos-universal.dmg)
and verify its origin before opening it. This build lacks Apple notarization. Keep Gatekeeper enabled.
For macOS 12 or later, Apple Silicon and Intel. **Experimental.** [Steps](docs/INSTALLATION.md#macos)

### Windows

[Download the installer](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-setup.exe)
and check its origin. Stop if Windows reports malware or the file fails verification. **Beta** on Windows 11, **Experimental**
on Windows 10. [Steps](docs/INSTALLATION.md#windows)

To use Perdeon without installing it, unpack the
[portable ZIP](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-portable.zip)
and open `perdeonw.exe`.

### Linux

| Your system | File |
|---|---|
| Debian, Ubuntu, Linux Mint | [Download the DEB](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon_0.3.0-beta.2_amd64.deb) |
| Fedora | [Download the RPM](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-1.x86_64.rpm) |
| Any other | [Download the TAR.GZ](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-linux-x86_64.tar.gz), unpack it and open `perdeon` |

Open the DEB or RPM file, and the software center of your system installs it. All of them are for 64-bit Intel and AMD
computers. **Beta.** [Steps](docs/INSTALLATION.md#linux)

## Install with a Package Manager

For those who like to install from a terminal. Homebrew, APT and DNF install the same files as above and bring new versions
with their normal updates.

| System | Package manager | State |
|---|---|---|
| macOS | [Homebrew Cask](#macos-homebrew) | **Available** |
| Debian, Ubuntu, Linux Mint | [APT](#debian-ubuntu-linux-mint-apt) | **Available** |
| Fedora | [DNF](#fedora-dnf) | **Available** |
| Arch, CachyOS, EndeavourOS | [Pacman and AUR](#arch-cachyos-endeavouros-pacman-and-aur) | Recipe from this repository: **available**. `yay` and `paru`: **not yet** |
| Windows | [WinGet](#windows-winget) | **Not yet**, use the [installer](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-setup.exe) |

Installed from their public addresses on 26 December 2026: Homebrew on macOS 27.3, APT on Debian 13 and Ubuntu 22.04, DNF on
Fedora 44.

### macOS: Homebrew

```bash
brew tap efeerrim/perdeon https://github.com/efeerrim/perdeon
brew install --cask efeerrim/perdeon/perdeon
```

The tap distributes the same DMG. [Check its origin](docs/INSTALLATION.md#macos) first. If Perdeon is already
in *Applications*, move it to the Trash first. Your settings stay.

### Debian, Ubuntu, Linux Mint: APT

Debian 12, Ubuntu 22.04, Linux Mint 21 or later. The first line adds the package repository together with its signing key:

```bash
sudo wget -O /etc/apt/sources.list.d/perdeon.sources https://efeerrim.github.io/perdeon/perdeon.sources
sudo apt update
sudo apt install perdeon
```

### Fedora: DNF

The first line adds the package repository. DNF then asks whether it may trust the key
`3941 0754 F639 D947 B735  D47B 702A 9914 1CFB 4A2C`:

```bash
sudo wget -O /etc/yum.repos.d/perdeon.repo https://efeerrim.github.io/perdeon/perdeon.repo
sudo dnf install perdeon
```

### Arch, CachyOS, EndeavourOS: Pacman and AUR

Perdeon is not in the Arch repositories, so `pacman -S perdeon` does not find it. The AUR recipe is in this repository. It builds
Perdeon on your computer, which takes a few minutes, and installs it with Pacman:

```bash
sudo pacman -S --needed base-devel git
git clone --depth 1 https://github.com/efeerrim/perdeon.git
cd perdeon/packaging/aur
makepkg -si
```

Built and installed on Arch Linux before the release, not tried on CachyOS and EndeavourOS. To avoid building, take the
[TAR.GZ](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-linux-x86_64.tar.gz).

**Not available yet:** Perdeon is not in the AUR, because the AUR accepts no new accounts at the moment. Once it is there, one of
these will do:

```bash
yay -S perdeon
paru -S perdeon
```

### Windows: WinGet

**Not available yet:** Perdeon was [submitted to Microsoft's collection](https://github.com/microsoft/winget-pkgs/pull/517962) and
waits for the review. Until then, use the [installer](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-setup.exe). Once it is accepted, this will do:

```powershell
winget install --id Perdeon.Perdeon --exact
```

## Platform Support

| System | Status | Poster | Sharing | Pointer kept off the poster | Tested with |
|---|---|---|---|---|---|
| Linux, X11 | **Beta** | Yes | Yes | Yes | Virtual screens on Debian, Ubuntu, Fedora and Arch |
| Linux, Wayland | **Beta** | KDE, GNOME¹, Sway, Hyprland | KDE², GNOME, Hyprland | No | KDE Plasma 6 and GNOME in a virtual machine, others in containers |
| Windows 11 | **Beta** | Yes | Yes | Yes | Windows 11 24H2 in a virtual machine with two virtual screens |
| Windows 10 | **Experimental** | Yes | Yes | Yes | Never run |
| macOS, Apple Silicon | **Experimental** | Yes | Yes³ | Yes, it is put back | One Mac with macOS 27.3 and a simulated second screen |
| macOS, Intel | **Experimental** | Yes | Yes³ | Yes, it is put back | A build server with one screen, never used by a person |

¹ With the included extension. ² Only if its `kscreen-doctor` can mirror: 6.8.4 can, 6.3.6 cannot. ³ Not tried on a Mac with two real screens.

Virtual screens are not real monitors. No system has been through the complete test with two physical monitors yet.

### Known Limitations

- In 0.4, choose automatic checks and downloads separately in Settings. You decide when to quit and install.
  If a package manager installed Perdeon, use it for upgrades.
- Screen readers do not see the window yet. The keyboard works everywhere.
- Recovery after a crash can fail. Check the actual displays after reconnecting, waking or restarting.
- On Windows, sharing needs all connected screens to take part.
- On macOS, the service uses about 2 to 3% of one processor core all the time.

[All limitations by system](docs/KNOWN_LIMITATIONS.md) · [Platform matrix in detail](docs/PLATFORM_MATRIX.md)

## Command Line, MCP and Agent Skill

Everything above works without a terminal. If you want to script Perdeon or let an AI agent run it, the same functions are
there:

```bash
# Which screens are connected?
perdeon displays
# Show what would change, without changing it
perdeon poster set --outputs HDMI-1 --background poster.png --dry-run
# Share now, or whenever Remmina is open
perdeon mode mirror
perdeon trigger add remmina
# The present state for a script
perdeon status --json
```

The built-in MCP server runs on your computer over standard input and output. It opens no network port:

```json
{ "mcpServers": { "perdeon": { "command": "perdeon", "args": ["mcp"] } } }
```

- [Command line reference](docs/CLI_REFERENCE.md): every command, the JSON format and the exit codes
- [MCP guide](docs/MCP_GUIDE.md): setup for Claude, Codex and Hermes Agent, all tools, security rules
- [Agent Skill](skills/perdeon/SKILL.md): teaches an agent to look first, preview a change, and touch only what was asked

## Privacy

Screen controls work offline, without accounts, telemetry or ads. Starting with 0.4, a manual or enabled automatic
check contacts GitHub Releases. Perdeon does not upload posters or settings. A poster cannot prevent screen
capture. Normal windows can cover it in standard mode. Quitting removes the poster.
[Privacy and security in detail](docs/PRIVACY_AND_SECURITY.md)

## Contributing and License

Reports from two real monitors help most at the moment. [Open an issue](https://github.com/efeerrim/perdeon/issues) with your
system and what happened, or read [how to contribute](CONTRIBUTING.md). Report a security problem as
[SECURITY.md](SECURITY.md) says.

[Architecture](docs/ARCHITECTURE.md) · [Settings file and migration](docs/CONFIG_MIGRATION.md) · [Packages and releases](docs/PACKAGING.md) · [Changelog](CHANGELOG.md)

Copyright (C) 2026 Efe Erim. Perdeon is free software under the [GNU General Public License](LICENSE), version 3 or any later
version, and comes without any warranty. Version 0.3.0-beta.1 was published under MIT or Apache-2.0 and keeps those licenses.
[Licenses of the parts used](THIRD_PARTY_LICENSES.md)
