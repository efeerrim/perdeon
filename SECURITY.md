# Security Policy

## Supported Versions

| Version | Supported |
|---|---|
| `0.3.x` (Universal platform branch) | Yes |
| `0.2.x` | Security fixes via upgrade to `0.3.x` |

## Threat Model & Honesty About Display Isolation

Perdeon is a local desktop display management and curtain utility. Please review [`docs/PRIVACY_AND_SECURITY.md`](docs/PRIVACY_AND_SECURITY.md) for the exact boundaries of each platform:

- **Not a kernel/cryptographic sandbox:** On Linux X11, any client connected to the same X server can inspect or raise windows; `protection_mode = "strict"` reduces accidental leaks (stray windows, dialogs, transition flashes) but is not a security boundary against malicious local code.
- **No network exposure by default:** Local IPC uses user-private Unix domain sockets (`0600` on Linux/macOS) or local-only Windows Named Pipes (`reject_remote_clients`), and `perdeon mcp` runs strictly over `stdin`/`stdout` with zero network listeners and zero arbitrary shell/filesystem execution tools.
- **Multi-user safety:** Process triggers filter by the current user/session by default (`match_current_user_only = true`) so another local user cannot trigger mirroring on your displays.
- The optional updater contacts GitHub Releases after a manual request or opt-in. Direct downloads require a developer-signed checksum list and GitHub asset digests. The user controls installation. Personal videos use separate FFmpeg processes.
- A daemon crash can uncover a poster display or leave mirroring active. See [failure boundaries](docs/PRIVACY_AND_SECURITY.md#5-video-and-failure-boundaries).
- **Normal user privileges:** Perdeon requires zero root/Administrator elevation, zero kernel drivers, and zero SIP disabling.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for suspected security vulnerabilities.

Instead, use GitHub's private vulnerability reporting feature on this repository (once public) or contact the project maintainer privately with:

1. A clear description of the issue and affected OS / display server (X11, Wayland compositor, Windows, macOS).
2. Minimal reproduction steps or proof-of-concept.
3. Any suggested remediation.

We aim to acknowledge reports within 72 hours and coordinate disclosure once a fix is available.
