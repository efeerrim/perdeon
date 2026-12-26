//! Starts Perdeon in the background and at login for people who never open a terminal.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result};

use crate::install::{install_user, UserInstallPaths};

#[cfg(target_os = "linux")]
const UNIT: &str = "perdeon.service";

/// A command that opens no console window on Windows.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Starts the background program, through the service manager where Perdeon is set up there.
pub fn start(config_path: &Path) -> Result<()> {
    if !crate::ipc::is_isolated_instance() && start_installed()? {
        return Ok(());
    }
    start_detached(config_path)
}

#[cfg(target_os = "linux")]
fn start_installed() -> Result<bool> {
    if !unit_is_known() {
        return Ok(false);
    }
    // A unit that failed too often in a row refuses to start until it is reset.
    let _ = quiet_command("systemctl")
        .args(["--user", "reset-failed", UNIT])
        .output();
    Ok(run("systemctl", &["--user", "start", UNIT]).is_ok())
}

#[cfg(target_os = "linux")]
fn unit_is_known() -> bool {
    run("systemctl", &["--user", "cat", UNIT]).is_ok()
}

#[cfg(target_os = "macos")]
fn start_installed() -> Result<bool> {
    let paths = UserInstallPaths::from_env()?;
    if !paths.systemd_unit.is_file() {
        return Ok(false);
    }
    use std::os::unix::fs::MetadataExt;
    let domain = format!("gui/{}", std::fs::metadata(&paths.home)?.uid());
    let agent = format!("{domain}/io.perdeon.agent");
    let plist = paths.systemd_unit.display().to_string();
    if run("launchctl", &["print", &agent]).is_err() {
        // RunAtLoad starts it.
        return Ok(run("launchctl", &["bootstrap", &domain, &plist]).is_ok());
    }
    Ok(run("launchctl", &["kickstart", &agent]).is_ok())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn start_installed() -> Result<bool> {
    Ok(false)
}

fn start_detached(config_path: &Path) -> Result<()> {
    let exe = background_program()?;
    let mut cmd = quiet_command(&exe);
    cmd.arg("--config").arg(config_path).arg("daemon");
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Ctrl+C in the terminal of the window must not reach it.
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("{} could not be started", exe.display()))?;
    // Collects the exit status, so that a program that ended is not left as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The file to start Perdeon with. An AppImage runs from a place that vanishes when its window is
/// closed, so there it is the image itself.
pub fn program_file() -> Result<std::path::PathBuf> {
    let exe = std::env::current_exe().context("the program file was not found")?;
    #[cfg(target_os = "linux")]
    if let (Some(image), Some(mounted)) = (std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"))
    {
        if exe.starts_with(mounted) {
            return Ok(image.into());
        }
    }
    Ok(exe)
}

/// The same, on Windows the variant without a console window.
fn background_program() -> Result<std::path::PathBuf> {
    let exe = program_file()?;
    #[cfg(target_os = "windows")]
    {
        let windowed = exe.with_file_name("perdeonw.exe");
        if windowed.is_file() {
            return Ok(windowed);
        }
    }
    Ok(exe)
}

/// Whether Perdeon starts when this user signs in.
pub fn starts_at_login() -> bool {
    #[cfg(target_os = "linux")]
    {
        run("systemctl", &["--user", "is-enabled", UNIT]).is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        UserInstallPaths::from_env().is_ok_and(|paths| paths.systemd_unit.is_file())
    }
    #[cfg(target_os = "windows")]
    {
        crate::install::has_login_entry()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

/// Switches the start at login on or off. A running Perdeon keeps running either way.
pub fn set_starts_at_login(on: bool, config_path: &Path) -> Result<()> {
    if crate::ipc::is_isolated_instance() {
        anyhow::bail!("a separate Perdeon instance must not change the start at login");
    }
    let mut paths = UserInstallPaths::from_env()?;
    paths.config_file = config_path.to_path_buf();
    if on {
        #[cfg(target_os = "linux")]
        if !unit_is_known() {
            install_user(&paths, &background_program()?, false)?;
            run("systemctl", &["--user", "daemon-reload"])?;
        }
        #[cfg(not(target_os = "linux"))]
        install_user(&paths, &background_program()?, false)?;
        #[cfg(target_os = "linux")]
        run("systemctl", &["--user", "enable", UNIT])?;
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    run("systemctl", &["--user", "disable", UNIT])?;
    // Only the file goes: launchd reads it at the next login, and unloading would stop Perdeon now.
    #[cfg(target_os = "macos")]
    if paths.systemd_unit.is_file() {
        std::fs::remove_file(&paths.systemd_unit)?;
    }
    #[cfg(target_os = "windows")]
    perdeon_native::win32::uninstall_user_autostart().map_err(|e| anyhow::anyhow!(e))?;
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn run(program: &str, args: &[&str]) -> Result<()> {
    let out = quiet_command(program)
        .args(args)
        .output()
        .with_context(|| format!("{program} is not available"))?;
    if !out.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

pub const GNOME_EXTENSION: &str = "perdeon-curtain@perdeon.dev";

#[cfg(target_os = "linux")]
const EXTENSION_FILES: [(&str, &str); 2] = [
    (
        "metadata.json",
        include_str!("../contrib/gnome-shell-extension/perdeon-curtain@perdeon.dev/metadata.json"),
    ),
    (
        "extension.js",
        include_str!("../contrib/gnome-shell-extension/perdeon-curtain@perdeon.dev/extension.js"),
    ),
];

#[cfg(target_os = "linux")]
fn gnome_extension_dir() -> Result<std::path::PathBuf> {
    let paths = UserInstallPaths::from_env()?;
    // `<data>/applications/perdeon.desktop`
    let data = paths
        .desktop_entry
        .ancestors()
        .nth(2)
        .context("no data folder")?;
    Ok(data
        .join("gnome-shell")
        .join("extensions")
        .join(GNOME_EXTENSION))
}

/// Whether GNOME was told to leave the extension alone. Asked once, because it starts a program.
#[cfg(target_os = "linux")]
static SWITCHED_OFF: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);

#[cfg(target_os = "linux")]
fn shell_list(key: &str) -> Result<String> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.shell", key])
        .output()
        .context("gsettings is not available")?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Whether the extension of this version is in place and switched on. The running shell may not
/// know it yet.
pub fn gnome_extension_is_current() -> bool {
    #[cfg(target_os = "linux")]
    return gnome_extension_dir().is_ok_and(|dir| {
        EXTENSION_FILES.iter().all(|(name, content)| {
            std::fs::read_to_string(dir.join(name)).is_ok_and(|c| c == *content)
        })
    }) && !*SWITCHED_OFF
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get_or_insert_with(|| {
            shell_list("disabled-extensions")
                .is_ok_and(|list| without_extension(&list, GNOME_EXTENSION).is_some())
        });
    #[cfg(not(target_os = "linux"))]
    false
}

/// Copies the GNOME Shell extension that ships in this program and asks the shell to load it from
/// the next login on. GNOME finds new extensions only when the user signs in.
#[cfg(target_os = "linux")]
pub fn install_gnome_extension() -> Result<()> {
    let dir = gnome_extension_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
    for (name, content) in EXTENSION_FILES {
        std::fs::write(dir.join(name), content).with_context(|| dir.display().to_string())?;
    }
    // `gnome-extensions enable` refuses an extension the running shell has not seen yet.
    let set = |key: &str, list: &str| run("gsettings", &["set", "org.gnome.shell", key, list]);
    if let Some(next) = with_extension(&shell_list("enabled-extensions")?, GNOME_EXTENSION) {
        set("enabled-extensions", &next)?;
    }
    // This list wins over the other one, and an extension that was switched off once is on it.
    if let Some(next) = without_extension(&shell_list("disabled-extensions")?, GNOME_EXTENSION) {
        set("disabled-extensions", &next)?;
    }
    *SWITCHED_OFF
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(false);
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn install_gnome_extension() -> Result<()> {
    anyhow::bail!("GNOME runs on Linux only")
}

/// The quoted items of a GVariant list of strings.
#[cfg(any(target_os = "linux", test))]
fn items(list: &str) -> Vec<&str> {
    list.trim()
        .trim_start_matches("@as")
        .trim()
        .strip_prefix('[')
        .and_then(|l| l.strip_suffix(']'))
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect()
}

/// The list with `uuid` added, or nothing if it is there already.
#[cfg(any(target_os = "linux", test))]
fn with_extension(list: &str, uuid: &str) -> Option<String> {
    let quoted = format!("'{uuid}'");
    let mut items = items(list);
    if items.contains(&quoted.as_str()) {
        return None;
    }
    items.push(&quoted);
    Some(format!("[{}]", items.join(", ")))
}

/// The list without `uuid`, or nothing if it is not there.
#[cfg(any(target_os = "linux", test))]
fn without_extension(list: &str, uuid: &str) -> Option<String> {
    let quoted = format!("'{uuid}'");
    let all = items(list);
    let rest: Vec<&str> = all.iter().copied().filter(|item| *item != quoted).collect();
    (rest.len() < all.len()).then(|| match rest.is_empty() {
        true => "@as []".to_owned(),
        false => format!("[{}]", rest.join(", ")),
    })
}

#[cfg(test)]
mod tests {
    use super::{with_extension, without_extension};

    #[test]
    fn an_extension_is_added_once_and_keeps_the_others() {
        assert_eq!(with_extension("@as []", "a@b").as_deref(), Some("['a@b']"));
        assert_eq!(
            with_extension("['x@y', 'z@w']", "a@b").as_deref(),
            Some("['x@y', 'z@w', 'a@b']")
        );
        assert_eq!(with_extension("['x@y', 'a@b']", "a@b"), None);
    }

    #[test]
    fn an_extension_that_was_switched_off_is_taken_off_that_list() {
        assert_eq!(
            without_extension("['a@b']", "a@b").as_deref(),
            Some("@as []")
        );
        assert_eq!(
            without_extension("['x@y', 'a@b', 'z@w']", "a@b").as_deref(),
            Some("['x@y', 'z@w']")
        );
        assert_eq!(without_extension("@as []", "a@b"), None);
        assert_eq!(without_extension("['x@y']", "a@b"), None);
    }
}
