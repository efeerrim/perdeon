use serde::{Deserialize, Serialize};

/// Honest runtime availability state of a platform capability.
/// Perdeon NEVER pretends an unsupported or permission-gated feature works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityState {
    Supported,
    Degraded,
    PermissionRequired,
    Unsupported,
}

impl CapabilityState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Degraded => "degraded",
            Self::PermissionRequired => "permission_required",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Single capability assessment entry with backend mechanism and remediation guidance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityEntry {
    pub state: CapabilityState,
    pub mechanism: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_hint: Option<String>,
}

impl CapabilityEntry {
    pub fn supported(mechanism: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            state: CapabilityState::Supported,
            mechanism: mechanism.into(),
            detail: detail.into(),
            action_hint: None,
        }
    }

    pub fn degraded(
        mechanism: impl Into<String>,
        detail: impl Into<String>,
        hint: Option<impl Into<String>>,
    ) -> Self {
        Self {
            state: CapabilityState::Degraded,
            mechanism: mechanism.into(),
            detail: detail.into(),
            action_hint: hint.map(Into::into),
        }
    }

    pub fn permission_required(
        mechanism: impl Into<String>,
        detail: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            state: CapabilityState::PermissionRequired,
            mechanism: mechanism.into(),
            detail: detail.into(),
            action_hint: Some(hint.into()),
        }
    }

    pub fn unsupported(
        mechanism: impl Into<String>,
        detail: impl Into<String>,
        hint: Option<impl Into<String>>,
    ) -> Self {
        Self {
            state: CapabilityState::Unsupported,
            mechanism: mechanism.into(),
            detail: detail.into(),
            action_hint: hint.map(Into::into),
        }
    }
}

/// Runtime OS permission entry (e.g., macOS Accessibility / Screen Recording).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionStatus {
    pub name: String,
    pub granted: bool,
    pub required_for: Vec<String>,
    pub instructions: String,
}

/// Detected display server / compositor environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayServerKind {
    LinuxX11,
    WaylandWlroots,
    WaylandKwin,
    WaylandMutter,
    WaylandCinnamon,
    WaylandGeneric,
    WindowsWin32,
    MacOsQuartz,
    Headless,
}

impl DisplayServerKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LinuxX11 => "linux-x11",
            Self::WaylandWlroots => "wayland-wlroots",
            Self::WaylandKwin => "wayland-kwin",
            Self::WaylandMutter => "wayland-mutter",
            Self::WaylandCinnamon => "wayland-cinnamon",
            Self::WaylandGeneric => "wayland-generic",
            Self::WindowsWin32 => "windows-win32",
            Self::MacOsQuartz => "macos-quartz",
            Self::Headless => "headless",
        }
    }
}

/// Complete runtime capability matrix exposed via CLI (`perdeon capabilities`), IPC, MCP, and GUI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformCapabilities {
    pub api_version: String,
    pub os: String,
    pub arch: String,
    pub display_server: DisplayServerKind,
    pub desktop_environment: String,
    pub is_xwayland: bool,
    pub monitor_discovery: CapabilityEntry,
    pub monitor_topology_and_id: CapabilityEntry,
    pub layout_change: CapabilityEntry,
    pub mirroring: CapabilityEntry,
    pub poster_surface: CapabilityEntry,
    pub window_layer_control: CapabilityEntry,
    pub pointer_confinement: CapabilityEntry,
    pub process_discovery: CapabilityEntry,
    pub session_events: CapabilityEntry,
    pub sleep_wake_events: CapabilityEntry,
    pub screen_lock_events: CapabilityEntry,
    pub hotplug_events: CapabilityEntry,
    pub snapshot_recovery: CapabilityEntry,
    pub autostart: CapabilityEntry,
    pub system_tray: CapabilityEntry,
    pub permissions: Vec<PermissionStatus>,
}

/// Pure classifier for Linux Wayland compositor family from environment variables.
pub fn classify_wayland_compositor(
    xdg_current_desktop: Option<&str>,
    hyprland_sig: Option<&str>,
    swaysock: Option<&str>,
    has_wlr_output_mgmt: bool,
) -> DisplayServerKind {
    if hyprland_sig.is_some_and(|s| !s.is_empty()) || swaysock.is_some_and(|s| !s.is_empty()) {
        return DisplayServerKind::WaylandWlroots;
    }
    let desk = xdg_current_desktop.unwrap_or_default().to_ascii_lowercase();
    if desk.contains("kde") || desk.contains("plasma") {
        DisplayServerKind::WaylandKwin
    } else if desk.contains("gnome") || desk.contains("ubuntu") {
        DisplayServerKind::WaylandMutter
    } else if desk.contains("cinnamon") {
        DisplayServerKind::WaylandCinnamon
    } else if has_wlr_output_mgmt
        || desk.contains("sway")
        || desk.contains("hyprland")
        || desk.contains("wayfire")
        || desk.contains("river")
        || desk.contains("labwc")
        || desk.contains("niri")
    {
        DisplayServerKind::WaylandWlroots
    } else {
        DisplayServerKind::WaylandGeneric
    }
}

/// Detailed runtime probe inputs used to construct an honest `PlatformCapabilities` report.
#[derive(Debug, Clone, Default)]
pub struct CapabilityProbe {
    pub is_xwayland: bool,
    pub has_xfixes: bool,
    pub has_layer_shell: bool,
    pub has_wlr_output_mgmt: bool,
    pub has_hyprland_ipc: bool,
    pub has_sway_ipc: bool,
    pub has_kscreen_doctor: bool,
    /// `kscreen-doctor` offers `output.<name>.mirror.<source>`; older ones ignore such a request.
    pub has_kscreen_mirror: bool,
    pub has_mutter_dbus: bool,
    pub has_gnome_curtain_ext: bool,
    /// Version of that extension if it is older than this program.
    pub outdated_gnome_curtain_ext: Option<String>,
}

/// Builds an accurate `PlatformCapabilities` report for a detected environment.
pub fn build_capabilities_for(
    display_server: DisplayServerKind,
    desktop_environment: String,
    is_xwayland: bool,
    has_xfixes: bool,
    has_layer_shell: bool,
    has_wlr_output_mgmt: bool,
    permissions: Vec<PermissionStatus>,
) -> PlatformCapabilities {
    let desk_lower = desktop_environment.to_ascii_lowercase();
    let probe = CapabilityProbe {
        is_xwayland,
        has_xfixes,
        has_layer_shell,
        has_wlr_output_mgmt,
        has_hyprland_ipc: desk_lower.contains("hyprland"),
        has_sway_ipc: desk_lower.contains("sway"),
        has_kscreen_doctor: display_server == DisplayServerKind::WaylandKwin,
        has_kscreen_mirror: display_server == DisplayServerKind::WaylandKwin,
        has_mutter_dbus: display_server == DisplayServerKind::WaylandMutter,
        has_gnome_curtain_ext: false,
        outdated_gnome_curtain_ext: None,
    };
    build_capabilities_with_probe(display_server, desktop_environment, &probe, permissions)
}

/// Builds a brutally honest `PlatformCapabilities` report directly from live runtime probes.
pub fn build_capabilities_with_probe(
    display_server: DisplayServerKind,
    desktop_environment: String,
    probe: &CapabilityProbe,
    permissions: Vec<PermissionStatus>,
) -> PlatformCapabilities {
    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();
    let is_xwayland = probe.is_xwayland;
    let has_xfixes = probe.has_xfixes;
    let has_layer_shell = probe.has_layer_shell;
    let has_wlr_output_mgmt = probe.has_wlr_output_mgmt;

    match display_server {
        DisplayServerKind::LinuxX11 => PlatformCapabilities {
            api_version: "1.0".into(),
            os,
            arch,
            display_server,
            desktop_environment,
            is_xwayland,
            monitor_discovery: CapabilityEntry::supported(
                "x11-randr-1.5",
                "Direct X11 RandR 1.5 output, CRTC, and mode enumeration",
            ),
            monitor_topology_and_id: CapabilityEntry::supported(
                "x11-randr-1.5",
                "Connector name, geometry, physical mm, and rotation tracking",
            ),
            layout_change: CapabilityEntry::supported(
                "x11-randr-set-crtc",
                "Direct RandR SetCrtcConfig with full CRTC/primary/screen-size rollback",
            ),
            mirroring: CapabilityEntry::supported(
                "x11-randr-clone",
                "Hardware CRTC clone layout matching primary resolution and rotation",
            ),
            poster_surface: CapabilityEntry::supported(
                "x11-pixmap-window",
                "Native borderless non-focusing X11 window backed by server-side Pixmap",
            ),
            window_layer_control: CapabilityEntry::supported(
                "ewmh-and-strict-guard",
                "Standard (_NET_WM_STATE_BELOW) and Strict (_NET_WM_STATE_ABOVE + stray-window guard; advisory on X11, not a kernel security boundary)",
            ),
            pointer_confinement: if has_xfixes {
                CapabilityEntry::supported(
                    "xfixes-5-one-way-barriers",
                    "Zero-CPU one-way XFixes pointer barriers with EnterNotify touch/tablet clamp",
                )
            } else {
                CapabilityEntry::degraded(
                    "x11-warp-polling",
                    "XFixes 5 pointer barriers unavailable; using 20 ms QueryPointer/WarpPointer fallback",
                    Some("Enable XFixes >= 5.0 extension on your X server for zero-CPU barriers"),
                )
            },
            process_discovery: CapabilityEntry::supported(
                "linux-procfs-delta-uid",
                "Delta-PID /proc scanner filtered to current effective UID",
            ),
            session_events: CapabilityEntry::supported(
                "dbus-and-local-ipc",
                "Local Unix socket IPC and org.freedesktop / tr.perdeon.PerDeon D-Bus session signals",
            ),
            sleep_wake_events: CapabilityEntry::supported(
                "systemd-logind-and-clock",
                "Conditional systemd-logind PrepareForSleep delay inhibitor with monotonic clock-jump fallback",
            ),
            screen_lock_events: CapabilityEntry::supported(
                "screensaver-dbus",
                "org.freedesktop.ScreenSaver and org.cinnamon.ScreenSaver ActiveChanged listeners",
            ),
            hotplug_events: CapabilityEntry::supported(
                "x11-randr-events",
                "Event-driven RandR ScreenChange/CrtcChange/OutputChange notifications",
            ),
            snapshot_recovery: CapabilityEntry::supported(
                "atomic-state-json",
                "Atomic state.json display snapshot restored automatically after SIGKILL/crash",
            ),
            autostart: CapabilityEntry::supported(
                "systemd-user-unit",
                "Idempotent systemd --user service and XDG .desktop launcher",
            ),
            system_tray: if cfg!(feature = "tray") {
                CapabilityEntry::supported(
                    "status-notifier-item",
                    "StatusNotifierItem tray icon plus optional Cinnamon panel applet",
                )
            } else {
                CapabilityEntry::degraded(
                    "optional-compile-feature",
                    "Compiled without `--features tray`; Cinnamon applet and CLI/GUI remain available",
                    Some("Build with `--features tray` to enable StatusNotifierItem tray icon"),
                )
            },
            permissions,
        },

        DisplayServerKind::WaylandWlroots => PlatformCapabilities {
            api_version: "1.0".into(),
            os,
            arch,
            display_server,
            desktop_environment,
            is_xwayland,
            monitor_discovery: if has_wlr_output_mgmt || probe.has_hyprland_ipc || probe.has_sway_ipc {
                CapabilityEntry::supported(
                    "zwlr-output-management-v1",
                    "Native wlroots output management / compositor IPC head and mode discovery",
                )
            } else {
                CapabilityEntry::degraded(
                    "wayland-wl-output",
                    "Basic wl_output v4 enumeration only",
                    Some("Use a compositor exposing zwlr_output_management_v1 (Sway, Hyprland, labwc, river)"),
                )
            },
            monitor_topology_and_id: if has_wlr_output_mgmt || probe.has_hyprland_ipc || probe.has_sway_ipc {
                CapabilityEntry::supported(
                    "zwlr-output-management-v1",
                    "Connector name, logical position, scale, and transform discovery",
                )
            } else {
                CapabilityEntry::degraded(
                    "wayland-wl-output",
                    "Limited to advertised wl_output metadata",
                    None::<&str>,
                )
            },
            layout_change: if has_wlr_output_mgmt || probe.has_hyprland_ipc || probe.has_sway_ipc {
                CapabilityEntry::supported(
                    if probe.has_hyprland_ipc {
                        "hyprland-ipc"
                    } else if probe.has_sway_ipc {
                        "sway-ipc"
                    } else {
                        "zwlr-output-management-v1"
                    },
                    "Compositor output layout configuration via native Wayland protocol or compositor IPC",
                )
            } else {
                CapabilityEntry::unsupported(
                    "compositor-protocol-missing",
                    "No zwlr_output_management_v1, Hyprland IPC, or Sway IPC socket available",
                    None::<&str>,
                )
            },
            mirroring: if probe.has_hyprland_ipc {
                CapabilityEntry::supported(
                    "hyprland-mirror-ipc",
                    "Native Hyprland IPC output mirroring (`eval hl.monitor({... mirror = <primary>})`, or `keyword monitor ...,mirror,<primary>` on versions with the older configuration format)",
                )
            } else {
                CapabilityEntry::unsupported(
                    "wlroots-no-mirror-protocol",
                    "Sway and generic zwlr_output_management_v1 do not expose a native output mirroring API",
                    Some("Hardware output mirroring on wlroots is currently only supported natively on Hyprland"),
                )
            },
            poster_surface: if has_layer_shell {
                CapabilityEntry::supported(
                    "zwlr-layer-shell-v1",
                    "Native per-output Wayland layer-shell surface with SHM buffer",
                )
            } else {
                CapabilityEntry::unsupported(
                    "zwlr-layer-shell-v1",
                    "Compositor did not advertise zwlr_layer_shell_v1",
                    Some("Run under a layer-shell capable compositor (Sway, Hyprland, labwc, KDE KWin)"),
                )
            },
            window_layer_control: if has_layer_shell {
                CapabilityEntry::supported(
                    "zwlr-layer-shell-v1",
                    "Standard uses Background/Bottom layer; Strict uses Top/Overlay layer per output",
                )
            } else {
                CapabilityEntry::unsupported(
                    "zwlr-layer-shell-v1",
                    "Layer control requires zwlr_layer_shell_v1",
                    None::<&str>,
                )
            },
            pointer_confinement: CapabilityEntry::unsupported(
                "wayland-security-model",
                "Wayland intentionally forbids global pointer confinement/warping across arbitrary surfaces by design",
                Some("Global pointer confinement is not exposed by Wayland protocols; Perdeon does not bypass compositor security"),
            ),
            process_discovery: CapabilityEntry::supported(
                "linux-procfs-delta-uid",
                "Delta-PID /proc scanner filtered to current effective UID",
            ),
            session_events: CapabilityEntry::supported("dbus-and-local-ipc", "Local Unix socket IPC and D-Bus"),
            sleep_wake_events: CapabilityEntry::supported("systemd-logind", "Conditional systemd-logind PrepareForSleep"),
            screen_lock_events: CapabilityEntry::supported("screensaver-dbus", "Freedesktop / GNOME / Cinnamon ScreenSaver D-Bus listeners"),
            hotplug_events: CapabilityEntry::degraded(
                "wayland-topology-polling",
                "2 s topology reconciliation polling (not push-driven compositor hotplug callbacks)",
                None::<&str>,
            ),
            snapshot_recovery: CapabilityEntry::supported("atomic-state-json", "Atomic state.json recovery"),
            autostart: CapabilityEntry::supported("systemd-user-unit", "systemd --user service"),
            system_tray: if cfg!(feature = "tray") {
                CapabilityEntry::degraded(
                    "status-notifier-item",
                    "Requires a Wayland status bar supporting StatusNotifierItem (e.g. Waybar)",
                    None::<&str>,
                )
            } else {
                CapabilityEntry::unsupported(
                    "optional-compile-feature",
                    "Compiled without `--features tray`",
                    Some("Build with `--features tray` to enable StatusNotifierItem tray icon"),
                )
            },
            permissions,
        },

        DisplayServerKind::WaylandKwin => PlatformCapabilities {
            api_version: "1.0".into(),
            os,
            arch,
            display_server,
            desktop_environment,
            is_xwayland,
            monitor_discovery: if probe.has_kscreen_doctor || has_wlr_output_mgmt {
                CapabilityEntry::supported(
                    "kwin-kscreen-doctor",
                    "KDE KWin/KScreen display enumeration via kscreen-doctor -j",
                )
            } else {
                CapabilityEntry::degraded(
                    "wayland-wl-output",
                    "kscreen-doctor not found; falling back to basic wl_output discovery",
                    Some("Install kscreen (`kscreen-doctor`) for layout control on KDE Plasma"),
                )
            },
            monitor_topology_and_id: if probe.has_kscreen_doctor || has_wlr_output_mgmt {
                CapabilityEntry::supported(
                    "kwin-kscreen",
                    "Connector name, logical coordinates, scale, and rotation",
                )
            } else {
                CapabilityEntry::degraded("wayland-wl-output", "Limited to wl_output metadata", None::<&str>)
            },
            layout_change: if probe.has_kscreen_doctor {
                CapabilityEntry::supported(
                    "kscreen-doctor",
                    "KDE KScreen output layout configuration",
                )
            } else {
                CapabilityEntry::unsupported(
                    "kscreen-doctor-missing",
                    "kscreen-doctor CLI not found in PATH",
                    Some("Install `kscreen` package on KDE Plasma"),
                )
            },
            mirroring: if probe.has_kscreen_mirror {
                CapabilityEntry::degraded(
                    "kscreen-doctor-mirror",
                    "Uses `kscreen-doctor output.<name>.mirror.<primary>`; KWin remembers the mirrored layout itself, so it outlives the session until Perdeon or the user separates the outputs",
                    None::<&str>,
                )
            } else if probe.has_kscreen_doctor {
                CapabilityEntry::unsupported(
                    "kscreen-doctor-without-mirror",
                    "The installed kscreen-doctor has no `output.<name>.mirror.<source>` setting",
                    Some("Use a newer KDE Plasma: `kscreen-doctor --help` must list `.mirror.` (6.8.4 has it, 6.3.6 does not), or mirror from System Settings"),
                )
            } else {
                CapabilityEntry::unsupported(
                    "kscreen-doctor-missing",
                    "kscreen-doctor not installed",
                    None::<&str>,
                )
            },
            poster_surface: if has_layer_shell {
                CapabilityEntry::supported(
                    "zwlr-layer-shell-v1",
                    "Native KWin zwlr_layer_shell_v1 per-output poster surface",
                )
            } else {
                CapabilityEntry::unsupported(
                    "zwlr-layer-shell-v1-missing",
                    "Compositor did not advertise zwlr_layer_shell_v1 and no xdg-toplevel curtain fallback is implemented",
                    None::<&str>,
                )
            },
            window_layer_control: if has_layer_shell {
                CapabilityEntry::supported("zwlr-layer-shell-v1", "KWin layer-shell Background/Top layers")
            } else {
                CapabilityEntry::unsupported("zwlr-layer-shell-v1-missing", "Layer control requires zwlr_layer_shell_v1", None::<&str>)
            },
            pointer_confinement: CapabilityEntry::unsupported(
                "wayland-security-model",
                "KWin Wayland does not permit global client pointer barriers across outputs",
                None::<&str>,
            ),
            process_discovery: CapabilityEntry::supported("linux-procfs-delta-uid", "Delta-PID /proc + UID filter"),
            session_events: CapabilityEntry::supported("dbus-and-local-ipc", "Local IPC + D-Bus"),
            sleep_wake_events: CapabilityEntry::supported("systemd-logind", "systemd-logind PrepareForSleep"),
            screen_lock_events: CapabilityEntry::supported("screensaver-dbus", "org.freedesktop.ScreenSaver"),
            hotplug_events: CapabilityEntry::degraded(
                "wayland-topology-polling",
                "2 s topology reconciliation polling",
                None::<&str>,
            ),
            snapshot_recovery: CapabilityEntry::supported("atomic-state-json", "Atomic state.json recovery"),
            autostart: CapabilityEntry::supported("systemd-user-unit", "systemd --user service"),
            system_tray: if cfg!(feature = "tray") {
                CapabilityEntry::supported("status-notifier-item", "KDE Plasma native StatusNotifierItem tray icon")
            } else {
                CapabilityEntry::unsupported("optional-compile-feature", "Compiled without `--features tray`", Some("Build with `--features tray`"))
            },
            permissions,
        },

        DisplayServerKind::WaylandMutter => PlatformCapabilities {
            api_version: "1.0".into(),
            os,
            arch,
            display_server,
            desktop_environment,
            is_xwayland,
            monitor_discovery: if probe.has_mutter_dbus {
                CapabilityEntry::supported(
                    "gnome-mutter-displayconfig-dbus",
                    "org.gnome.Mutter.DisplayConfig GetCurrentState",
                )
            } else {
                CapabilityEntry::degraded(
                    "wayland-wl-output",
                    "org.gnome.Mutter.DisplayConfig unavailable; falling back to basic wl_output",
                    None::<&str>,
                )
            },
            monitor_topology_and_id: if probe.has_mutter_dbus {
                CapabilityEntry::supported(
                    "gnome-mutter-displayconfig-dbus",
                    "Connector, logical monitor coordinates, transform, and scale",
                )
            } else {
                CapabilityEntry::degraded("wayland-wl-output", "Limited to wl_output metadata", None::<&str>)
            },
            layout_change: if probe.has_mutter_dbus {
                CapabilityEntry::supported(
                    "gnome-mutter-displayconfig-dbus",
                    "org.gnome.Mutter.DisplayConfig ApplyMonitorsConfig (temporary method=1)",
                )
            } else {
                CapabilityEntry::unsupported(
                    "gnome-mutter-dbus-missing",
                    "org.gnome.Mutter.DisplayConfig is unavailable on session D-Bus",
                    None::<&str>,
                )
            },
            mirroring: if probe.has_mutter_dbus {
                CapabilityEntry::supported(
                    "gnome-mutter-displayconfig-dbus",
                    "Logical monitor sharing via ApplyMonitorsConfig with common-mode selection",
                )
            } else {
                CapabilityEntry::unsupported("gnome-mutter-dbus-missing", "Mutter DisplayConfig unavailable", None::<&str>)
            },
            poster_surface: if has_layer_shell {
                CapabilityEntry::supported("zwlr-layer-shell-v1", "Layer-shell surface")
            } else if let Some(version) = &probe.outdated_gnome_curtain_ext {
                CapabilityEntry::degraded(
                    "gnome-shell-extension",
                    format!("The Perdeon GNOME Shell extension in use has version {version} and is older than this Perdeon"),
                    Some("Copy contrib/gnome-shell-extension/perdeon-curtain@perdeon.dev again, then sign out and back in"),
                )
            } else if probe.has_gnome_curtain_ext {
                CapabilityEntry::supported(
                    "gnome-shell-extension",
                    "Optional Perdeon Curtain Bridge GNOME Shell extension (tr.perdeon.GnomeCurtain) active on session D-Bus",
                )
            } else {
                CapabilityEntry::unsupported(
                    "zwlr-layer-shell-v1-missing",
                    "GNOME Mutter does not implement zwlr_layer_shell_v1 and the optional Perdeon GNOME Shell extension is not enabled",
                    Some("Install contrib/gnome-shell-extension/perdeon-curtain@perdeon.dev on GNOME 45+, or use X11 / a zwlr_layer_shell_v1 Wayland compositor"),
                )
            },
            window_layer_control: if has_layer_shell {
                CapabilityEntry::supported("zwlr-layer-shell-v1", "Layer-shell layers")
            } else if probe.has_gnome_curtain_ext {
                CapabilityEntry::supported(
                    "gnome-shell-extension",
                    "GNOME Shell backgroundGroup (Standard) and uiGroup top layer (Strict) via optional extension",
                )
            } else {
                CapabilityEntry::unsupported(
                    "mutter-policy",
                    "Mutter does not implement zwlr_layer_shell_v1 or allow arbitrary client layer pinning without the optional GNOME Shell extension",
                    Some("Enable the optional perdeon-curtain@perdeon.dev GNOME Shell extension, or use X11 / a layer-shell Wayland compositor"),
                )
            },
            pointer_confinement: CapabilityEntry::unsupported(
                "wayland-security-model",
                "GNOME Mutter Wayland prohibits global client pointer barriers across outputs",
                None::<&str>,
            ),
            process_discovery: CapabilityEntry::supported("linux-procfs-delta-uid", "Delta-PID /proc + UID filter"),
            session_events: CapabilityEntry::supported("dbus-and-local-ipc", "Local IPC + D-Bus"),
            sleep_wake_events: CapabilityEntry::supported("systemd-logind", "systemd-logind PrepareForSleep"),
            screen_lock_events: CapabilityEntry::supported("screensaver-dbus", "org.gnome.ScreenSaver / Freedesktop"),
            hotplug_events: CapabilityEntry::degraded(
                "wayland-topology-polling",
                "2 s topology reconciliation polling (MonitorsChanged D-Bus signal not yet subscribed)",
                None::<&str>,
            ),
            snapshot_recovery: CapabilityEntry::supported("atomic-state-json", "Atomic state.json recovery"),
            autostart: CapabilityEntry::supported("systemd-user-unit", "systemd --user service"),
            system_tray: CapabilityEntry::degraded(
                "appindicator-extension",
                "Requires `--features tray` and a GNOME AppIndicator/KStatusNotifierItem shell extension",
                None::<&str>,
            ),
            permissions,
        },

        DisplayServerKind::WaylandCinnamon | DisplayServerKind::WaylandGeneric => PlatformCapabilities {
            api_version: "1.0".into(),
            os,
            arch,
            display_server,
            desktop_environment,
            is_xwayland,
            monitor_discovery: if has_wlr_output_mgmt {
                CapabilityEntry::supported("zwlr-output-management-v1", "wlroots output discovery")
            } else {
                CapabilityEntry::degraded(
                    "wayland-wl-output",
                    "Basic wl_output enumeration only; compositor does not expose layout management protocol",
                    Some("Use X11 session (e.g. Cinnamon X11) or a wlroots/KDE/GNOME Wayland compositor for layout control"),
                )
            },
            monitor_topology_and_id: if has_wlr_output_mgmt {
                CapabilityEntry::supported("zwlr-output-management-v1", "Connector, position, scale, and transform")
            } else {
                CapabilityEntry::degraded(
                    "wayland-wl-output",
                    "Limited to advertised wl_output metadata",
                    None::<&str>,
                )
            },
            layout_change: if has_wlr_output_mgmt {
                CapabilityEntry::supported("zwlr-output-management-v1", "wlroots output configuration")
            } else {
                CapabilityEntry::unsupported(
                    "compositor-protocol-missing",
                    "Compositor exposes neither zwlr_output_management_v1, KScreen, nor Mutter DisplayConfig",
                    Some("Switch to X11 or a supported Wayland compositor for layout switching"),
                )
            },
            mirroring: CapabilityEntry::unsupported(
                "compositor-protocol-missing",
                "No supported display-mirroring API exposed by this Wayland compositor",
                None::<&str>,
            ),
            poster_surface: if has_layer_shell {
                CapabilityEntry::supported("zwlr-layer-shell-v1", "Layer-shell surface")
            } else {
                CapabilityEntry::unsupported(
                    "zwlr-layer-shell-v1-missing",
                    "Compositor did not advertise zwlr_layer_shell_v1 and no xdg-toplevel poster curtain fallback is implemented",
                    Some("Use X11 or a zwlr_layer_shell_v1 compositor for secondary poster curtains"),
                )
            },
            window_layer_control: if has_layer_shell {
                CapabilityEntry::supported("zwlr-layer-shell-v1", "Layer-shell Background/Top layers")
            } else {
                CapabilityEntry::unsupported("compositor-policy", "Layer shell unavailable", None::<&str>)
            },
            pointer_confinement: CapabilityEntry::unsupported("wayland-security-model", "Global pointer confinement is not supported on Wayland", None::<&str>),
            process_discovery: CapabilityEntry::supported("linux-procfs-delta-uid", "Delta-PID /proc + UID filter"),
            session_events: CapabilityEntry::supported("dbus-and-local-ipc", "Local IPC + D-Bus"),
            sleep_wake_events: CapabilityEntry::supported("systemd-logind", "systemd-logind PrepareForSleep"),
            screen_lock_events: CapabilityEntry::supported("screensaver-dbus", "Freedesktop / Cinnamon ScreenSaver"),
            hotplug_events: CapabilityEntry::degraded("wayland-topology-polling", "2 s topology reconciliation polling", None::<&str>),
            snapshot_recovery: CapabilityEntry::supported("atomic-state-json", "Atomic state.json recovery"),
            autostart: CapabilityEntry::supported("systemd-user-unit", "systemd --user service"),
            system_tray: CapabilityEntry::degraded("status-notifier-item", "Optional `--features tray`", None::<&str>),
            permissions,
        },

        DisplayServerKind::WindowsWin32 => PlatformCapabilities {
            api_version: "1.0".into(),
            os,
            arch,
            display_server,
            desktop_environment,
            is_xwayland: false,
            monitor_discovery: CapabilityEntry::supported(
                "win32-displayconfig-ccd",
                "QueryDisplayConfig + EnumDisplayMonitors (Windows 10 build 14393+ / Windows 11)",
            ),
            monitor_topology_and_id: CapabilityEntry::supported(
                "win32-displayconfig-ccd",
                "Adapter/target IDs, Per-Monitor V2 DPI (1703+) / V1 fallback (1607), geometry, rotation, refresh rate",
            ),
            layout_change: CapabilityEntry::supported(
                "win32-setdisplayconfig",
                "SetDisplayConfig (CCD API) running in interactive user session (no admin required)",
            ),
            mirroring: CapabilityEntry::supported(
                "win32-setdisplayconfig-clone",
                "Mirrors all displays at once (SDC_TOPOLOGY_CLONE); refused while a working display outside poster_outputs is on or a connected display is off",
            ),
            poster_surface: CapabilityEntry::supported(
                "win32-layered-borderless-hwnd",
                "Native WS_POPUP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW poster surface",
            ),
            window_layer_control: CapabilityEntry::supported(
                "win32-zorder",
                "Standard (HWND_BOTTOM) and Strict (HWND_TOPMOST) without stealing focus",
            ),
            pointer_confinement: CapabilityEntry::supported(
                "win32-clipcursor",
                "ClipCursor on allowed bounds (re-asserted every 250 ms; non-contiguous multi-monitor layouts fall back safely to primary)",
            ),
            process_discovery: CapabilityEntry::supported(
                "win32-toolhelp32",
                "CreateToolhelp32Snapshot filtered to active user session",
            ),
            session_events: CapabilityEntry::supported(
                "win32-named-pipe-ipc",
                "Local-only user-scoped Windows Named Pipe IPC",
            ),
            sleep_wake_events: CapabilityEntry::supported(
                "win32-wm-powerbroadcast",
                "WM_POWERBROADCAST (PBT_APMSUSPEND / PBT_APMRESUMEAUTOMATIC)",
            ),
            screen_lock_events: CapabilityEntry::supported(
                "win32-wts-session-notify",
                "WTSRegisterSessionNotification (WTS_SESSION_LOCK / WTS_SESSION_UNLOCK)",
            ),
            hotplug_events: CapabilityEntry::supported(
                "win32-wm-displaychange",
                "WM_DISPLAYCHANGE message loop on hidden top-level host window",
            ),
            snapshot_recovery: CapabilityEntry::supported(
                "atomic-state-json",
                "Atomic %LOCALAPPDATA%\\Perdeon\\state\\state.json recovery",
            ),
            autostart: CapabilityEntry::supported(
                "win32-hkcu-run",
                "Per-user HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run (no admin, avoids Session 0)",
            ),
            system_tray: CapabilityEntry::supported(
                "win32-shell-notify-icon",
                "Native Windows taskbar notification icon (Shell_NotifyIconW) with Poster/Mirror/Auto/Settings/Quit menu and TaskbarCreated recovery",
            ),
            permissions,
        },

        DisplayServerKind::MacOsQuartz => {
            let has_ax = permissions
                .iter()
                .find(|p| p.name == "accessibility")
                .is_some_and(|p| p.granted);
            PlatformCapabilities {
                api_version: "1.0".into(),
                os,
                arch,
                display_server,
                desktop_environment,
                is_xwayland: false,
                monitor_discovery: CapabilityEntry::supported(
                    "macos-coregraphics",
                    "CGGetOnlineDisplayList + CGDisplayBounds + CGDisplayCopyDisplayMode (macOS 12+ Apple Silicon & Intel)",
                ),
                monitor_topology_and_id: CapabilityEntry::supported(
                    "macos-coregraphics",
                    "CGDirectDisplayID, Retina backing scale factor, logical bounds, rotation",
                ),
                layout_change: CapabilityEntry::supported(
                    "macos-coregraphics-transaction",
                    "CGBeginDisplayConfiguration / CGConfigureDisplayOrigin / CGCompleteDisplayConfiguration (primary anchored at 0,0)",
                ),
                mirroring: CapabilityEntry::supported(
                    "macos-coregraphics-mirror",
                    "CGConfigureDisplayMirrorOfDisplay hardware display mirroring (public API, no SIP changes)",
                ),
                poster_surface: CapabilityEntry::supported(
                    "macos-appkit-nspanel",
                    "Non-activating borderless NSPanel spanning all Spaces hosted on the main-thread NSApplication Accessory loop",
                ),
                window_layer_control: CapabilityEntry::supported(
                    "macos-window-level",
                    "Standard (CGWindowLevelForKey desktop icons+1) and Strict (screen saver-1, above the Dock, the menu bar and notifications) non-activating window levels",
                ),
                pointer_confinement: if has_ax {
                    CapabilityEntry::supported(
                        "macos-cgeventtap",
                        "Strict guard: a CGEventTap on the main CFRunLoop lets no movement onto a poster (Accessibility granted). general.pointer_guard = \"standard\" puts the pointer back instead",
                    )
                } else {
                    CapabilityEntry::supported(
                        "macos-pointer-return",
                        "Standard guard: NSEvent monitor + CGWarpMouseCursorPosition put the pointer back within milliseconds, so it can show up on a poster for a moment. Needs no permission. The strict guard (general.pointer_guard = \"strict\") needs Accessibility",
                    )
                },
                process_discovery: CapabilityEntry::supported(
                    "macos-libproc-uid",
                    "libproc proc_listallpids + PROC_PIDTBSDINFO filtered to current effective UID",
                ),
                session_events: CapabilityEntry::supported(
                    "unix-socket-ipc",
                    "User-private Unix domain socket IPC (0600)",
                ),
                sleep_wake_events: CapabilityEntry::supported(
                    "macos-nsworkspace-notifications",
                    "NSWorkspaceWillSleepNotification and NSWorkspaceDidWakeNotification observers on main thread",
                ),
                screen_lock_events: CapabilityEntry::supported(
                    "macos-distributed-notifications",
                    "NSDistributedNotificationCenter com.apple.screenIsLocked / com.apple.screenIsUnlocked observers",
                ),
                hotplug_events: CapabilityEntry::supported(
                    "macos-cgdisplay-reconfig-callback",
                    "CGDisplayRegisterReconfigurationCallback display hotplug and reconfiguration listener",
                ),
                snapshot_recovery: CapabilityEntry::supported(
                    "atomic-state-json",
                    "Atomic ~/Library/Application Support/Perdeon/state/state.json recovery",
                ),
                autostart: CapabilityEntry::supported(
                    "macos-launchagent",
                    "User LaunchAgent plist (~/Library/LaunchAgents/io.perdeon.agent.plist)",
                ),
                system_tray: CapabilityEntry::supported(
                    "macos-nsstatusitem",
                    "Native macOS menu bar NSStatusItem with Poster/Mirror/Auto/Settings/Quit controls",
                ),
                permissions,
            }
        }

        DisplayServerKind::Headless => PlatformCapabilities {
            api_version: "1.0".into(),
            os,
            arch,
            display_server,
            desktop_environment,
            is_xwayland: false,
            monitor_discovery: CapabilityEntry::unsupported("headless", "No active graphical display session detected", Some("Run inside a desktop session (X11, Wayland, Windows, or macOS)")),
            monitor_topology_and_id: CapabilityEntry::unsupported("headless", "No graphical display server", None::<&str>),
            layout_change: CapabilityEntry::unsupported("headless", "No graphical display server", None::<&str>),
            mirroring: CapabilityEntry::unsupported("headless", "No graphical display server", None::<&str>),
            poster_surface: CapabilityEntry::unsupported("headless", "No graphical display server", None::<&str>),
            window_layer_control: CapabilityEntry::unsupported("headless", "No graphical display server", None::<&str>),
            pointer_confinement: CapabilityEntry::unsupported("headless", "No graphical display server", None::<&str>),
            process_discovery: CapabilityEntry::supported("os-process-list", "Local process discovery works headless"),
            session_events: CapabilityEntry::supported("local-ipc", "Local IPC works headless"),
            sleep_wake_events: CapabilityEntry::degraded("clock-fallback", "Monotonic clock jump fallback only", None::<&str>),
            screen_lock_events: CapabilityEntry::unsupported("headless", "No desktop screensaver", None::<&str>),
            hotplug_events: CapabilityEntry::unsupported("headless", "No graphical display server", None::<&str>),
            snapshot_recovery: CapabilityEntry::supported("atomic-state-json", "Atomic state.json recovery"),
            autostart: CapabilityEntry::degraded("manual", "Service unit can be generated offline", None::<&str>),
            system_tray: CapabilityEntry::unsupported("headless", "No desktop tray", None::<&str>),
            permissions,
        },
    }
}
