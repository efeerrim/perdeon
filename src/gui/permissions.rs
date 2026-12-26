//! What the operating system wants the user to allow before a feature works.

use crate::core::capabilities::{CapabilityState, DisplayServerKind, PlatformCapabilities};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GnomeExtension {
    Missing,
    /// Copied, but GNOME loads it only at the next login.
    AfterLogin,
    /// Works, but this program brings a newer one.
    Outdated,
    Active,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Permissions {
    /// macOS Accessibility, which only the strict pointer guard needs. `None` elsewhere.
    pub accessibility: Option<bool>,
    /// The extension that shows the poster on GNOME with Wayland. `None` elsewhere.
    pub gnome: Option<GnomeExtension>,
}

impl Permissions {
    pub fn read(caps: &PlatformCapabilities) -> Self {
        Self {
            accessibility: accessibility(),
            gnome: gnome(caps),
        }
    }

    /// Whether the setup has something to ask for.
    pub fn needs_setup(self) -> bool {
        self.gnome.is_some_and(|g| g != GnomeExtension::Active)
    }
}

#[cfg(target_os = "macos")]
fn accessibility() -> Option<bool> {
    Some(perdeon_native::macos::is_accessibility_trusted())
}

#[cfg(not(target_os = "macos"))]
fn accessibility() -> Option<bool> {
    None
}

fn gnome(caps: &PlatformCapabilities) -> Option<GnomeExtension> {
    if caps.display_server != DisplayServerKind::WaylandMutter {
        return None;
    }
    let state = caps.poster_surface.state;
    if state == CapabilityState::Supported {
        return Some(GnomeExtension::Active);
    }
    let shows_posters = state == CapabilityState::Degraded;
    Some(
        match (shows_posters, crate::service::gnome_extension_is_current()) {
            // The newer one takes over at the next login. Nothing is missing until then.
            (true, true) => GnomeExtension::Active,
            (true, false) => GnomeExtension::Outdated,
            (false, true) => GnomeExtension::AfterLogin,
            (false, false) => GnomeExtension::Missing,
        },
    )
}

/// Asks macOS for the Accessibility permission and opens the place where the user grants it.
///
/// The question alone is not enough. macOS does not repeat it after it was turned down, and since
/// 27.3 it only notes who asked. An entry of an earlier Perdeon that was signed differently stays
/// switched on without any effect, so Perdeon first drops its own entry, which grants nothing.
/// The user decides in the settings.
#[cfg(target_os = "macos")]
pub fn ask_for_accessibility() -> Result<(), String> {
    if perdeon_native::macos::is_accessibility_trusted() {
        return Ok(());
    }
    let _ = std::process::Command::new("/usr/bin/tccutil")
        .args(["reset", "Accessibility", "io.perdeon.app"])
        .output();
    let _ = perdeon_native::macos::check_accessibility_with_prompt(true);
    open_accessibility_settings()
}

/// Opens the place in the system settings where the permission is switched on.
#[cfg(target_os = "macos")]
pub fn open_accessibility_settings() -> Result<(), String> {
    let output = std::process::Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .output()
        .map_err(|err| err.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn ask_for_accessibility() -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn open_accessibility_settings() -> Result<(), String> {
    Ok(())
}

/// Whether the user has to add Perdeon with a + button instead of switching it on in a list.
pub fn is_added_by_hand() -> bool {
    #[cfg(target_os = "macos")]
    return perdeon_native::macos::permission_is_an_override();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Asks GNOME to sign the user out. GNOME shows its own question first.
pub fn sign_out() {
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("gnome-session-quit")
        .arg("--logout")
        .spawn();
}

/// macOS runs a downloaded app from a temporary place until it is moved. Permissions and the start
/// at login would be lost with that place.
pub fn must_move_to_applications() -> bool {
    cfg!(target_os = "macos")
        && std::env::current_exe().is_ok_and(|exe| {
            let path = exe.to_string_lossy();
            path.starts_with("/Volumes/") || path.contains("/AppTranslocation/")
        })
}
