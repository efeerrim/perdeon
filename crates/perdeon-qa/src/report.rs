//! Report model (`qa_schema_version` 2.0) and the recorder shared by the stages, the interrupt path
//! and the panic hook.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::sanitize::Sanitizer;

pub const SCHEMA_VERSION: &str = "2.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Fail,
    Skip,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub status: Status,
    pub duration_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct HostInfo {
    pub os: String,
    pub os_version: String,
    pub os_build: String,
    pub arch: String,
    pub host_arch: String,
    pub session_type: String,
    pub compositor: String,
    pub desktop_environment: String,
    pub is_xwayland: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct KitInfo {
    pub label: String,
    pub git_commit: String,
    pub target: String,
}

/// One display without its name, EDID or serial number.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DisplaySlot {
    pub slot: String,
    pub connected: bool,
    pub active: bool,
    pub is_primary: bool,
    pub x: i64,
    pub y: i64,
    pub width: u64,
    pub height: u64,
    pub refresh_hz: f64,
    pub rotation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Recovery {
    /// The stage never changed anything that needed undoing.
    #[default]
    NotNeeded,
    /// The rescue tool ran and the native layout matches the snapshot.
    Restored,
    /// The rescue tool ran but the layout still differs; the watchdog stays armed.
    Failed,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Safety {
    pub consent: String,
    pub refusal: Option<String>,
    pub process_scan: String,
    pub other_perdeon_running: Option<bool>,
    pub native_snapshot_taken: bool,
    pub native_snapshot_verified: bool,
    pub watchdog_armed: bool,
    pub watchdog_acted: bool,
    pub recovery: Recovery,
    /// Verdict of the rescue tool, never of perdeon itself. `null` when the stage changes nothing.
    pub final_native_layout_ok: Option<bool>,
    pub user_config_untouched: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub result: String,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub qa_schema_version: &'static str,
    pub stage: &'static str,
    pub started_at: String,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub host: HostInfo,
    pub perdeon_version: String,
    pub kit: Option<KitInfo>,
    pub capabilities: BTreeMap<String, String>,
    pub displays: Vec<DisplaySlot>,
    pub checks: Vec<Check>,
    pub safety: Safety,
    pub summary: Summary,
}

impl Report {
    pub fn new(stage: &'static str, host: HostInfo, kit: Option<KitInfo>) -> Self {
        Self {
            qa_schema_version: SCHEMA_VERSION,
            stage,
            started_at: crate::host::utc_timestamp(),
            duration_ms: 0,
            host,
            perdeon_version: "unknown".into(),
            kit,
            capabilities: BTreeMap::new(),
            displays: Vec::new(),
            checks: Vec::new(),
            safety: Safety::default(),
            summary: Summary::default(),
        }
    }

    pub fn count(&self, status: Status) -> usize {
        self.checks.iter().filter(|c| c.status == status).count()
    }

    fn summarize(&mut self) {
        let failed = self.count(Status::Fail);
        self.summary = Summary {
            result: if self.safety.refusal.is_some() {
                "refused"
            } else if failed > 0 {
                "fail"
            } else {
                "pass"
            }
            .into(),
            passed: self.count(Status::Pass),
            failed,
            skipped: self.count(Status::Skip),
        };
    }
}

/// Fields with a closed vocabulary. They are written verbatim so that a machine named `linux`
/// cannot turn `"os": "linux"` into `"os": "<host>"`.
const VERBATIM_FIELDS: &[&str] = &[
    "qa_schema_version",
    "stage",
    "started_at",
    "os",
    "arch",
    "host_arch",
    "id",
    "status",
    "slot",
    "result",
    "consent",
    "process_scan",
    "recovery",
    "perdeon_version",
    "label",
    "git_commit",
    "target",
    "capabilities",
];

fn scrub(value: &mut Value, sanitizer: &Sanitizer) {
    match value {
        Value::String(s) => *s = sanitizer.clean(s),
        Value::Array(items) => items.iter_mut().for_each(|v| scrub(v, sanitizer)),
        Value::Object(map) => map
            .iter_mut()
            .filter(|(key, _)| !VERBATIM_FIELDS.contains(&key.as_str()))
            .for_each(|(_, v)| scrub(v, sanitizer)),
        _ => {}
    }
}

struct Inner {
    report: Report,
    sanitizer: Sanitizer,
    started: Instant,
}

/// Cheap, cloneable handle; every method locks only for the duration of one small update.
#[derive(Clone)]
pub struct Recorder(Arc<Mutex<Inner>>);

impl Recorder {
    pub fn new(report: Report, sanitizer: Sanitizer) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            report,
            sanitizer,
            started: Instant::now(),
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn check(&self, id: &'static str, status: Status, took: Duration, detail: &str) -> Check {
        let mut inner = self.lock();
        let check = Check {
            id,
            status,
            duration_ms: u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
            detail: inner.sanitizer.clean(detail),
        };
        inner.report.checks.push(check.clone());
        check
    }

    pub fn update(&self, f: impl FnOnce(&mut Report)) {
        f(&mut self.lock().report);
    }

    pub fn hide(&self, value: &str, replacement: &str) {
        self.lock().sanitizer.hide(value, replacement);
    }

    pub fn snapshot(&self) -> Report {
        let mut inner = self.lock();
        inner.report.summarize();
        inner.report.clone()
    }

    /// Serialises the sanitised report.
    pub fn render(&self) -> Result<String> {
        Self::render_locked(&mut self.lock())
    }

    /// Variant for the panic hook: never blocks, because the panicking thread may hold the lock.
    pub fn try_render(&self) -> Option<String> {
        let mut inner = match self.0.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Self::render_locked(&mut inner).ok()
    }

    fn render_locked(inner: &mut Inner) -> Result<String> {
        inner.report.duration_ms =
            u64::try_from(inner.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        inner.report.summarize();
        let mut value = serde_json::to_value(&inner.report).context("serialise report")?;
        scrub(&mut value, &inner.sanitizer);
        let mut text = serde_json::to_string_pretty(&value).context("render report")?;
        text.push('\n');
        Ok(text)
    }

    pub fn write_to(&self, path: &Path) -> Result<()> {
        let text = self.render()?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).context("create report directory")?;
        }
        std::fs::write(path, text).context("write report")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder() -> Recorder {
        let host = HostInfo {
            os: "linux".into(),
            desktop_environment: "linux desktop of tester".into(),
            ..Default::default()
        };
        let mut s = Sanitizer::default();
        s.hide("linux", "<host>");
        s.hide("tester", "<user>");
        Recorder::new(Report::new("layout", host, None), s)
    }

    fn parsed(r: &Recorder) -> Value {
        serde_json::from_str(&r.render().unwrap()).unwrap()
    }

    #[test]
    fn report_has_the_contract_fields() {
        let r = recorder();
        r.check(
            "daemon_start",
            Status::Pass,
            Duration::from_millis(12),
            "ok",
        );
        let v = parsed(&r);
        assert_eq!(v["qa_schema_version"], "2.0");
        for key in [
            "os",
            "os_version",
            "os_build",
            "arch",
            "session_type",
            "compositor",
            "perdeon_version",
            "kit",
            "stage",
            "checks",
            "safety",
            "displays",
            "summary",
        ] {
            assert!(v.get(key).is_some(), "missing {key}");
        }
        assert_eq!(v["checks"][0]["status"], "pass");
        assert_eq!(v["checks"][0]["duration_ms"], 12);
        assert_eq!(v["summary"]["result"], "pass");
    }

    #[test]
    fn free_text_is_scrubbed_but_vocabulary_survives() {
        let v = parsed(&recorder());
        assert_eq!(v["os"], "linux");
        assert_eq!(v["desktop_environment"], "<host> desktop of <user>");
    }

    #[test]
    fn values_hidden_later_are_removed_from_earlier_checks() {
        let r = recorder();
        r.check("displays", Status::Pass, Duration::ZERO, "found HDMI-1");
        r.hide("HDMI-1", "display-1");
        assert_eq!(parsed(&r)["checks"][0]["detail"], "found display-1");
    }

    #[test]
    fn refusal_outranks_check_results() {
        let r = recorder();
        r.check("daemon_start", Status::Fail, Duration::ZERO, "x");
        assert_eq!(r.snapshot().summary.result, "fail");
        r.update(|rep| rep.safety.refusal = Some("no consent".into()));
        assert_eq!(r.snapshot().summary.result, "refused");
    }

    #[test]
    fn try_render_never_blocks_while_the_lock_is_held() {
        let r = recorder();
        let guard = r.lock();
        assert!(r.try_render().is_none());
        drop(guard);
        assert!(r.try_render().is_some());
    }
}
