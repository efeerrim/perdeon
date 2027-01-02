use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::config::TriggersConfig;

const SCRIPT_INTERPRETERS: &[&str] = &[
    "python", "python3", "bash", "sh", "dash", "zsh", "node", "ruby", "perl", "java",
];

/// A pipe can take a moment to drain after a crash. A new daemon must still recognise
/// the orphaned player or downloader, even though its parent PID is no longer ours.
/// These empty, process-local markers contain neither arguments nor media paths.
pub(crate) struct HelperPid(PathBuf);

impl HelperPid {
    fn directory() -> PathBuf {
        crate::state::default_lock_path().with_file_name("perdeon-helpers")
    }

    pub fn register(pid: u32) -> std::io::Result<Self> {
        Self::register_in(&Self::directory(), pid)
    }

    fn register_in(dir: &Path, pid: u32) -> std::io::Result<Self> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(dir)?;
        if !dir.symlink_metadata()?.is_dir() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let path = dir.join(pid.to_string());
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(e)
                if e.kind() == std::io::ErrorKind::AlreadyExists
                    && path.symlink_metadata()?.is_dir() => {}
            Err(e) => return Err(e),
        }
        Ok(Self(path))
    }

    pub(crate) fn marked(pid: u32) -> bool {
        Self::directory().join(pid.to_string()).is_dir()
    }

    /// Only remove stale empty markers for PIDs missing from a complete process list.
    pub(crate) fn prune(live: impl Fn(u32) -> bool) {
        static NEXT: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        let Ok(mut next) = NEXT.try_lock() else {
            return;
        };
        if next.is_some_and(|at| at > Instant::now()) {
            return;
        }
        *next = Some(Instant::now() + Duration::from_secs(60));
        let dir = Self::directory();
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for item in entries.flatten() {
            let Ok(pid) = item.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            // A new child can have appeared since the process list was read.
            if !live(pid)
                && item
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age.as_secs() > 5)
            {
                let _ = fs::remove_dir(item.path());
            }
        }
    }
}

impl Drop for HelperPid {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

/// `/proc` tarayıcı soyutlaması (gerçek çalışma zamanında Linux `/proc`, testlerde bellek içi liste).
pub trait ProcessScanner {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String>;
}

/// Returns the current process effective UID on Unix without using `unsafe` (reads `/proc/self`
/// ownership on Linux, or `None` on non-Linux/fake environments).
#[cfg(unix)]
pub fn current_effective_uid() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata("/proc/self").ok().map(|m| m.uid())
}

#[cfg(not(unix))]
pub fn current_effective_uid() -> Option<u32> {
    None
}

/// Düşük CPU maliyetli delta-PID `/proc` tarayıcısı (UID filtrelemeli, uzun fork/exec dayanıklı).
/// - İlk taramada `/proc` dizinini eksiksiz tarayıp aktif eşleşmeleri ve `/proc/loadavg` `last_pid` değerini alır.
/// - Sonraki turlarda yalnızca `/proc/loadavg` okuyup yeni doğan `(prev_last_pid + 1)..=last_pid`
///   PID'lerini, son 6 turdaki genç PID'leri (`fork -> exec` penceresi, 500ms * 6 = 3 sn) ve
///   halihazırda eşleşen PID'leri doğrudan yığın tamponuyla okur.
/// - Çok kullanıcılı sistemlerde `filter_uid = Some(uid)` ile yalnızca geçerli kullanıcının süreçleri eşleştirilir.
/// - PID sarımı, ani süreç fırtınası (>512), `/proc/loadavg` yokluğu (test dizinleri) veya 60 turda bir
///   periyodik güvenlik doğrulamasında (30 sn) tam `read_dir` taramasına düşer.
#[derive(Debug)]
pub struct CachedProcfsScanner {
    proc_root: PathBuf,
    proc_prefix: String,
    ignore_pid: Option<u32>,
    filter_uid: Option<u32>,
    /// Tetikleyiciyle eşleşen canlı PID -> eşleşen süreç adı.
    matched_pids: HashMap<u32, String>,
    /// Son turlarda doğan PID'ler (`fork -> exec` geçişini yakalamak için kalan tur sayısı).
    young_pids: HashMap<u32, u8>,
    /// `/proc/loadavg` 5. alanındaki son oluşturulan PID.
    last_pid: Option<u32>,
    generation: u64,
    last_watched: Vec<String>,
    path_buf: String,
    read_buf: [u8; 128],
}

impl Default for CachedProcfsScanner {
    fn default() -> Self {
        Self::with_uid_filter(
            PathBuf::from("/proc"),
            Some(std::process::id()),
            current_effective_uid(),
        )
    }
}

impl CachedProcfsScanner {
    pub fn new(proc_root: PathBuf, ignore_pid: Option<u32>) -> Self {
        Self::with_uid_filter(proc_root, ignore_pid, None)
    }

    pub fn with_uid_filter(
        proc_root: PathBuf,
        ignore_pid: Option<u32>,
        filter_uid: Option<u32>,
    ) -> Self {
        let proc_prefix = proc_root.display().to_string();
        Self {
            proc_root,
            proc_prefix,
            ignore_pid,
            filter_uid,
            matched_pids: HashMap::new(),
            young_pids: HashMap::new(),
            last_pid: None,
            generation: 0,
            last_watched: Vec::new(),
            path_buf: String::with_capacity(64),
            read_buf: [0u8; 128],
        }
    }

    pub fn set_uid_filter(&mut self, filter_uid: Option<u32>) {
        if self.filter_uid != filter_uid {
            self.filter_uid = filter_uid;
            self.last_pid = None;
            self.matched_pids.clear();
            self.young_pids.clear();
        }
    }

    fn read_last_pid(&mut self) -> Option<u32> {
        use std::fmt::Write;
        self.path_buf.clear();
        let _ = write!(&mut self.path_buf, "{}/loadavg", self.proc_prefix);
        let mut file = File::open(&self.path_buf).ok()?;
        let n = file.read(&mut self.read_buf).ok()?;
        let text = std::str::from_utf8(&self.read_buf[..n]).ok()?;
        text.split_whitespace().nth(4)?.parse::<u32>().ok()
    }

    fn pid_matches_uid(&mut self, pid: u32) -> bool {
        let Some(expected_uid) = self.filter_uid else {
            return true;
        };
        let pid_dir = self.proc_root.join(pid.to_string());
        // On real Linux `/proc`, directory inode `uid` is an O(1) stat syscall (zero file read).
        // For synthetic unit-test fixtures (which live in `/tmp/...`), check explicit `status` Uid first.
        if self.proc_root != Path::new("/proc") {
            if let Some(status_uid) = read_uid_from_status(&pid_dir) {
                return status_uid == expected_uid;
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if let Ok(meta) = fs::metadata(&pid_dir) {
                return meta.uid() == expected_uid;
            }
        }
        if let Some(status_uid) = read_uid_from_status(&pid_dir) {
            return status_uid == expected_uid;
        }
        false
    }

    fn read_comm_fast(&mut self, pid: u32) -> Option<String> {
        use std::fmt::Write;
        self.path_buf.clear();
        let _ = write!(&mut self.path_buf, "{}/{pid}/comm", self.proc_prefix);
        let mut file = File::open(&self.path_buf).ok()?;
        let n = file.read(&mut self.read_buf).ok()?;
        let raw = std::str::from_utf8(&self.read_buf[..n]).ok()?;
        let trimmed = raw.trim_end_matches(&['\n', '\r'][..]);
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    /// PID canlıysa `Some(Option<eşleşen_ad>)`, süreç kapanmışsa `None` döner.
    fn probe_pid(&mut self, pid: u32, watched: &[String]) -> Option<Option<String>> {
        if self.ignore_pid == Some(pid) {
            return Some(None);
        }
        let comm = self.read_comm_fast(pid)?;

        // Fast path: match process name BEFORE checking UID so hundreds of unrelated PIDs incur zero extra syscalls.
        let mut candidate: Option<String> = None;
        for target in watched {
            if comm == *target {
                candidate = Some(target.clone());
                break;
            }
        }

        if candidate.is_none() {
            let need_cmdline = watched
                .iter()
                .any(|t| t.len() > 15 && t.starts_with(comm.as_str()))
                || SCRIPT_INTERPRETERS.contains(&comm.as_str());

            if need_cmdline {
                let cmdline_path = self.proc_root.join(pid.to_string()).join("cmdline");
                if let Ok(cmdline) = fs::read(cmdline_path) {
                    candidate = match_cmdline_against_watched(&cmdline, &comm, watched);
                }
            }
        }

        if let Some(hit) = candidate {
            if self.pid_matches_uid(pid) && !our_helper(&self.proc_root, pid, &comm) {
                return Some(Some(hit));
            }
        }
        Some(None)
    }

    fn full_scan(&mut self, watched: &[String]) {
        self.matched_pids.clear();
        let Ok(entries) = fs::read_dir(&self.proc_root) else {
            return;
        };

        let mut pids = Vec::new();
        for entry in entries.flatten() {
            let name_os = entry.file_name();
            if let Some(pid) = name_os.to_str().and_then(|s| s.parse::<u32>().ok()) {
                if self.ignore_pid != Some(pid) {
                    pids.push(pid);
                }
            }
        }

        if self.proc_root == Path::new("/proc") {
            HelperPid::prune(|pid| pids.contains(&pid));
        }
        for pid in pids {
            if let Some(Some(target)) = self.probe_pid(pid, watched) {
                self.matched_pids.insert(pid, target);
            }
        }
    }
}

impl ProcessScanner for CachedProcfsScanner {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
        if watched.is_empty() {
            self.matched_pids.clear();
            self.young_pids.clear();
            return Vec::new();
        }

        if self.last_watched != watched {
            self.last_watched = watched.to_vec();
            self.last_pid = None;
            self.young_pids.clear();
        }

        self.generation = self.generation.wrapping_add(1);
        let current_last_pid = self.read_last_pid();

        // /proc/loadavg yoksa (ör. birim testi sahte /proc), ilk taramaysa veya 60 turda bir (30 sn) tam tarama yap.
        let do_full_scan = match (self.last_pid, current_last_pid) {
            (_, None) | (None, Some(_)) => true,
            (Some(_), Some(_)) if self.generation % 60 == 0 => true,
            (Some(prev), Some(curr)) => curr < prev || (curr - prev) > 512,
        };

        if do_full_scan {
            self.full_scan(watched);
            self.last_pid = current_last_pid;
        } else if let (Some(prev), Some(curr)) = (self.last_pid, current_last_pid) {
            // 1. Önceden eşleşen PID'lerin hâlâ canlı ve eşleşiyor olduğunu doğrula.
            let existing_matched: Vec<u32> = self.matched_pids.keys().copied().collect();
            for pid in existing_matched {
                match self.probe_pid(pid, watched) {
                    Some(Some(target)) => {
                        self.matched_pids.insert(pid, target);
                    }
                    _ => {
                        self.matched_pids.remove(&pid);
                    }
                }
            }

            // 2. Son 6 turda doğan genç PID'leri (fork -> exec) yeniden doğrula (3 sn pencere).
            let young_list: Vec<(u32, u8)> = self.young_pids.drain().collect();
            for (pid, left) in young_list {
                match self.probe_pid(pid, watched) {
                    Some(Some(target)) => {
                        self.matched_pids.insert(pid, target);
                    }
                    Some(None) if left > 1 => {
                        self.young_pids.insert(pid, left - 1);
                    }
                    _ => {}
                }
            }

            // 3. Yalnızca bu turda yeni doğan PID aralığını doğrudan yokla.
            if curr > prev {
                for pid in (prev + 1)..=curr {
                    match self.probe_pid(pid, watched) {
                        Some(Some(target)) => {
                            self.matched_pids.insert(pid, target);
                        }
                        Some(None) => {
                            self.young_pids.insert(pid, 6);
                        }
                        None => {}
                    }
                }
            }

            self.last_pid = Some(curr);
        }

        let unique: BTreeSet<String> = self.matched_pids.values().cloned().collect();
        unique.into_iter().collect()
    }
}

/// Durumsuz `/proc` tarayıcısı (tek seferlik kullanım ve test yardımcısı).
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcfsScanner;

impl ProcessScanner for ProcfsScanner {
    fn running_matches(&mut self, watched: &[String]) -> Vec<String> {
        scan_proc_dir_with_uid(
            Path::new("/proc"),
            watched,
            Some(std::process::id()),
            current_effective_uid(),
        )
    }
}

/// Verilen `/proc` kök dizininde izlenen süreç adlarını tarar (geriye dönük uyumlu, UID filtresiz).
pub fn scan_proc_dir(proc_root: &Path, watched: &[String], ignore_pid: Option<u32>) -> Vec<String> {
    scan_proc_dir_with_uid(proc_root, watched, ignore_pid, None)
}

/// Verilen `/proc` kök dizininde opsiyonel UID filtresiyle izlenen süreç adlarını tarar.
pub fn scan_proc_dir_with_uid(
    proc_root: &Path,
    watched: &[String],
    ignore_pid: Option<u32>,
    filter_uid: Option<u32>,
) -> Vec<String> {
    let mut scanner =
        CachedProcfsScanner::with_uid_filter(proc_root.to_path_buf(), ignore_pid, filter_uid);
    scanner.running_matches(watched)
}

fn read_uid_from_status(pid_dir: &Path) -> Option<u32> {
    let status = fs::read_to_string(pid_dir.join("status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            // Format: Uid:\treal\teffective\tsaved\tfs
            let mut parts = rest.split_whitespace();
            let real = parts.next()?.parse::<u32>().ok()?;
            let eff = parts
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(real);
            return Some(eff);
        }
    }
    None
}

fn match_cmdline_against_watched(cmdline: &[u8], comm: &str, watched: &[String]) -> Option<String> {
    let mut args = cmdline.split(|&b| b == 0).filter(|a| !a.is_empty());
    let first = args.next()?;
    let arg0 = String::from_utf8_lossy(first);
    let base0 = Path::new(arg0.as_ref())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(arg0.as_ref());

    for target in watched {
        if target.len() > 15 && target.starts_with(comm) && base0 == target {
            return Some(target.clone());
        }
    }

    if SCRIPT_INTERPRETERS.contains(&comm) {
        // Skip flags like `-u` or `-m` and inspect first script argument basename.
        for raw_arg in args {
            let s = String::from_utf8_lossy(raw_arg);
            if s.starts_with('-') {
                continue;
            }
            let base = Path::new(s.as_ref())
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(s.as_ref());
            for target in watched {
                if base == target {
                    return Some(target.clone());
                }
            }
            break;
        }
    }

    None
}

/// Ayar penceresindeki "Çalışan uygulamalardan ekle" listesi için geçerli kullanıcı süreç adlarını toplar.
/// Çekirdek iş parçacıklarını (boş `cmdline`), diğer kullanıcıların süreçlerini ve `perdeon`'u hariç tutar.
pub fn list_running_user_processes() -> Vec<String> {
    let mut names = BTreeSet::new();
    let self_pid = std::process::id();
    #[cfg(unix)]
    let self_uid = current_effective_uid();
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let name_os = entry.file_name();
        let Some(pid) = name_os.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        let pid_dir = entry.path();
        #[cfg(unix)]
        if let Some(expected_uid) = self_uid {
            use std::os::unix::fs::MetadataExt;
            if fs::metadata(&pid_dir).map(|m| m.uid()).ok() != Some(expected_uid) {
                continue;
            }
        }
        // Çekirdek iş parçacıklarının cmdline dosyası boştur.
        let Ok(cmdline) = fs::read(pid_dir.join("cmdline")) else {
            continue;
        };
        if cmdline.is_empty() {
            continue;
        }
        let Ok(comm_raw) = fs::read_to_string(pid_dir.join("comm")) else {
            continue;
        };
        let comm = comm_raw.trim_end_matches(&['\n', '\r'][..]);
        if comm.is_empty() || comm == "perdeon" || our_helper(Path::new("/proc"), pid, comm) {
            continue;
        }
        // 15 baytta kesilmişse argv[0] taban adını tercih et.
        if comm.len() == 15 {
            if let Some(first) = cmdline.split(|&b| b == 0).next() {
                let arg0 = String::from_utf8_lossy(first);
                if let Some(base) = Path::new(arg0.as_ref())
                    .file_name()
                    .and_then(|s| s.to_str())
                {
                    if base.starts_with(comm) && !base.is_empty() {
                        names.insert(base.to_string());
                        continue;
                    }
                }
            }
        }
        names.insert(comm.to_string());
    }
    names.into_iter().collect()
}

fn our_helper(root: &Path, pid: u32, name: &str) -> bool {
    if !perdeon_native::is_perdeon_tool(name) {
        return false;
    }
    if root == Path::new("/proc") && HelperPid::marked(pid) {
        return true;
    }
    let Ok(stat) = fs::read_to_string(root.join(pid.to_string()).join("stat")) else {
        return false;
    };
    let Some((_, fields)) = stat.rsplit_once(')') else {
        return false;
    };
    let mut fields = fields.split_whitespace();
    if matches!(fields.next(), Some("Z" | "X")) {
        return true;
    }
    let parent = fields.next().and_then(|s| s.parse::<u32>().ok());
    parent.is_some_and(|parent| {
        parent == std::process::id()
            || fs::read_to_string(root.join(parent.to_string()).join("comm"))
                .is_ok_and(|comm| perdeon_native::is_perdeon_process(comm.trim()))
    })
}

/// Süreç tetikleyicileri + harici `SessionStarted`/`SessionEnded` + `grace_ms` gecikme
/// ve oturum zaman aşımı takipçisi.
#[derive(Debug)]
pub struct TriggerTracker {
    watched_processes: Vec<String>,
    grace: Duration,
    session_timeout: Option<Duration>,
    active_processes: Vec<String>,
    external_session_started: Option<Instant>,
    /// Tetikleyici aktif kabul ediliyor mu (grace süresi dahil).
    engaged: bool,
    /// Tüm tetikleyiciler kesildiğinde başlayan grace zaman damgası.
    grace_started_at: Option<Instant>,
}

/// Bir tetikleyici değerlendirme turunun özeti.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerSnapshot {
    pub should_mirror: bool,
    pub active_processes: Vec<String>,
    pub external_session: bool,
    pub grace_remaining_ms: Option<u64>,
    pub session_timed_out: bool,
}

impl TriggerTracker {
    pub fn new(cfg: &TriggersConfig, grace_ms: u64) -> Self {
        let session_timeout = if cfg.session_timeout_min > 0 {
            Some(Duration::from_secs(
                cfg.session_timeout_min.saturating_mul(60),
            ))
        } else {
            None
        };
        Self {
            watched_processes: cfg.processes.clone(),
            grace: Duration::from_millis(grace_ms),
            session_timeout,
            active_processes: Vec::new(),
            external_session_started: None,
            engaged: false,
            grace_started_at: None,
        }
    }

    pub fn update_config(&mut self, cfg: &TriggersConfig, grace_ms: u64) {
        self.watched_processes = cfg.processes.clone();
        self.grace = Duration::from_millis(grace_ms);
        self.session_timeout = if cfg.session_timeout_min > 0 {
            Some(Duration::from_secs(
                cfg.session_timeout_min.saturating_mul(60),
            ))
        } else {
            None
        };
    }

    pub fn watched_processes(&self) -> &[String] {
        &self.watched_processes
    }

    pub fn session_started(&mut self, now: Instant) {
        self.external_session_started = Some(now);
        self.engaged = true;
        self.grace_started_at = None;
    }

    pub fn session_ended(&mut self, now: Instant) {
        self.external_session_started = None;
        if self.active_processes.is_empty() && self.engaged {
            if self.grace.is_zero() {
                self.engaged = false;
                self.grace_started_at = None;
            } else {
                self.grace_started_at.get_or_insert(now);
            }
        }
    }

    /// Yeni süreç listesi ve zaman damgasıyla tetikleme durumunu günceller.
    pub fn evaluate(&mut self, matched_processes: Vec<String>, now: Instant) -> TriggerSnapshot {
        self.active_processes = matched_processes;
        let mut session_timed_out = false;

        if let (Some(started), Some(timeout)) =
            (self.external_session_started, self.session_timeout)
        {
            if now.saturating_duration_since(started) >= timeout {
                self.external_session_started = None;
                session_timed_out = true;
            }
        }

        let raw_active =
            !self.active_processes.is_empty() || self.external_session_started.is_some();

        if raw_active {
            self.engaged = true;
            self.grace_started_at = None;
        } else if self.engaged {
            if self.grace.is_zero() {
                self.engaged = false;
                self.grace_started_at = None;
            } else {
                let start = *self.grace_started_at.get_or_insert(now);
                if now.saturating_duration_since(start) >= self.grace {
                    self.engaged = false;
                    self.grace_started_at = None;
                }
            }
        }

        self.snapshot_at(now, session_timed_out)
    }

    /// Mevcut anlık tetikleme özetini döner.
    pub fn snapshot_at(&self, now: Instant, session_timed_out: bool) -> TriggerSnapshot {
        let grace_remaining_ms = if self.engaged {
            self.grace_started_at.map(|start| {
                self.grace
                    .saturating_sub(now.saturating_duration_since(start))
                    .as_millis() as u64
            })
        } else {
            None
        };

        TriggerSnapshot {
            should_mirror: self.engaged,
            active_processes: self.active_processes.clone(),
            external_session: self.external_session_started.is_some(),
            grace_remaining_ms,
            session_timed_out,
        }
    }

    /// Harici oturum veya aktif süreç olup olmadığını grace beklemeden anlık döner (`SetMode("auto")` için).
    pub fn has_live_trigger(&self) -> bool {
        !self.active_processes.is_empty() || self.external_session_started.is_some()
    }

    /// `auto` moduna manuel dönüşte bekleyen grace süresini sıfırlayıp canlı tetik durumunu uygular.
    pub fn reset_grace_for_auto(&mut self) {
        if self.has_live_trigger() {
            self.engaged = true;
            self.grace_started_at = None;
        } else {
            self.engaged = false;
            self.grace_started_at = None;
        }
    }
}
