# Backlog after 0.3.0-beta.2

Defects and rough edges that are known and were left for a later version. None of them loses settings, opens a
security hole, crashes Perdeon or leaves the screens dark. What users should know is also listed under *Known limits* in
[`CHANGELOG.md`](../CHANGELOG.md).

## Found in the virtual machines
- **KDE Plasma, signing in again within about a second of signing out:** the service does not start with the new session.
- **`perdeon install-user` on Linux** writes the service file but does not enable it; the window does both.
- **Sharing on GNOME** uses the largest resolution both screens know, not always the best one for the main screen
  (`find_common_mutter_resolution` in `src/platform/wayland/compositors.rs`).
- **`standard` protection on Windows and GNOME:** the taskbar or the overview can cover the poster. New setups use `strict`;
  settings from before keep what they had.
- **macOS:** builds without a Developer ID lose the Accessibility permission with every update. The standard pointer guard takes over until it is given again.
- **macOS:** with the poster screen arranged below the working one, macOS keeps the Dock on it, behind the poster. The window could say so.
- **macOS:** the service uses about 2 to 3% of one core all the time, mostly for the list of running programs it reads twice a second (`triggers.poll_ms`). `NSWorkspace` could report new programs instead.

## Display layout
- **Another monitor on the same connector:** it is taken for the previous one and moved to its place. Compare size and
  modes, or the EDID, before a recorded place is used (`returned_outputs` in `src/modes.rs`). A layout that is put back
  can then also start away from 0,0.
- **Start after a session that ended in a mirror:** if one of the monitors is gone, a valid extended layout is arranged
  again. An unplugged monitor should not count as a sign of a mirror that is left over (`load_saved_state`).
- **Laptop without a marked primary, `primary = "auto"`:** docked with a closed lid, then used with a projector on the
  same connector without a restart of Perdeon, the projector can be taken for the main monitor. Setting
  `general.primary` avoids it.
- **Quitting from a mirror:** a monitor that was replugged during the mirror can keep the low resolution of the mirror.
- **Restore that fails when a mirror ends:** the displays are extended, but the failure is not reported
  (`restore_original`).
- **Two poster displays that mirrored each other** are side by side in poster mode after a mirror and a pair again only
  after quitting.
- **Rare combinations with a crash or a very slow display server:** about 1 in 10,000 random sequences of the model test
  break one of its rules.

## The window

- **English window, advanced settings:** *External session timeout* shows its value as "0 dk" instead of "0 min". The unit is
  written in Turkish for both languages (`src/gui/advanced.rs`, `.suffix(" dk")`). For the next version.
- Screen readers do not see the window yet. Every control already has a name and a state; the toolkit's `accesskit` feature is off, because it needs a test with real screen readers on each system. The keyboard works everywhere.

## Windows
- **Three displays, one of them duplicated with the main one in the Windows settings:** after a mirror the poster may
  stay away from the third display, and the layout is requested again about once a minute.
- **TV switched off before the mirror ends:** Windows can bring the mirror back when the TV is on again while Perdeon is
  not running, and Perdeon then takes it for the user's own layout. The user's partial duplicate can be lost in the same
  way.
- **No restart after a crash.**

## macOS
- A pair of displays that mirrored each other before Perdeon started is probably not put back. This needs a real Mac.

## Command line and pictures
- `perdeon reload` and *Save & Apply* do not mention a poster picture that was removed after it had been configured.
- A picture on a server that needs more than 2 seconds for its first answer makes the daemon refuse the change.
- After a refused rollback, the hint suggests `config rollback`, which changes nothing then. The kept file is the way back.

## GNOME
- The old artwork can stay for up to about 2.5 seconds after a change.
- An extension from before 1.3 keeps working until the next sign-in: windows can stay behind a strict poster after sharing
  (1.3 moves them to the main screen), and with 1.1 two running instances remove each other's curtains.
