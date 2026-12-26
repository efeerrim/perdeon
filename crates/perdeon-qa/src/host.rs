//! Facts about this machine and this kit: OS details, private values to hide, kit manifest and a
//! fingerprint of the user's own config. Nothing here changes the system.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::report::{HostInfo, KitInfo};
use crate::sanitize::Sanitizer;
use crate::subprocess;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// First line printed by a short OS command, or `None` when it is unavailable.
fn ask_os(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    let out = subprocess::run(cmd, None, Duration::from_secs(10)).ok()?;
    let line = out.stdout.lines().find(|l| !l.trim().is_empty())?.trim();
    (out.ok() && !line.is_empty()).then(|| line.to_string())
}

fn or_unknown(value: Option<String>) -> String {
    value.unwrap_or_else(|| "unknown".into())
}

pub fn detect() -> HostInfo {
    let (os_version, os_build) = os_version();
    HostInfo {
        os: std::env::consts::OS.into(),
        os_version,
        os_build,
        arch: std::env::consts::ARCH.into(),
        host_arch: host_arch(),
        session_type: session_type(),
        compositor: "unknown".into(),
        desktop_environment: "unknown".into(),
        is_xwayland: false,
    }
}

/// `(human version, build number)`.
fn os_version() -> (String, String) {
    if cfg!(target_os = "macos") {
        return (
            or_unknown(ask_os("/usr/bin/sw_vers", &["-productVersion"])),
            or_unknown(ask_os("/usr/bin/sw_vers", &["-buildVersion"])),
        );
    }
    if cfg!(windows) {
        let banner = ask_os("cmd.exe", &["/D", "/C", "ver"]).unwrap_or_default();
        return windows_version(&banner);
    }
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").ok();
    (
        or_unknown(os_release_name(&release)),
        or_unknown(kernel.map(|k| k.trim().to_string())),
    )
}

fn os_release_name(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME="))
        .map(|v| v.trim_matches('"').to_string())
}

/// Parses `Microsoft Windows [Version 10.0.22631.3007]`; the word before the number is localised.
fn windows_version(banner: &str) -> (String, String) {
    let number = banner
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|part| part.matches('.').count() >= 2);
    let Some(number) = number else {
        return ("unknown".into(), "unknown".into());
    };
    let build: u32 = number
        .split('.')
        .nth(2)
        .and_then(|b| b.parse().ok())
        .unwrap_or(0);
    let name = if build >= 22_000 {
        "Windows 11 generation"
    } else {
        "Windows 10 generation"
    };
    (name.into(), number.into())
}

/// Hardware architecture, which differs from ours under Rosetta or WOW64 emulation.
fn host_arch() -> String {
    if cfg!(target_os = "macos") {
        let translated = ask_os("/usr/sbin/sysctl", &["-n", "sysctl.proc_translated"]);
        if translated.as_deref() == Some("1") {
            return "aarch64".into();
        }
    }
    if cfg!(windows) {
        return or_unknown(env("PROCESSOR_ARCHITEW6432").or_else(|| env("PROCESSOR_ARCHITECTURE")))
            .to_lowercase();
    }
    std::env::consts::ARCH.into()
}

fn session_type() -> String {
    if cfg!(windows) {
        let name = env("SESSIONNAME").unwrap_or_default().to_lowercase();
        return match name.as_str() {
            "" => "unknown",
            "console" => "console",
            n if n.starts_with("rdp") => "remote-desktop",
            _ => "other",
        }
        .into();
    }
    if cfg!(target_os = "macos") {
        return if env("SSH_CONNECTION").is_some() {
            "ssh"
        } else {
            "aqua"
        }
        .into();
    }
    if env("WAYLAND_DISPLAY").is_some() {
        "wayland".into()
    } else if env("DISPLAY").is_some() {
        "x11".into()
    } else {
        env("XDG_SESSION_TYPE").map_or_else(|| "none".into(), |t| t.to_lowercase())
    }
}

/// Everything about this user and machine that must never reach a report.
pub fn private_values() -> Sanitizer {
    let mut s = Sanitizer::default();
    s.hide(&std::env::temp_dir().to_string_lossy(), "<temp>");
    for var in ["LOCALAPPDATA", "APPDATA"] {
        s.hide(&env(var).unwrap_or_default(), "<appdata>");
    }
    for var in ["HOME", "USERPROFILE"] {
        s.hide(&env(var).unwrap_or_default(), "<home>");
    }
    for var in ["USER", "LOGNAME", "USERNAME"] {
        s.hide(&env(var).unwrap_or_default(), "<user>");
    }
    for var in ["COMPUTERNAME", "HOSTNAME", "USERDOMAIN"] {
        s.hide(&env(var).unwrap_or_default(), "<host>");
    }
    let kernel_name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    s.hide(&kernel_name.unwrap_or_default(), "<host>");
    if cfg!(target_os = "macos") {
        for key in ["ComputerName", "LocalHostName", "HostName"] {
            let name = ask_os("/usr/sbin/scutil", &["--get", key]);
            s.hide(&name.unwrap_or_default(), "<host>");
        }
        s.hide(&ask_os("/bin/hostname", &[]).unwrap_or_default(), "<host>");
    }
    s
}

fn civil_utc(now: SystemTime) -> (i64, i64, i64, i64, i64, i64) {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's days-to-civil algorithm; avoids a date crate for two timestamps.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn utc_timestamp() -> String {
    let (y, mo, d, h, mi, s) = civil_utc(SystemTime::now());
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Sortable, file-name-safe timestamp.
pub fn compact_timestamp() -> String {
    let (y, mo, d, h, mi, s) = civil_utc(SystemTime::now());
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

/// Persistent parent of all rescue snapshots; must match the default of the rescue tool.
pub fn rescue_root() -> Option<PathBuf> {
    if cfg!(windows) {
        return Some(env_path("LOCALAPPDATA")?.join("PerdeonTest"));
    }
    let home = env_path("HOME");
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Application Support/PerdeonTest"));
    }
    let state = env_path("XDG_STATE_HOME").or_else(|| Some(home?.join(".local/state")))?;
    Some(state.join("perdeon-test"))
}

/// Where the user's own `config.toml` lives, mirroring perdeon's documented defaults.
pub fn user_config_path() -> Option<PathBuf> {
    let dir = if cfg!(windows) {
        env_path("APPDATA")?.join("Perdeon")
    } else if cfg!(target_os = "macos") {
        env_path("HOME")?.join("Library/Application Support/Perdeon")
    } else {
        env_path("XDG_CONFIG_HOME")
            .or_else(|| Some(env_path("HOME")?.join(".config")))?
            .join("perdeon")
    };
    Some(dir.join("config.toml"))
}

/// Hash of a file's content plus its metadata. Comparable, but reveals nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fingerprint {
    Missing,
    Unreadable,
    File {
        hash: u64,
        len: usize,
        modified: Option<SystemTime>,
    },
}

pub fn fingerprint(path: &Path) -> Fingerprint {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            Fingerprint::File {
                hash: hasher.finish(),
                len: bytes.len(),
                modified: std::fs::metadata(path).and_then(|m| m.modified()).ok(),
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Fingerprint::Missing,
        Err(_) => Fingerprint::Unreadable,
    }
}

/// Top folder of the kit this binary was shipped in (`bin/..`), when there is one.
pub fn kit_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .skip(1)
        .take(2)
        .find(|dir| dir.join("MANIFEST.json").is_file())
        .map(Path::to_path_buf)
}

pub fn kit_info(root: &Path) -> Option<KitInfo> {
    let text = std::fs::read_to_string(root.join("MANIFEST.json")).ok()?;
    let manifest: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let field = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| manifest.get(*n)?.as_str())
            .unwrap_or("unknown")
            .to_string()
    };
    Some(KitInfo {
        label: field(&["label"]),
        git_commit: field(&["git_commit", "commit"]),
        target: field(&["target", "platform"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_are_correct_around_leap_days() {
        let at = |s| civil_utc(UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(at(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(at(951_782_400), (2000, 2, 29, 0, 0, 0));
        assert_eq!(at(1_709_251_199), (2024, 2, 29, 23, 59, 59));
        assert_eq!(at(1_709_251_200), (2024, 3, 1, 0, 0, 0));
    }

    #[test]
    fn windows_banner_is_parsed_in_any_language() {
        let en = windows_version("Microsoft Windows [Version 10.0.22631.3007]");
        assert_eq!(
            en,
            ("Windows 11 generation".into(), "10.0.22631.3007".into())
        );
        let tr = windows_version("Microsoft Windows [sürüm 10.0.19045.4046]");
        assert_eq!(
            tr,
            ("Windows 10 generation".into(), "10.0.19045.4046".into())
        );
        assert_eq!(windows_version("").0, "unknown");
    }

    #[test]
    fn os_release_is_unquoted() {
        let text = "NAME=x\nPRETTY_NAME=\"Example Linux 1.2\"\n";
        assert_eq!(os_release_name(text).unwrap(), "Example Linux 1.2");
    }

    #[test]
    fn fingerprint_notices_changes_and_absence() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        assert_eq!(fingerprint(&file), Fingerprint::Missing);
        std::fs::write(&file, "a = 1").unwrap();
        let before = fingerprint(&file);
        assert_eq!(before, fingerprint(&file));
        std::fs::write(&file, "a = 2").unwrap();
        assert_ne!(before, fingerprint(&file));
    }

    #[test]
    fn manifest_label_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let text = "\u{feff}{\"label\":\"0.3.0-rc.1\",\"git_commit\":\"abc\"}";
        std::fs::write(dir.path().join("MANIFEST.json"), text).unwrap();
        let kit = kit_info(dir.path()).unwrap();
        assert_eq!(
            (kit.label.as_str(), kit.git_commit.as_str()),
            ("0.3.0-rc.1", "abc")
        );
        assert_eq!(kit.target, "unknown");
    }
}
