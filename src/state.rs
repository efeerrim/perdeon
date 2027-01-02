use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use fs4::fs_std::FileExt;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::core::types::{ControlMode, DisplaySnapshot, EffectiveMode, OriginalLayout};

pub const STATE_SCHEMA_VERSION: u32 = 1;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum StateError {
    #[error("Durum dizini oluşturulamadı ({path}): {source}")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Durum dosyası okunamadı ({path}): {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Durum dosyası bozuk veya okunamıyor ({path}): {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error(
        "Durum dosyası sürümü desteklenmiyor ({path}): {found}, beklenen {STATE_SCHEMA_VERSION}"
    )]
    UnsupportedVersion { path: PathBuf, found: u64 },

    #[error("Durum dosyası yazılamadı ({path}): {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Perdeon zaten çalışıyor (kilit dosyası etkin: {path})")]
    AlreadyRunning { path: PathBuf },

    #[error("Kilit dosyası açılamadı ({path}): {source}")]
    LockIo {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Persisted crash-recovery state (`state.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedState {
    pub version: u32,
    pub effective_mode: EffectiveMode,
    pub control_mode: ControlMode,
    /// Extended layout that poster mode returns to.
    pub snapshot: Option<DisplaySnapshot>,
    /// Layout from before Perdeon's first change; only present while such a change is in effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<OriginalLayout>,
    /// The main monitor, and others that have stood in for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_primaries: Vec<String>,
    /// A panel that joined a running session is distinct from a lid closed at startup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_panel: Option<String>,
    /// The external display used while a laptop panel was off. Never the raw serial.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dock_monitor: Option<(String, String)>,
    /// Desktop scales by output, on desktops where the layouts above cannot carry them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scales: BTreeMap<String, f64>,
    pub updated_at_epoch_s: u64,
}

impl PersistedState {
    pub fn new(
        effective_mode: EffectiveMode,
        control_mode: ControlMode,
        snapshot: Option<DisplaySnapshot>,
    ) -> Self {
        let updated_at_epoch_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            version: STATE_SCHEMA_VERSION,
            effective_mode,
            control_mode,
            snapshot,
            original: None,
            known_primaries: Vec::new(),
            joined_panel: None,
            dock_monitor: None,
            scales: BTreeMap::new(),
            updated_at_epoch_s,
        }
    }

    pub fn with_original(mut self, original: Option<OriginalLayout>) -> Self {
        self.original = original;
        self
    }

    pub fn with_known_primaries(mut self, names: Vec<String>) -> Self {
        self.known_primaries = names;
        self
    }

    pub fn with_scales(mut self, scales: BTreeMap<String, f64>) -> Self {
        self.scales = scales;
        self
    }
}

/// Platform-standard state directory (Linux XDG, Windows LocalAppData, macOS Application Support).
/// Respects `PERDEON_STATE_DIR` override for isolated test/QA runs without touching user state.
pub fn default_state_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("PERDEON_STATE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(custom);
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(local).join("Perdeon").join("state");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Perdeon")
                .join("state");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(xdg).join("perdeon")
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("perdeon")
    } else {
        PathBuf::from(".perdeon-state")
    }
}

pub fn default_state_path() -> PathBuf {
    default_state_dir().join("state.json")
}

/// Platform-standard single-instance lock path (`$XDG_RUNTIME_DIR/perdeon.lock` on Linux unless
/// `PERDEON_STATE_DIR` is explicitly overridden for isolated QA/testing).
pub fn default_lock_path() -> PathBuf {
    if let Some(custom) = std::env::var_os("PERDEON_STATE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(custom).join("perdeon.lock");
    }
    #[cfg(target_os = "linux")]
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(runtime).join("perdeon.lock");
    }
    default_state_dir().join("perdeon.lock")
}

/// Atomically renames `src` over `dst`, retrying transient sharing/AV locks on Windows.
pub fn rename_atomic_with_retry(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let mut last_err = None;
        for attempt in 0..6u32 {
            match fs::rename(src, dst) {
                Ok(()) => return Ok(()),
                Err(err)
                    if err.kind() == std::io::ErrorKind::PermissionDenied
                        || matches!(err.raw_os_error(), Some(5 | 32)) =>
                {
                    last_err = Some(err);
                    std::thread::sleep(std::time::Duration::from_millis(10u64 << attempt));
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.unwrap_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "rename retry exhausted",
            )
        }))
    }
    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(src, dst)
    }
}

/// Generates a process- and thread-unique temporary path in the same directory for atomic rename.
pub fn unique_temp_path(target: &Path, suffix: &str) -> PathBuf {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("perdeon");
    target.with_file_name(format!(
        ".{file_name}.{suffix}.{}.{seq}.tmp",
        std::process::id()
    ))
}

/// Durum dosyasını yükler; dosya yoksa `Ok(None)` döner.
pub fn load_state(path: &Path) -> Result<Option<PersistedState>, StateError> {
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(path).map_err(|source| StateError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let parse_error = |source| StateError::Parse {
        path: path.to_path_buf(),
        source,
    };
    // The version comes first: another schema may not even parse as this one, or worse, may parse
    // and mean something else.
    let value: serde_json::Value = serde_json::from_str(&raw).map_err(parse_error)?;
    let found = value.get("version").and_then(serde_json::Value::as_u64);
    if let Some(found) = found.filter(|v| *v != u64::from(STATE_SCHEMA_VERSION)) {
        return Err(StateError::UnsupportedVersion {
            path: path.to_path_buf(),
            found,
        });
    }
    serde_json::from_value(value).map(Some).map_err(parse_error)
}

/// Moves a state file that cannot be used out of the way, so the next save does not destroy what
/// may be the only record of the user's layout.
pub fn set_aside_state(path: &Path) -> Option<PathBuf> {
    let kept = path.with_extension("json.unreadable");
    rename_atomic_with_retry(path, &kept).ok().map(|()| kept)
}

/// Durumu geçici dosyaya yazıp atomik olarak `rename` ile kaydeder (`kill -9` güvenli).
pub fn save_state(path: &Path, state: &PersistedState) -> Result<(), StateError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| StateError::CreateDir {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let json = serde_json::to_vec_pretty(state).map_err(|source| StateError::Parse {
        path: path.to_path_buf(),
        source,
    })?;
    let tmp = unique_temp_path(path, "state");
    let written = File::create(&tmp)
        .and_then(|mut file| file.write_all(&json).and_then(|()| file.sync_all()))
        .map_err(|source| (tmp.clone(), source))
        .and_then(|()| {
            rename_atomic_with_retry(&tmp, path)
                .and_then(|()| sync_parent_dir(path))
                .map_err(|source| (path.to_path_buf(), source))
        });
    written.map_err(|(path, source)| {
        let _ = fs::remove_file(&tmp);
        StateError::Write { path, source }
    })
}

/// Makes the rename itself durable. Without this a power loss can bring the previous file back.
#[cfg(unix)]
fn sync_parent_dir(path: &Path) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match File::open(parent).and_then(|dir| dir.sync_all()) {
        // Some file systems cannot sync a directory; the file itself is safe by then.
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::InvalidInput | std::io::ErrorKind::Unsupported
            ) =>
        {
            Ok(())
        }
        other => other,
    }
}

#[cfg(not(unix))]
fn sync_parent_dir(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// OS-level exclusive `flock` single-instance guard.
///
/// Race-free design:
/// - The lock file is NEVER unlinked in `Drop` (unlinking an `flock` file creates a TOCTOU race
///   where process B holds a lock on an unlinked inode while process C creates and locks a new
///   inode at the same path).
/// - On Unix, after acquiring the exclusive lock we verify that our locked file descriptor still
///   matches the directory entry's `(dev, ino)` in case an external process unlinked it; if not,
///   we retry cleanly.
/// - On process exit or `SIGKILL`, the kernel automatically releases the exclusive lock.
pub struct InstanceLock {
    file: File,
    path: PathBuf,
}

impl InstanceLock {
    pub fn acquire(path: &Path) -> Result<Self, StateError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| StateError::CreateDir {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        for _attempt in 0..4 {
            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(path)
                .map_err(|source| StateError::LockIo {
                    path: path.to_path_buf(),
                    source,
                })?;

            match file.try_lock_exclusive() {
                Ok(()) => {}
                Err(source)
                    if source.kind() == std::io::ErrorKind::WouldBlock
                        || source.raw_os_error() == fs4::lock_contended_error().raw_os_error() =>
                {
                    return Err(StateError::AlreadyRunning {
                        path: path.to_path_buf(),
                    });
                }
                Err(source) => {
                    return Err(StateError::LockIo {
                        path: path.to_path_buf(),
                        source,
                    });
                }
            }

            // Verify inode stability on Unix so an external unlink cannot split the lock.
            if !same_inode(&file, path) {
                let _ = FileExt::unlock(&file);
                continue;
            }

            let _ = file.set_len(0);
            let _ = writeln!(file, "{}", std::process::id());
            let _ = file.flush();

            return Ok(Self {
                file,
                path: path.to_path_buf(),
            });
        }

        Err(StateError::LockIo {
            path: path.to_path_buf(),
            source: std::io::Error::other(
                "Kilit dosyası inode doğrulaması kararlı hale gelmedi (harici silme yarışı)",
            ),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(unix)]
fn same_inode(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(fd_meta) = file.metadata() else {
        return false;
    };
    let Ok(path_meta) = fs::metadata(path) else {
        return false;
    };
    fd_meta.dev() == path_meta.dev() && fd_meta.ino() == path_meta.ino()
}

#[cfg(not(unix))]
fn same_inode(_file: &File, _path: &Path) -> bool {
    true
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // Deliberately do NOT unlink `self.path`: unlinking an active flock file causes TOCTOU races.
        let _ = FileExt::unlock(&self.file);
    }
}
