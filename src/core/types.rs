use std::fmt;

use serde::{Deserialize, Serialize};

/// Ekran koordinat sistemi üzerinde bir dikdörtgen (piksel cinsinden).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

impl Rect {
    pub const fn new(x: i16, y: i16, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(self) -> i32 {
        self.x as i32 + self.width as i32
    }

    pub const fn bottom(self) -> i32 {
        self.y as i32 + self.height as i32
    }

    pub const fn center(self) -> (i32, i32) {
        (
            self.x as i32 + (self.width as i32) / 2,
            self.y as i32 + (self.height as i32) / 2,
        )
    }

    pub const fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x as i32 && px < self.right() && py >= self.y as i32 && py < self.bottom()
    }

    /// Clamps `(px, py)` to the closest pixel inside `[x, x + width - 1] x [y, y + height - 1]`.
    pub fn clamp_point(self, px: i32, py: i32) -> (i16, i16) {
        let max_x = (self.right() - 1).max(self.x as i32);
        let max_y = (self.bottom() - 1).max(self.y as i32);
        let cx = px.clamp(self.x as i32, max_x) as i16;
        let cy = py.clamp(self.y as i32, max_y) as i16;
        (cx, cy)
    }

    pub fn distance_sq_to_point(self, px: i32, py: i32) -> i64 {
        let (cx, cy) = self.clamp_point(px, py);
        let dx = i64::from(px) - i64::from(cx);
        let dy = i64::from(py) - i64::from(cy);
        dx * dx + dy * dy
    }

    pub const fn intersects(self, other: Rect) -> bool {
        (self.x as i32) < other.right()
            && self.right() > (other.x as i32)
            && (self.y as i32) < other.bottom()
            && self.bottom() > (other.y as i32)
    }

    /// Whether both rectangles show part of the same desktop area. A strip of up to two pixels does
    /// not count: it comes from rounding scaled sizes of outputs that sit next to each other.
    pub fn overlaps(self, other: Rect) -> bool {
        const ROUNDING: i32 = 2;
        let width = self.right().min(other.right()) - i32::from(self.x.max(other.x));
        let height = self.bottom().min(other.bottom()) - i32::from(self.y.max(other.y));
        width > ROUNDING && height > ROUNDING
    }

    pub fn intersection_area(self, other: Rect) -> u64 {
        let x1 = i32::from(self.x).max(i32::from(other.x));
        let y1 = i32::from(self.y).max(i32::from(other.y));
        let x2 = self.right().min(other.right());
        let y2 = self.bottom().min(other.bottom());
        if x2 > x1 && y2 > y1 {
            (x2 - x1) as u64 * (y2 - y1) as u64
        } else {
            0
        }
    }
}

impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}{:+}{:+}", self.width, self.height, self.x, self.y)
    }
}

/// Rotation bit flags matching RandR (`ROTATE0=1, ROTATE90=2, ROTATE180=4, ROTATE270=8`).
pub const ROTATION_90_BIT: u16 = 2;
pub const ROTATION_270_BIT: u16 = 8;

/// Computes effective display `(width, height)` taking 90°/270° rotation into account.
pub const fn effective_dimensions(mode_width: u16, mode_height: u16, rotation: u16) -> (u16, u16) {
    if (rotation & (ROTATION_90_BIT | ROTATION_270_BIT)) != 0 {
        (mode_height, mode_width)
    } else {
        (mode_width, mode_height)
    }
}

/// Desktop scale factor (`physical / logical`), snapped to the 1/120 steps compositors use so the
/// rounding of logical sizes does not leak into restored scales. Implausible values become `1.0`.
pub fn scale_factor(physical: u16, logical: u16) -> f64 {
    if physical == 0 || logical == 0 || physical == logical {
        return 1.0;
    }
    let scale = (f64::from(physical) / f64::from(logical) * 120.0).round() / 120.0;
    if (0.25..=8.0).contains(&scale) {
        scale
    } else {
        1.0
    }
}

/// Logical desktop size of a panel mode after rotation and scaling.
pub fn logical_dimensions(
    mode_width: u16,
    mode_height: u16,
    rotation: u16,
    scale: f64,
) -> (u16, u16) {
    let (w, h) = effective_dimensions(mode_width, mode_height, rotation);
    let logical = |v: u16| {
        (f64::from(v) / scale)
            .round()
            .clamp(1.0, f64::from(u16::MAX)) as u16
    };
    (logical(w), logical(h))
}

/// Platform-independent display mode descriptor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModeInfo {
    pub id: u32,
    pub width: u16,
    pub height: u16,
    pub refresh_hz: f64,
}

impl ModeInfo {
    pub const fn pixel_count(&self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

impl fmt::Display for ModeInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}@{:.2}Hz", self.width, self.height, self.refresh_hz)
    }
}

/// Platform-independent connected/disconnected display descriptor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputInfo {
    pub id: u32,
    pub name: String,
    pub connected: bool,
    pub is_primary: bool,
    pub crtc: Option<u32>,
    pub geometry: Option<Rect>,
    pub current_mode: Option<ModeInfo>,
    pub preferred_mode: Option<ModeInfo>,
    pub available_modes: Vec<ModeInfo>,
    pub available_crtcs: Vec<u32>,
    pub rotation: u16,
    pub mm_width: u32,
    pub mm_height: u32,
}

/// Platform-independent multi-display topology snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenTopology {
    pub screen_width: u16,
    pub screen_height: u16,
    pub min_width: u16,
    pub max_width: u16,
    pub min_height: u16,
    pub max_height: u16,
    pub outputs: Vec<OutputInfo>,
}

impl ScreenTopology {
    pub fn find_output(&self, name: &str) -> Option<&OutputInfo> {
        self.outputs.iter().find(|o| o.name == name)
    }

    /// Desktop area of a connected output that is switched on.
    pub fn active_geometry(&self, name: &str) -> Option<Rect> {
        self.find_output(name)
            .filter(|o| o.connected)
            .and_then(|o| o.geometry)
    }

    /// Whether any two active outputs show the same desktop area.
    pub fn has_overlapping_outputs(&self) -> bool {
        let active: Vec<Rect> = self
            .outputs
            .iter()
            .filter(|o| o.connected)
            .filter_map(|o| o.geometry)
            .collect();
        active
            .iter()
            .enumerate()
            .any(|(i, a)| active[i + 1..].iter().any(|b| a.overlaps(*b)))
    }
}

/// Per-output snapshot record persisted in `state.json` for crash recovery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputSnapshot {
    pub name: String,
    pub is_primary: bool,
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
    pub refresh_hz: f64,
    pub mode_id: u32,
    pub rotation: u16,
    /// Panel mode size in physical pixels. `width`/`height` above are logical (scaled) sizes on
    /// HiDPI desktops. `0` when read from a `state.json` written before this field existed.
    #[serde(default)]
    pub mode_width: u16,
    #[serde(default)]
    pub mode_height: u16,
}

impl OutputSnapshot {
    pub const fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }

    /// Whether `output` is switched on exactly as recorded, apart from the primary flag.
    pub fn describes(&self, output: &OutputInfo) -> bool {
        output.geometry == Some(self.rect())
            && output.rotation == self.rotation
            && output.current_mode.as_ref().is_some_and(|m| {
                (m.width, m.height) == self.physical_size()
                    && (m.refresh_hz - self.refresh_hz).abs() < 0.05
            })
    }

    /// Panel mode size to restore, falling back to the logical size for older state files.
    pub const fn physical_size(&self) -> (u16, u16) {
        if self.mode_width > 0 && self.mode_height > 0 {
            (self.mode_width, self.mode_height)
        } else {
            effective_dimensions(self.width, self.height, self.rotation)
        }
    }

    /// Desktop scale factor this output had when it was captured.
    pub fn scale(&self) -> f64 {
        let (mode_width, mode_height) = self.physical_size();
        let (physical_width, _) = effective_dimensions(mode_width, mode_height, self.rotation);
        scale_factor(physical_width, self.width)
    }
}

/// Display layout snapshot captured before entering mirror mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplaySnapshot {
    pub outputs: Vec<OutputSnapshot>,
}

impl DisplaySnapshot {
    pub fn capture(topology: &ScreenTopology) -> Self {
        let outputs = topology
            .outputs
            .iter()
            .filter(|o| o.connected)
            .filter_map(|o| {
                let geom = o.geometry?;
                let mode = o.current_mode.as_ref()?;
                Some(OutputSnapshot {
                    name: o.name.clone(),
                    is_primary: o.is_primary,
                    x: geom.x,
                    y: geom.y,
                    width: geom.width,
                    height: geom.height,
                    refresh_hz: mode.refresh_hz,
                    mode_id: mode.id,
                    rotation: o.rotation,
                    mode_width: mode.width,
                    mode_height: mode.height,
                })
            })
            .collect();
        Self { outputs }
    }

    pub fn find(&self, name: &str) -> Option<&OutputSnapshot> {
        self.outputs.iter().find(|o| o.name == name)
    }

    /// Captures the current layout but keeps what is known about outputs that are not active right
    /// now, so a monitor that was unplugged or asleep gets its previous place back. That place is
    /// kept relative to the primary, which often moves to `(0, 0)` when its neighbour goes away.
    pub fn refreshed(&self, topology: &ScreenTopology) -> Self {
        let mut next = Self::capture(topology);
        let anchor = self
            .outputs
            .iter()
            .find(|o| o.is_primary)
            .and_then(|old| next.find(&old.name).map(|new| (old.rect(), new.rect())));
        for known in &self.outputs {
            if next.find(&known.name).is_some() {
                continue;
            }
            let (x, y) = anchor.map_or((known.x, known.y), |(old, new)| {
                // An output right of or below the primary keeps touching that edge after a resize.
                let edge = |at: i16, old_at: i16, new_at: i16, old_len: u16, new_len: u16| {
                    let mut moved = i32::from(at) + i32::from(new_at) - i32::from(old_at);
                    if i32::from(at) >= i32::from(old_at) + i32::from(old_len) {
                        moved += i32::from(new_len) - i32::from(old_len);
                    }
                    moved.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
                };
                (
                    edge(known.x, old.x, new.x, old.width, new.width),
                    edge(known.y, old.y, new.y, old.height, new.height),
                )
            });
            next.outputs.push(OutputSnapshot {
                is_primary: false,
                x,
                y,
                ..known.clone()
            });
        }
        next
    }
}

/// Layout found before Perdeon changed it for the first time. It is put back on a clean quit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OriginalLayout {
    /// Outputs that were switched on.
    pub layout: DisplaySnapshot,
    /// Connected outputs that were switched off.
    #[serde(default)]
    pub switched_off: Vec<String>,
    /// Whether the user had mirrored the outputs already.
    #[serde(default)]
    pub mirrored: bool,
    /// The output marked as primary if `layout` has no place for it: it was off, like the panel
    /// behind a closed lid, or another one has taken its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unplaced_primary: Option<String>,
}

impl OriginalLayout {
    pub fn capture(topology: &ScreenTopology) -> Self {
        Self {
            layout: DisplaySnapshot::capture(topology),
            switched_off: topology
                .outputs
                .iter()
                .filter(|o| o.connected && o.geometry.is_none())
                .map(|o| o.name.clone())
                .collect(),
            mirrored: topology.has_overlapping_outputs(),
            unplaced_primary: topology
                .outputs
                .iter()
                .find(|o| o.is_primary && (!o.connected || o.geometry.is_none()))
                .map(|o| o.name.clone()),
        }
    }
}

/// Target per-output display layout entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputPlan {
    pub output_id: u32,
    pub name: String,
    pub crtc: u32,
    pub x: i16,
    pub y: i16,
    pub mode_id: u32,
    pub width: u16,
    pub height: u16,
    pub rotation: u16,
    pub is_primary: bool,
}

/// Full display layout transition plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutPlan {
    pub screen_width: u16,
    pub screen_height: u16,
    pub primary_output_id: u32,
    pub outputs: Vec<OutputPlan>,
}

/// Permitted motion directions across a one-way pointer barrier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct BarrierDirectionMask(pub u32);

impl BarrierDirectionMask {
    pub const BLOCK_ALL: Self = Self(0);
    pub const ALLOW_POSITIVE_X: Self = Self(1 << 0);
    pub const ALLOW_POSITIVE_Y: Self = Self(1 << 1);
    pub const ALLOW_NEGATIVE_X: Self = Self(1 << 2);
    pub const ALLOW_NEGATIVE_Y: Self = Self(1 << 3);

    pub const fn bits(self) -> u32 {
        self.0
    }
}

/// Directional pointer barrier line segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BarrierLine {
    pub x1: u16,
    pub y1: u16,
    pub x2: u16,
    pub y2: u16,
    #[serde(default)]
    pub allowed_directions: BarrierDirectionMask,
}

/// Active display operating mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffectiveMode {
    Poster,
    Mirror,
}

impl EffectiveMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Poster => "poster",
            Self::Mirror => "mirror",
        }
    }
}

impl fmt::Display for EffectiveMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Control ownership policy (automatic rules vs explicit manual hold).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlMode {
    Auto,
    ManualPoster,
    ManualMirror,
}

impl ControlMode {
    pub const fn is_auto(self) -> bool {
        matches!(self, Self::Auto)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ManualPoster | Self::ManualMirror => "manual",
        }
    }
}

/// Requested mode command from CLI, GUI, MCP, IPC, or D-Bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestedMode {
    Auto,
    Poster,
    Mirror,
}

impl RequestedMode {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "otomatik" => Ok(Self::Auto),
            "poster" | "perde" => Ok(Self::Poster),
            "mirror" | "ayna" => Ok(Self::Mirror),
            other => Err(format!(
                "Invalid mode \"{other}\". Expected: auto, poster, mirror"
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Poster => "poster",
            Self::Mirror => "mirror",
        }
    }
}

/// Active pointer confinement implementation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JailBackendKind {
    XFixes,
    Polling,
    Win32ClipCursor,
    MacOsEventTap,
    MacOsPointerReturn,
    Unsupported,
    Disabled,
}

impl fmt::Display for JailBackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::XFixes => f.write_str("xfixes"),
            Self::Polling => f.write_str("polling"),
            Self::Win32ClipCursor => f.write_str("win32-clipcursor"),
            Self::MacOsEventTap => f.write_str("macos-event-tap"),
            Self::MacOsPointerReturn => f.write_str("macos-pointer-return"),
            Self::Unsupported => f.write_str("unsupported"),
            Self::Disabled => f.write_str("disabled"),
        }
    }
}
