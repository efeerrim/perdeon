//! Opt-in release checks shared by the GUI and the background service. This module has
//! no installer, process control, display or configuration commands.
mod github;
#[cfg(test)]
mod tests;

use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fs4::fs_std::FileExt;
use semver::Version;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

const PREFERENCES: &str = "preferences.json";
const STATUS: &str = "status.json";
const HOUR: u64 = 3600;

type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub auto_check: bool,
    pub auto_download: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    Network,
    NoClient,
    Verification,
    Storage,
    Busy,
    Unavailable,
}

impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self::Storage
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Package {
    digest: String,
    size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proof: Option<SignedManifest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SignedManifest {
    sums: String,
    signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub tag: String,
    pub notes: String,
    ready: Option<Package>,
}

impl Release {
    pub fn ready(&self) -> bool {
        self.ready.is_some()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Status {
    pub last_check: Option<u64>,
    last_attempt: Option<u64>,
    pub available: Option<Release>,
    pub failure: Option<Failure>,
}

impl Status {
    pub fn checking_package(&self) -> bool {
        self.last_attempt.is_none() && self.available.is_some() && self.failure.is_none()
    }

    fn due(&self, now: u64) -> bool {
        let delay = if self.failure.is_some() {
            HOUR
        } else {
            24 * HOUR
        };
        self.last_attempt
            .map_or(true, |at| at > now || now - at >= delay)
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Channel {
    Managed,
    Linux,
    Mac,
    Windows,
    Portable,
    Unsupported,
}

impl Channel {
    pub fn current() -> Self {
        let Ok(exe) = std::env::current_exe() else {
            return Self::Managed;
        };
        let dir = exe.parent().unwrap_or(&exe);
        let env_present = |key| std::env::var_os(key).is_some();
        let brew = || {
            ["/opt/homebrew", "/usr/local"]
                .iter()
                .map(PathBuf::from)
                .chain(std::env::var_os("HOMEBREW_PREFIX").map(PathBuf::from))
                .any(|prefix| prefix.join("Caskroom/perdeon").is_dir())
        };
        let managed = match std::env::consts::OS {
            "linux" => {
                ["FLATPAK_ID", "SNAP", "APPIMAGE"]
                    .into_iter()
                    .any(env_present)
                    || [
                        "/usr",
                        "/opt",
                        "/app",
                        "/snap",
                        "/nix",
                        "/gnu/store",
                        "/var/lib/flatpak",
                    ]
                    .iter()
                    .any(|p| exe.starts_with(p))
                    || dir.ends_with(".cargo/bin")
                    || dir.ends_with("homebrew/bin")
            }
            "macos" => brew() || exe.components().any(|p| p.as_os_str() == "Caskroom"),
            "windows" => {
                let path = dir.to_string_lossy().to_lowercase();
                path.contains(r"\winget\")
                    || path.contains(r"\scoop\")
                    || path.contains(r"\chocolatey\")
                    || (dir.join("unins000.exe").exists() && !dir.join("perdeon-direct").is_file())
            }
            _ => false,
        };
        if managed {
            return Self::Managed;
        }
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Self::Linux,
            ("macos", "aarch64" | "x86_64") => Self::Mac,
            ("windows", "x86_64") if dir.join("perdeon-direct").is_file() => Self::Windows,
            ("windows", "x86_64") => Self::Portable,
            _ => Self::Unsupported,
        }
    }

    pub fn direct(self) -> bool {
        !matches!(self, Self::Managed | Self::Unsupported)
    }

    fn filename(self, v: &Version) -> Option<String> {
        Some(match self {
            Self::Linux => format!("perdeon-{v}-linux-x86_64.tar.gz"),
            Self::Mac => format!("Perdeon-{v}-macos-universal.dmg"),
            Self::Windows => format!("Perdeon-{v}-windows-x64-setup.exe"),
            Self::Portable => format!("Perdeon-{v}-windows-x64-portable.zip"),
            _ => return None,
        })
    }
}

#[derive(Clone)]
pub struct Store {
    public_key: Option<&'static str>,
    dir: PathBuf,
    pub channel: Channel,
    current: Version,
}

pub enum Action {
    Automatic,
    Check,
    Download(String),
}

impl Store {
    pub fn local() -> Self {
        Self {
            public_key: option_env!("PERDEON_UPDATE_PUBLIC_KEY"),
            dir: crate::state::default_state_dir().join("updates"),
            channel: Channel::current(),
            current: Version::parse(env!("CARGO_PKG_VERSION"))
                .expect("Cargo validates the version"),
        }
    }

    fn init(&self) -> Result<()> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(&self.dir)?;
        if !self.dir.symlink_metadata()?.is_dir() {
            return Err(Failure::Storage);
        }
        Ok(())
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let path = self.dir.join(name);
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let file = File::open(path).ok()?;
        serde_json::from_reader(BufReader::new(file.take(256 * 1024))).ok()
    }

    fn write(&self, name: &str, data: &impl Serialize) -> Result<()> {
        let tmp = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer(&tmp, data).map_err(|_| Failure::Storage)?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.dir.join(name))
            .map_err(|_| Failure::Storage)?;
        Ok(())
    }

    // Consent never travels with an imported TOML file, profile or remote control patch.
    pub fn preferences(&self) -> Option<Preferences> {
        self.read(PREFERENCES)
    }

    pub fn choose(&self, mut prefs: Preferences) -> Result<()> {
        self.init()?;
        prefs.auto_download &= self.channel.direct();
        self.write(PREFERENCES, &prefs)
    }

    pub fn status(&self) -> Status {
        let mut state: Status = self.read(STATUS).unwrap_or_default();
        if let Some(release) = &mut state.available {
            let Some(v) = github::version(&release.tag, &self.current) else {
                return Status::default();
            };
            if let Some(package) = &release.ready {
                let file = self
                    .channel
                    .filename(&v)
                    .and_then(|name| self.dir.join(name).symlink_metadata().ok());
                match file {
                    Some(meta)
                        if meta.is_file()
                            && meta.len() == package.size
                            && self.channel.filename(&v).is_some_and(|name| {
                                package.authenticate(self.public_key, &v, &name).is_ok()
                            }) => {}
                    Some(_) => {
                        release.ready = None;
                        state.failure = Some(Failure::Verification);
                    }
                    None => release.ready = None,
                }
            }
        }
        state
    }

    pub fn changed_at(&self) -> Option<SystemTime> {
        fs::metadata(self.dir.join(STATUS)).ok()?.modified().ok()
    }

    // Only ever reveal the fixed local directory, after a second digest check.
    pub fn verified_directory(&self, release: &Release) -> Result<PathBuf> {
        let v = github::version(&release.tag, &self.current).ok_or(Failure::Verification)?;
        let name = self.channel.filename(&v).ok_or(Failure::Unavailable)?;
        let package = release.ready.as_ref().ok_or(Failure::Unavailable)?;
        let _lock = self.lock()?;
        let mut current: Status = self.read(STATUS).ok_or(Failure::Unavailable)?;
        let active = current
            .available
            .as_mut()
            .filter(|r| r.tag == release.tag && r.ready == release.ready)
            .ok_or(Failure::Unavailable)?;
        if package.authenticate(self.public_key, &v, &name).is_err()
            || github::verify(&self.dir.join(name), package).is_err()
        {
            active.ready = None;
            current.failure = Some(Failure::Verification);
            self.write(STATUS, &current)?;
            return Err(Failure::Verification);
        }
        Ok(self.dir.clone())
    }

    pub fn run(&self, action: Action) -> Result<Status> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.check(action, now, &github::GITHUB)
    }

    fn lock(&self) -> Result<File> {
        self.init()?;
        let lock = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(self.dir.join("check.lock"))?;
        FileExt::try_lock_exclusive(&lock).map_err(|_| Failure::Busy)?;
        Ok(lock)
    }

    fn check(&self, action: Action, now: u64, client: &github::Client) -> Result<Status> {
        let automatic = matches!(action, Action::Automatic);
        if automatic && !self.preferences().unwrap_or_default().auto_check {
            return Ok(self.status());
        }
        let _lock = match self.lock() {
            Err(Failure::Busy) if automatic => return Ok(self.status()),
            other => other?,
        };
        let mut state = self.status();
        if automatic && (!state.due(now) || !self.preferences().unwrap_or_default().auto_check) {
            return Ok(state);
        }
        // Only a lock holder can remove an interrupted transfer.
        for file in fs::read_dir(&self.dir)?.flatten() {
            if let Some(name) = file.file_name().to_str() {
                if name.starts_with(".perdeon-") && name.ends_with(".part") {
                    let _ = fs::remove_file(file.path());
                }
            }
        }
        state.last_attempt = Some(now);
        let result = client
            .check(&self.dir, &self.current, self.channel)
            .and_then(|candidate| {
                state.last_check = Some(now);
                state.failure = None;
                state.available = candidate.as_ref().map(|c| c.release.clone());
                let Some(candidate) = candidate else {
                    return Ok(());
                };
                let tag = &candidate.release.tag;
                let v = github::version(tag, &self.current).ok_or(Failure::Verification)?;
                let Some(name) = self.channel.filename(&v) else {
                    return Ok(());
                };
                let prefs = self.preferences().unwrap_or_default();
                let requested = match &action {
                    Action::Download(selected) => selected == tag,
                    Action::Check => prefs.auto_download,
                    Action::Automatic => prefs.auto_check && prefs.auto_download,
                };
                let existing = self.dir.join(&name).is_file();
                if requested || existing {
                    // A second process can show the notes during a long download.
                    // A crash before the final write must not defer a retry for a day.
                    state.last_attempt = None;
                    self.write(STATUS, &state)?;
                    state.last_attempt = Some(now);
                    let package = client.download(
                        &self.dir,
                        &candidate,
                        &name,
                        &v,
                        requested,
                        self.public_key,
                    )?;
                    if let Some(release) = state.available.as_mut() {
                        release.ready = Some(package);
                    }
                }
                Ok(())
            });
        state.failure = result.err();
        self.write(STATUS, &state)?;
        Ok(state)
    }
}

/// Run outside the display event loop and outside Tokio's blocking pool. An in-flight
/// request cannot delay shutdown, input handling, a hotplug or a lock-screen transition.
pub struct Monitor {
    next: Instant,
    store: Store,
    stamp: Option<SystemTime>,
    last: Option<(String, bool)>,
}

impl Monitor {
    pub fn new() -> Self {
        Self {
            next: Instant::now(),
            store: Store::local(),
            stamp: None,
            last: None,
        }
    }

    pub fn poll(&mut self, can_announce: bool) -> bool {
        if Instant::now() >= self.next {
            self.next = Instant::now() + Duration::from_secs(15 * 60);
            let store = self.store.clone();
            let _ = std::thread::Builder::new()
                .name("release-check".into())
                .spawn(move || {
                    let _ = store.run(Action::Automatic);
                });
        }
        if !can_announce {
            return false;
        }
        let stamp = self.store.changed_at();
        if self.stamp == stamp {
            return false;
        }
        self.stamp = stamp;
        let update = self
            .store
            .status()
            .available
            .map(|r| (r.tag.clone(), r.ready()));
        let changed = self.last != update;
        self.last = update;
        let badge = self
            .last
            .as_ref()
            .map_or(0, |(_, ready)| if *ready { 2 } else { 1 });
        BADGE.store(badge, std::sync::atomic::Ordering::Relaxed);
        changed
    }
}
static BADGE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// None for no update, Some(true) once the package has been verified.
pub fn badge() -> Option<bool> {
    match BADGE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}
