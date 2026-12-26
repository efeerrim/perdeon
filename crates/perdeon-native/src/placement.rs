//! Platform-independent rules for checking and undoing display layout changes.
//!
//! The Windows and macOS bridges translate what the operating system reports into
//! [`DisplayPlacement`]s; every decision based on them lives here, so it can be tested anywhere.

use std::collections::BTreeSet;
use std::fmt;
use std::time::{Duration, Instant};

/// How one active display is set up, as read back from the operating system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayPlacement {
    /// Identity that survives layout changes (monitor device path or CoreGraphics display ID).
    pub display: String,
    /// The desktop surface shown on this display. Mirrored displays may share it.
    pub source: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Resolution of the signal, which differs from the desktop size on scaled displays.
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub refresh_mhz: u32,
    pub rotation_degrees: u16,
}

impl DisplayPlacement {
    /// Whether both displays show the same part of the desktop. Mirrored displays on different
    /// graphics adapters have separate sources, but extended displays never share a position.
    pub fn shows_same_picture(&self, other: &Self) -> bool {
        self.source == other.source
            || (self.width > 0 && other.width > 0 && (self.x, self.y) == (other.x, other.y))
    }

    fn same_mode(&self, other: &Self) -> bool {
        (self.width, self.height) == (other.width, other.height)
            && (self.pixel_width, self.pixel_height) == (other.pixel_width, other.pixel_height)
            // The same mode can be reported as 59.94 or 59.95 Hz, depending on its fraction.
            && self.refresh_mhz.abs_diff(other.refresh_mhz) <= 20
    }

    fn describe(&self) -> String {
        format!(
            "{}x{} (signal {}x{}) at {},{} {}.{:03} Hz, rotated {}",
            self.width,
            self.height,
            self.pixel_width,
            self.pixel_height,
            self.x,
            self.y,
            self.refresh_mhz / 1000,
            self.refresh_mhz % 1000,
            self.rotation_degrees
        )
    }
}

/// Whether any two displays show the same picture.
pub fn has_mirrored_displays(layout: &[DisplayPlacement]) -> bool {
    layout
        .iter()
        .enumerate()
        .any(|(i, a)| layout[i + 1..].iter().any(|b| a.shows_same_picture(b)))
}

/// Whether exactly the displays of `before` are on and all of them show the same picture.
pub fn mirrors_all_of(now: &[DisplayPlacement], before: &[DisplayPlacement]) -> bool {
    now.len() > 1
        && now.len() == before.len()
        && before
            .iter()
            .all(|b| now.iter().any(|n| n.display == b.display))
        && now[1..].iter().all(|n| n.shows_same_picture(&now[0]))
}

/// Displays whose resolution or refresh rate is no longer the recorded one.
pub fn displays_with_other_mode<'a>(
    expected: &'a [DisplayPlacement],
    actual: &[DisplayPlacement],
) -> Vec<&'a DisplayPlacement> {
    expected
        .iter()
        .filter(|want| {
            actual
                .iter()
                .any(|got| got.display == want.display && !got.same_mode(want))
        })
        .collect()
}

/// Describes everything in which `actual` deviates from `expected`; empty means restored exactly.
pub fn layout_differences(
    expected: &[DisplayPlacement],
    actual: &[DisplayPlacement],
) -> Vec<String> {
    let mut differences = Vec::new();
    for want in expected {
        match actual.iter().find(|got| got.display == want.display) {
            None => differences.push(format!("{} is off", want.display)),
            Some(got)
                if (got.x, got.y) != (want.x, want.y)
                    || got.rotation_degrees != want.rotation_degrees
                    || !got.same_mode(want) =>
            {
                differences.push(format!(
                    "{} is {} instead of {}",
                    want.display,
                    got.describe(),
                    want.describe()
                ));
            }
            Some(_) => {}
        }
    }
    for got in actual {
        if !expected.iter().any(|want| want.display == got.display) {
            differences.push(format!("{} is on", got.display));
        }
    }
    differences
}

/// A connected monitor and the adapter output it can currently be addressed by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorTarget {
    pub monitor: String,
    /// What the user knows it by.
    pub name: String,
    pub adapter: u64,
    pub target_id: u32,
}

/// Whether the same monitors are connected, no matter in which order or under which adapter ID.
/// A recorded configuration must not be applied otherwise: Windows switches off every display it
/// does not mention, including one the user has just plugged in.
pub fn same_monitors(a: &[MonitorTarget], b: &[MonitorTarget]) -> bool {
    a.len() == b.len() && a.iter().all(|m| b.iter().any(|n| n.monitor == m.monitor))
}

/// Finds the current address of a recorded monitor. Windows gives adapters new IDs after a restart
/// or a driver reset, which makes recorded addresses invalid; the monitor path stays the same.
pub fn current_target<'a>(
    recorded: (u64, u32),
    then: &[MonitorTarget],
    now: &'a [MonitorTarget],
) -> Option<&'a MonitorTarget> {
    let monitor = then
        .iter()
        .find(|m| (m.adapter, m.target_id) == recorded)
        .map(|m| m.monitor.as_str())?;
    now.iter().find(|m| m.monitor == monitor)
}

/// Why displays were not mirrored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirrorError {
    /// Nothing was changed.
    Refused(String),
    /// The screens were switched over, but did not show the wanted result.
    Failed(String),
}

impl fmt::Display for MirrorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Refused(reason) | Self::Failed(reason)) = self;
        f.write_str(reason)
    }
}

/// The connected monitors, and those of them that are switched on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplaySet {
    pub connected: BTreeSet<String>,
    pub on: BTreeSet<String>,
}

/// Remembers a failed attempt to mirror. Each one makes the screens go black for seconds, so it is
/// not repeated until other displays are connected or switched on, or the user asks for it.
#[derive(Debug, Default)]
pub struct MirrorAttempts {
    failed: Option<(DisplaySet, Instant, String)>,
}

impl MirrorAttempts {
    /// A monitor may drop out for some seconds after its mode was changed. That still belongs to
    /// the attempt and must not start the next one.
    const AFTERMATH: Duration = Duration::from_secs(10);

    pub fn check(&self, displays: &DisplaySet) -> Result<(), String> {
        match &self.failed {
            Some((failed, _, reason)) if failed == displays => Err(format!(
                "Mirroring these displays has failed before and is not repeated automatically, \
                 because the screens go black each time. Ask for mirror mode to try it again. \
                 The reason was: {reason}"
            )),
            _ => Ok(()),
        }
    }

    pub fn record(&mut self, displays: DisplaySet, result: &Result<(), MirrorError>, now: Instant) {
        match result {
            Ok(()) => self.failed = None,
            Err(MirrorError::Failed(reason)) => {
                self.failed = Some((displays, now, reason.clone()));
            }
            Err(MirrorError::Refused(_)) => {}
        }
    }

    pub fn has_failed(&self) -> bool {
        self.failed.is_some()
    }

    /// Takes note of the displays after a change that Perdeon did not make.
    pub fn displays_changed(&mut self, displays: &DisplaySet, now: Instant) {
        self.failed.take_if(|(failed, at, _)| {
            failed != displays && now.saturating_duration_since(*at) > Self::AFTERMATH
        });
    }

    pub fn forget(&mut self) {
        self.failed = None;
    }
}

/// One active display of a desktop on which some displays are mirrored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameCandidate {
    pub monitor: String,
    /// Whether another display shows the same picture.
    pub mirrored: bool,
    /// Name of the desktop surface it shows, shared by displays mirrored in hardware.
    pub source_name: String,
    /// Names of unused surfaces on the same adapter, one of which it gets once extended.
    pub spare_names: Vec<String>,
    pub friendly_name: String,
}

/// Names displays while some are mirrored. Windows names surfaces, not monitors, so mirroring
/// takes `DISPLAY2` away from the monitor the user configured under that name. `remembered` holds
/// the names from the last extended layout; without it (Perdeon was restarted), the next unused
/// surface of the adapter is the best guess.
pub fn stable_display_names(
    displays: &[NameCandidate],
    remembered: &[(String, String)],
) -> Vec<String> {
    let mut names: Vec<Option<String>> = displays
        .iter()
        .map(|d| {
            if !d.mirrored && !d.source_name.is_empty() {
                return Some(d.source_name.clone());
            }
            remembered
                .iter()
                .find(|(monitor, _)| *monitor == d.monitor)
                .map(|(_, name)| name.clone())
        })
        .collect();
    let taken = |names: &[Option<String>], name: &str| {
        name.is_empty() || names.iter().any(|n| n.as_deref() == Some(name))
    };
    for i in 0..displays.len() {
        if names[i].is_none() && !taken(&names, &displays[i].source_name) {
            names[i] = Some(displays[i].source_name.clone());
        }
    }
    for i in 0..displays.len() {
        if names[i].is_none() {
            let d = &displays[i];
            names[i] = d
                .spare_names
                .iter()
                .chain(std::iter::once(&d.friendly_name))
                .find(|name| !taken(&names, name))
                .cloned();
        }
    }
    names
        .into_iter()
        .enumerate()
        .map(|(i, name)| name.unwrap_or_else(|| format!("DISPLAY_CLONE_{}", i + 1)))
        .collect()
}
