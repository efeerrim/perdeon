# Known Limitations of 0.4.0-beta.1

[Türkçe](KNOWN_LIMITATIONS.tr.md) · What each system can do is in the [platform matrix](PLATFORM_MATRIX.md).

## All systems

- Windows may warn about an unknown publisher. On macOS, the signed DMG and app passed Gatekeeper on
  Apple Silicon. First launch after a browser download on a clean Mac and physical Intel testing remain
  unverified. [Verify before opening](INSTALLATION.md#before-the-first-start).
- Update checks need the system curl. Direct downloads require GitHub digests and a developer-signed
  checksum list. The installer only runs when you start it. Use your package manager for managed copies.
- Packages include the video tools or require them through the package manager. Codecs vary by distribution.
  The output frame budget is 4096 × 2160 pixels. Hardware decoding depends on the platform and driver.
- On a service crash the watchdog tries to return to manual poster mode. A strict X11 curtain has a separate
  black window behind it. GNOME bridge 1.4 holds black for up to two seconds on a strict secondary screen.
  Other backends can show the desktop during recovery. Killing the process group or compositor can remove
  protection. If exposure would cause harm, lock the OS or disconnect the display.
- After an unexpected restart, Linux can recognize a moved dock display by its EDID. A missing, ambiguous or
  reused serial can prevent reliable identification. Confirm which display is private before sharing.
- Screen readers do not see the window yet. The keyboard works everywhere.
- Mirroring can persist after a crash, even during recovery. Confirm that sharing stopped on the real screen.
  The poster cannot block recording, and system alerts can appear over it even in strict mode.

## Linux Wayland

- The pointer cannot be kept off the poster screen. Wayland does not allow it.
- GNOME needs the bundled Curtain Bridge 1.4 for moving posters. Older versions only show the first frame.
- KDE Plasma shares the screen only in versions whose `kscreen-doctor` can mirror (6.8.4 can, 6.3.6 cannot).
- Sway and similar desktops show the poster but cannot share the screen. Hyprland can do both.
- Cinnamon on Wayland can do neither. Use its X11 session.

## Windows

- Sharing works only with all connected screens at once. It is refused while one of them is switched off or is not a poster screen.
- If watchdog recovery fails, press `Windows + P` and choose *Extend* to end mirroring manually.
- If a TV is switched off before sharing ends, Windows can mirror again when the TV is back on.

## macOS

- The pointer can briefly appear on the poster. The stricter guard in Advanced settings needs Accessibility.
  macOS may ask for permission again when an ad hoc build is replaced. Display control uses CoreGraphics.
  Perdeon does not record your screen.
- With the poster screen arranged below yours, macOS moves the Dock there, behind the poster. Arrange it beside or above.
- Checking running applications for triggers has an idle cost. Moving posters also use processor time.
- Sharing the screen has not been tried on a Mac with two real screens.

Rarer cases are in the [changelog](../CHANGELOG.md#known-limits) and the [backlog](BACKLOG.md).
