use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fs4::fs_std::FileExt;
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

use crate::poster::check_pictures;
use crate::state::unique_temp_path;

pub const CURRENT_CONFIG_SCHEMA_VERSION: u32 = 1;

/// Last `ui.language` seen by this process. A process works on one config, and an error about that
/// config has to be readable even where the config itself is out of reach (IPC, MCP, `Display`).
static MESSAGE_LANGUAGE: AtomicU8 = AtomicU8::new(UiLanguage::Auto as u8);

pub(crate) fn messages_in_turkish() -> bool {
    let language = MESSAGE_LANGUAGE.load(Ordering::Relaxed);
    if language == UiLanguage::Auto as u8 {
        UiLanguage::Auto.is_turkish()
    } else {
        language == UiLanguage::Tr as u8
    }
}

fn note_message_language(raw_config: &str) {
    let language = raw_config.parse::<toml::Table>().ok().and_then(|doc| {
        let ui = doc.get("ui")?;
        UiLanguage::deserialize(ui.get("language")?.clone()).ok()
    });
    if let Some(language) = language {
        MESSAGE_LANGUAGE.store(language as u8, Ordering::Relaxed);
    }
}

/// Formats a config message in the user's `ui.language`.
macro_rules! localized {
    ($tr:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if messages_in_turkish() {
            format!($tr $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}

/// Yapılandırma yükleme, doğrulama, kaydetme ve kurtarma hataları.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("{}", localized!("Yapılandırma dosyası okunamadı ({}): {}", "Could not read the config file ({}): {}", .path.display(), .source))]
    ReadFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{}", localized!("Yapılandırma dosyası yazılamadı ({}): {}", "Could not write the config file ({}): {}", .path.display(), .source))]
    WriteFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{}", localized!("Yapılandırma yedeği yazılamadı, değişiklik kaydedilmedi ({}): {}", "Could not write the config backup, so nothing was changed ({}): {}", .path.display(), .source))]
    BackupFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{}", localized!("Yapılandırma TOML ayrıştırma hatası ({}): {}", "The config file is not valid ({}): {}", .path.display(), .source))]
    ParseFailed {
        path: PathBuf,
        // Boxed: unboxed it makes every `Result<_, ConfigError>` large enough for clippy to reject.
        #[source]
        source: Box<toml::de::Error>,
    },

    #[error("{}", localized!("Geçersiz yapılandırma: {}", "Invalid configuration: {}", .0))]
    Validation(String),

    #[error("{}", localized!("Yapılandırma geri yükleme yedeği bulunamadı: {}", "There is no config backup to restore: {}", .path.display()))]
    BackupNotFound { path: PathBuf },

    #[error("{}", localized!("Başka bir program yapılandırmayı {} sn boyunca kilitli tuttu, değişiklik kaydedilmedi ({})", "Another program kept the config locked for {} s, so nothing was changed ({})", LOCK_LIMIT.as_secs(), .path.display()))]
    Locked { path: PathBuf },
}

/// Result of recovering from a corrupted config file.
#[derive(Debug, Clone)]
pub struct CorruptRecoveryReport {
    pub original_path: PathBuf,
    /// Where the broken file is now. That is its old place if nothing could be written.
    pub backup_path: PathBuf,
    pub parse_error: String,
    pub recovered_config: Config,
}

/// What [`Config::rollback`] did.
#[derive(Debug, Clone)]
pub struct Rollback {
    pub config: Config,
    /// `false` if the config already was the backup.
    pub changed: bool,
    /// Where the replaced file is now, if there was one.
    pub kept: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub general: GeneralConfig,
    #[serde(default)]
    pub poster: PosterConfig,
    #[serde(default)]
    pub mirror: MirrorConfig,
    #[serde(default)]
    pub triggers: TriggersConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileOverride>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_CONFIG_SCHEMA_VERSION,
            general: GeneralConfig::default(),
            poster: PosterConfig::default(),
            mirror: MirrorConfig::default(),
            triggers: TriggersConfig::default(),
            ui: UiConfig::default(),
            profiles: BTreeMap::new(),
        }
    }
}

/// Optional named profile overrides that can be applied via CLI, GUI, MCP, or schedule.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Optional logo path to apply. To explicitly clear the logo, set `clear_logo = true`.
    /// (TOML cannot serialize `null`, so `Option<Option<String>>` is intentionally avoided.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_logo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_color: Option<HexColor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<FitMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection_mode: Option<ProtectionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer_policy: Option<PointerPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_mode: Option<String>,
}

impl ProfileOverride {
    /// Takes over the fields that `given` sets and keeps the others.
    pub(crate) fn update(&mut self, given: Self) {
        let Self {
            description,
            background,
            logo,
            clear_logo,
            background_color,
            fit,
            protection_mode,
            pointer_policy,
            default_mode,
        } = given;
        // A logo and `clear_logo` contradict each other, so the one given now removes the other.
        let logo = logo.filter(|_| clear_logo != Some(true));
        if clear_logo == Some(true) {
            self.logo = None;
        } else if logo.is_some() {
            self.clear_logo = None;
        }
        self.description = description.or(self.description.take());
        self.background = background.or(self.background.take());
        self.logo = logo.or(self.logo.take());
        self.clear_logo = clear_logo.or(self.clear_logo);
        self.background_color = background_color.or(self.background_color);
        self.fit = fit.or(self.fit);
        self.protection_mode = protection_mode.or(self.protection_mode);
        self.pointer_policy = pointer_policy.or(self.pointer_policy);
        self.default_mode = default_mode.or(self.default_mode.take());
    }
}

/// Pointer confinement scope when poster mode is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerPolicy {
    /// Block entry into poster outputs while allowing free movement across all non-poster displays
    /// (safe for 3+ monitor desks with multiple working screens).
    #[default]
    BlockPosterOutputs,
    /// Confine pointer strictly inside the primary monitor.
    PrimaryOnly,
    /// Do not confine the pointer.
    Disabled,
}

impl PointerPolicy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BlockPosterOutputs => "block_poster_outputs",
            Self::PrimaryOnly => "primary_only",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "block_poster_outputs" | "block-poster-outputs" | "poster" | "posters" => {
                Ok(Self::BlockPosterOutputs)
            }
            "primary_only" | "primary-only" | "primary" => Ok(Self::PrimaryOnly),
            "disabled" | "off" | "none" => Ok(Self::Disabled),
            other => Err(format!(
                "Invalid pointer_policy \"{other}\". Expected: block_poster_outputs, primary_only, disabled"
            )),
        }
    }
}

/// How firmly macOS holds the pointer. The other systems need no permission for their own way, so
/// this changes nothing there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerGuard {
    /// Strict for those who have already given the permission, standard for everyone else.
    #[default]
    Auto,
    /// Puts the pointer back as soon as it is on a poster. Needs no permission.
    Standard,
    /// Lets no movement onto a poster at all. Needs the Accessibility permission, and works like
    /// `Standard` until it is there.
    Strict,
}

impl PointerGuard {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Standard => "standard",
            Self::Strict => "strict",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "standard" => Ok(Self::Standard),
            "strict" => Ok(Self::Strict),
            other => Err(format!(
                "Invalid pointer_guard \"{other}\". Expected: auto, standard, strict"
            )),
        }
    }

    /// Whether the permission is used, if it is there.
    pub const fn uses_permission(self) -> bool {
        !matches!(self, Self::Standard)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GeneralConfig {
    #[serde(default = "default_auto")]
    pub primary: String,
    #[serde(default)]
    pub poster_outputs: PosterOutputsSpec,
    #[serde(default = "default_true")]
    pub pointer_jail: bool,
    #[serde(default)]
    pub pointer_policy: PointerPolicy,
    #[serde(default)]
    pub pointer_guard: PointerGuard,
    #[serde(default = "default_true")]
    pub poster_on_sleep: bool,
    #[serde(default = "default_true")]
    pub listen_randr: bool,
    #[serde(default = "default_poll_ms")]
    pub poll_ms: u64,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            primary: default_auto(),
            poster_outputs: PosterOutputsSpec::Auto,
            pointer_jail: true,
            pointer_policy: PointerPolicy::BlockPosterOutputs,
            pointer_guard: PointerGuard::Auto,
            poster_on_sleep: true,
            listen_randr: true,
            poll_ms: default_poll_ms(),
        }
    }
}

impl GeneralConfig {
    /// Turns confinement on or off without forgetting the policy that was chosen.
    pub(crate) fn switch_pointer_jail(&mut self, on: bool) {
        self.pointer_jail = on;
        if on && self.pointer_policy == PointerPolicy::Disabled {
            self.pointer_policy = PointerPolicy::BlockPosterOutputs;
        }
    }

    /// Resolves effective pointer policy preserving full backward compatibility with `pointer_jail = false`.
    pub fn effective_pointer_policy(&self) -> PointerPolicy {
        if !self.pointer_jail {
            PointerPolicy::Disabled
        } else {
            self.pointer_policy
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PosterOutputsSpec {
    #[default]
    Auto,
    Outputs(Vec<String>),
}

impl Serialize for PosterOutputsSpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Auto => serializer.serialize_str("auto"),
            Self::Outputs(list) => list.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for PosterOutputsSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PosterOutputsVisitor;

        impl<'de> Visitor<'de> for PosterOutputsVisitor {
            type Value = PosterOutputsSpec;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&localized!(
                    "\"auto\" veya çıktı adlarından oluşan bir dizi (örn. [\"HDMI-2\"])",
                    "\"auto\" or a list of output names (for example [\"HDMI-2\"])"
                ))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if v.eq_ignore_ascii_case("auto") {
                    Ok(PosterOutputsSpec::Auto)
                } else {
                    Err(E::custom(localized!(
                        "poster_outputs tek metin olduğunda yalnız \"auto\" olabilir, alınan: \"{v}\"",
                        "poster_outputs must be \"auto\" or a list of output names, got \"{v}\""
                    )))
                }
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut outputs = Vec::new();
                while let Some(item) = seq.next_element::<String>()? {
                    let trimmed = item.trim();
                    if trimmed.is_empty() {
                        return Err(de::Error::custom(localized!(
                            "poster_outputs içinde boş çıktı adı olamaz",
                            "poster_outputs must not contain an empty output name"
                        )));
                    }
                    outputs.push(trimmed.to_string());
                }
                if outputs.is_empty() {
                    return Err(de::Error::custom(localized!(
                        "poster_outputs listesi boş olamaz; tüm ikincil ekranlar için \"auto\" kullanın",
                        "poster_outputs must not be empty; use \"auto\" for all secondary displays"
                    )));
                }
                Ok(PosterOutputsSpec::Outputs(outputs))
            }
        }

        deserializer.deserialize_any(PosterOutputsVisitor)
    }
}

/// Semantic distinction between decorative curtain (`standard`) and active privacy shield (`strict`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProtectionMode {
    /// Standard curtain: covers desktop wallpaper and icons, stays beneath normal windows
    /// (`ewmh-below` / `desktop`). Best when secondary screen is purely a decorative poster.
    #[default]
    Standard,
    /// Strict curtain: keeps the poster raised above normal windows (`_NET_WM_STATE_ABOVE` /
    /// top overlay) and optionally evacuates stray managed windows back to the primary monitor.
    /// Note: on X11 this is a UX/accidental-exposure shield, not a kernel security boundary.
    Strict,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PosterConfig {
    #[serde(default)]
    pub background: String,
    /// Playback rate as an integer percentage. A poster always starts silent unless explicitly set.
    #[serde(default = "normal_speed")]
    pub video_speed: u16,
    #[serde(default = "default_true")]
    pub video_loop: bool,
    #[serde(default)]
    pub video_paused: bool,
    #[serde(default = "default_true")]
    pub video_muted: bool,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default = "default_logo_width")]
    pub logo_width: LogoWidth,
    #[serde(default)]
    pub logo_position: LogoPosition,
    #[serde(default)]
    pub fit: FitMode,
    #[serde(default = "default_background_color")]
    pub background_color: HexColor,
    #[serde(default)]
    pub window_mode: WindowMode,
    #[serde(default)]
    pub protection_mode: ProtectionMode,
    /// When set, overrides whether strict protection moves stray normal windows off poster outputs.
    /// Defaults to `true` in `ProtectionMode::Strict` and `false` in `ProtectionMode::Standard`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evacuate_windows: Option<bool>,
}

fn normal_speed() -> u16 {
    100
}

impl Default for PosterConfig {
    fn default() -> Self {
        Self {
            background: String::new(),
            video_speed: normal_speed(),
            video_loop: true,
            video_paused: false,
            video_muted: true,
            logo: None,
            logo_width: default_logo_width(),
            logo_position: LogoPosition::Center,
            fit: FitMode::Zoom,
            background_color: default_background_color(),
            window_mode: WindowMode::EwmhBelow,
            protection_mode: ProtectionMode::Standard,
            evacuate_windows: None,
        }
    }
}

impl PosterConfig {
    pub fn preset(&self) -> Option<crate::presets::Preset> {
        crate::presets::Preset::lookup(self.background.trim())
    }

    pub fn is_video(&self) -> bool {
        self.preset().map_or_else(
            || crate::video::is_video_path(Path::new(self.background.trim())),
            |p| p.animated(),
        )
    }

    pub fn select_background(&mut self, background: String) {
        if self.background != background {
            self.video_paused = false;
            self.video_muted = true;
            self.background = background;
        }
    }

    pub fn background_path(&self) -> Option<PathBuf> {
        let trimmed = self.background.trim();
        if trimmed.is_empty() || self.preset().is_some() {
            None
        } else {
            Some(expand_tilde(trimmed))
        }
    }

    pub fn logo_path(&self) -> Option<PathBuf> {
        self.logo
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(expand_tilde)
    }

    pub fn is_strict(&self) -> bool {
        self.protection_mode == ProtectionMode::Strict
            || self.window_mode == WindowMode::StrictAbove
    }

    pub fn should_evacuate_windows(&self) -> bool {
        self.evacuate_windows.unwrap_or_else(|| self.is_strict())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LogoWidth {
    Percent(f64),
    Pixels(u32),
}

impl LogoWidth {
    pub fn resolve(self, target_width: u32) -> u32 {
        match self {
            Self::Percent(pct) => ((target_width as f64) * (pct / 100.0)).round().max(1.0) as u32,
            Self::Pixels(px) => px.max(1),
        }
    }
}

impl fmt::Display for LogoWidth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Percent(pct) => write!(f, "{pct}%"),
            Self::Pixels(px) => write!(f, "{px}px"),
        }
    }
}

impl Serialize for LogoWidth {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for LogoWidth {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse_logo_width(&raw).map_err(de::Error::custom)
    }
}

pub fn parse_logo_width(raw: &str) -> Result<LogoWidth, String> {
    let s = raw.trim();
    if let Some(num) = s.strip_suffix('%') {
        let pct: f64 = num.trim().parse().map_err(|_| {
            localized!(
                "geçersiz yüzde değeri: \"{raw}\"",
                "invalid percentage: \"{raw}\""
            )
        })?;
        if !pct.is_finite() || pct <= 0.0 || pct > 100.0 {
            return Err(localized!(
                "logo_width yüzdesi (0, 100] aralığında olmalı, alınan: \"{raw}\"",
                "logo_width must be above 0% and at most 100%, got \"{raw}\""
            ));
        }
        Ok(LogoWidth::Percent(pct))
    } else if let Some(num) = s.strip_suffix("px") {
        let px: u32 = num.trim().parse().map_err(|_| {
            localized!(
                "geçersiz piksel değeri: \"{raw}\"",
                "invalid pixel value: \"{raw}\""
            )
        })?;
        if px == 0 {
            return Err(localized!(
                "logo_width pikseli 0'dan büyük olmalı",
                "logo_width must be larger than 0 pixels"
            ));
        }
        Ok(LogoWidth::Pixels(px))
    } else if let Ok(px) = s.parse::<u32>() {
        if px == 0 {
            return Err(localized!(
                "logo_width pikseli 0'dan büyük olmalı",
                "logo_width must be larger than 0 pixels"
            ));
        }
        Ok(LogoWidth::Pixels(px))
    } else {
        Err(localized!(
            "logo_width \"24%\" veya \"800px\" biçiminde olmalı, alınan: \"{raw}\"",
            "logo_width must look like \"24%\" or \"800px\", got \"{raw}\""
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogoPosition {
    #[default]
    Center,
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FitMode {
    #[default]
    Zoom,
    Fit,
    Stretch,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowMode {
    /// EWMH managed borderless window with `_NET_WM_STATE_BELOW` + skip-taskbar/pager/sticky.
    /// Sits strictly above desktop wallpaper & desktop icons, strictly below normal windows and panels.
    #[default]
    EwmhBelow,
    /// EWMH managed borderless window with `_NET_WM_STATE_ABOVE` + skip-taskbar/pager/sticky.
    /// Keeps the poster raised over normal application windows on secondary monitors.
    StrictAbove,
    /// EWMH `_NET_WM_WINDOW_TYPE_DESKTOP` window.
    Desktop,
    /// Override-redirect window (stacked below in standard mode, above in strict mode).
    Override,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HexColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl HexColor {
    pub const fn rgba(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

impl fmt::Display for HexColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.a == 255 {
            write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            write!(
                f,
                "#{:02x}{:02x}{:02x}{:02x}",
                self.r, self.g, self.b, self.a
            )
        }
    }
}

impl Serialize for HexColor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for HexColor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse_hex_color(&raw).map_err(de::Error::custom)
    }
}

pub fn parse_hex_color(raw: &str) -> Result<HexColor, String> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    let parse_byte = |s: &str| {
        u8::from_str_radix(s, 16).map_err(|_| {
            localized!(
                "geçersiz hex renk değeri: \"{raw}\"",
                "invalid hex color: \"{raw}\""
            )
        })
    };
    match hex.len() {
        3 => {
            let r = parse_byte(&hex[0..1])?;
            let g = parse_byte(&hex[1..2])?;
            let b = parse_byte(&hex[2..3])?;
            Ok(HexColor {
                r: (r << 4) | r,
                g: (g << 4) | g,
                b: (b << 4) | b,
                a: 255,
            })
        }
        6 => Ok(HexColor {
            r: parse_byte(&hex[0..2])?,
            g: parse_byte(&hex[2..4])?,
            b: parse_byte(&hex[4..6])?,
            a: 255,
        }),
        8 => Ok(HexColor {
            r: parse_byte(&hex[0..2])?,
            g: parse_byte(&hex[2..4])?,
            b: parse_byte(&hex[4..6])?,
            a: parse_byte(&hex[6..8])?,
        }),
        _ => Err(localized!(
            "background_color #RRGGBB biçiminde olmalı (örn. #101014), alınan: \"{raw}\"",
            "background_color must look like #RRGGBB (for example #101014), got \"{raw}\""
        )),
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MirrorConfig {
    #[serde(default)]
    pub restore_mode: RestoreMode,
    #[serde(default = "default_max_refresh")]
    pub max_refresh: f64,
    #[serde(default)]
    pub placement: Placement,
    #[serde(default = "default_grace_ms")]
    pub grace_ms: u64,
}

impl Default for MirrorConfig {
    fn default() -> Self {
        Self {
            restore_mode: RestoreMode::Snapshot,
            max_refresh: default_max_refresh(),
            placement: Placement::RightOfPrimary,
            grace_ms: default_grace_ms(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum RestoreMode {
    #[default]
    Snapshot,
    Max,
    Explicit {
        width: u16,
        height: u16,
        refresh: Option<f64>,
    },
}

impl fmt::Display for RestoreMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Snapshot => f.write_str("snapshot"),
            Self::Max => f.write_str("max"),
            Self::Explicit {
                width,
                height,
                refresh: Some(rate),
            } => write!(f, "{width}x{height}@{rate}"),
            Self::Explicit {
                width,
                height,
                refresh: None,
            } => write!(f, "{width}x{height}"),
        }
    }
}

impl Serialize for RestoreMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for RestoreMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse_restore_mode(&raw).map_err(de::Error::custom)
    }
}

pub fn parse_restore_mode(raw: &str) -> Result<RestoreMode, String> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("snapshot") {
        return Ok(RestoreMode::Snapshot);
    }
    if s.eq_ignore_ascii_case("max") {
        return Ok(RestoreMode::Max);
    }
    let (dims, rate_part) = match s.split_once('@') {
        Some((d, r)) => (d.trim(), Some(r.trim())),
        None => (s, None),
    };
    let (w_str, h_str) = dims
        .split_once('x')
        .or_else(|| dims.split_once('X'))
        .ok_or_else(|| {
            localized!(
                "restore_mode \"snapshot\", \"max\" veya \"<GxY>[@<Hz>]\" olmalı, alınan: \"{raw}\"",
                "restore_mode must be \"snapshot\", \"max\" or \"<W>x<H>[@<Hz>]\", got \"{raw}\""
            )
        })?;
    let width: u16 = w_str
        .trim()
        .parse()
        .map_err(|_| localized!("geçersiz genişlik: \"{raw}\"", "invalid width: \"{raw}\""))?;
    let height: u16 = h_str
        .trim()
        .parse()
        .map_err(|_| localized!("geçersiz yükseklik: \"{raw}\"", "invalid height: \"{raw}\""))?;
    if width == 0 || height == 0 {
        return Err(localized!(
            "çözünürlük 0 olamaz: \"{raw}\"",
            "the resolution must not be 0: \"{raw}\""
        ));
    }
    let refresh = match rate_part {
        Some(r) => {
            let hz: f64 = r.parse().map_err(|_| {
                localized!(
                    "geçersiz tazeleme hızı: \"{raw}\"",
                    "invalid refresh rate: \"{raw}\""
                )
            })?;
            if !hz.is_finite() || hz <= 0.0 {
                return Err(localized!(
                    "tazeleme hızı pozitif olmalı: \"{raw}\"",
                    "the refresh rate must be positive: \"{raw}\""
                ));
            }
            Some(hz)
        }
        None => None,
    };
    Ok(RestoreMode::Explicit {
        width,
        height,
        refresh,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    #[default]
    RightOfPrimary,
    LeftOfPrimary,
    AbovePrimary,
    BelowPrimary,
}

/// Automation policy governing automatic mirror triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AutomationPolicy {
    /// Switch automatically when a configured trigger fires (default).
    #[default]
    Auto,
    /// Do not mirror automatically until explicitly approved/confirmed by the user (`mode mirror`).
    /// Active triggers are reported in status (`pending_confirmation = true`).
    Confirm,
    /// Ignore automatic process/session/schedule triggers (manual mode controls still work).
    Disabled,
}

/// Optional deterministic automation rule with explicit priority.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationRule {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Higher priority wins when multiple rules are simultaneously active (default: 50).
    #[serde(default = "default_rule_priority")]
    pub priority: i32,
    /// Match condition.
    pub when: RuleTrigger,
    /// Action to take, for example `{ type = "mirror" }` or
    /// `{ type = "apply_profile", profile = "<name>" }`.
    pub action: RuleAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleTrigger {
    Process {
        name: String,
    },
    WindowClass {
        pattern: String,
    },
    WindowTitle {
        pattern: String,
    },
    ExternalSession,
    Schedule {
        start_hhmm: String,
        end_hhmm: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleAction {
    Mirror,
    Poster,
    ApplyProfile { profile: String },
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TriggersConfig {
    #[serde(default = "default_processes")]
    pub processes: Vec<String>,
    #[serde(default = "default_poll_ms")]
    pub poll_ms: u64,
    #[serde(default)]
    pub session_timeout_min: u64,
    #[serde(default)]
    pub policy: AutomationPolicy,
    /// Filter process triggers to only match processes owned by the current OS user (default: true).
    #[serde(default = "default_true")]
    pub match_current_user_only: bool,
    /// Optional structured priority rules evaluated alongside `processes`.
    #[serde(default)]
    pub rules: Vec<AutomationRule>,
}

impl Default for TriggersConfig {
    fn default() -> Self {
        Self {
            processes: default_processes(),
            poll_ms: default_poll_ms(),
            session_timeout_min: 0,
            policy: AutomationPolicy::Auto,
            match_current_user_only: true,
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLanguage {
    #[default]
    Auto,
    Tr,
    En,
}

impl UiLanguage {
    /// `auto` follows the locale this process was started with. Windows and the macOS Finder set
    /// none, so the language of the system decides there.
    pub fn is_turkish(self) -> bool {
        match self {
            Self::Tr => true,
            Self::En => false,
            Self::Auto => ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
                .map_or_else(system_is_turkish, |locale| {
                    locale.to_ascii_lowercase().starts_with("tr")
                }),
        }
    }
}

#[cfg(target_os = "windows")]
use perdeon_native::win32::system_is_turkish;

#[cfg(target_os = "macos")]
use perdeon_native::macos::system_is_turkish;

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn system_is_turkish() -> bool {
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UiTheme {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UiConfig {
    #[serde(default)]
    pub tray: bool,
    #[serde(default)]
    pub notify: bool,
    #[serde(default)]
    pub language: UiLanguage,
    #[serde(default)]
    pub theme: UiTheme,
}

fn default_schema_version() -> u32 {
    CURRENT_CONFIG_SCHEMA_VERSION
}

fn default_rule_priority() -> i32 {
    50
}

fn default_auto() -> String {
    "auto".to_string()
}

fn default_true() -> bool {
    true
}

fn default_poll_ms() -> u64 {
    500
}

fn default_logo_width() -> LogoWidth {
    LogoWidth::Percent(24.0)
}

fn default_background_color() -> HexColor {
    HexColor {
        r: 0x10,
        g: 0x10,
        b: 0x14,
        a: 255,
    }
}

fn default_max_refresh() -> f64 {
    30.0
}

fn default_grace_ms() -> u64 {
    2000
}

fn default_processes() -> Vec<String> {
    vec![
        "xfreerdp3".to_string(),
        "xfreerdp".to_string(),
        "remmina".to_string(),
        "wlfreerdp".to_string(),
    ]
}

/// Platform-standard configuration directory:
/// - Linux: `$XDG_CONFIG_HOME/perdeon` or `~/.config/perdeon`
/// - Windows: `%APPDATA%\Perdeon`
/// - macOS: `~/Library/Application Support/Perdeon`
pub fn default_config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(appdata).join("Perdeon");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Perdeon");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(xdg).join("perdeon")
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(home).join(".config").join("perdeon")
    } else {
        PathBuf::from(".")
    }
}

/// Platform-standard user data directory (user posters, logos, local plugins).
pub fn default_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(local).join("Perdeon").join("data");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Perdeon")
                .join("data");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(xdg).join("perdeon")
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("perdeon")
    } else {
        PathBuf::from(".perdeon-data")
    }
}

/// Platform-standard default configuration file path.
pub fn default_config_path() -> PathBuf {
    default_config_dir().join("config.toml")
}

/// Backup path paired with a given config file (used for atomic rollback).
pub fn config_backup_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.toml");
    path.with_file_name(format!("{name}.bak"))
}

/// Advisory write-lock path paired with a given config file.
fn config_lock_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.toml");
    path.with_file_name(format!(".{name}.lock"))
}

/// Başındaki `~` veya `~/` ifadesini kullanıcının ev dizinine genişletir.
pub fn expand_tilde(input: &str) -> PathBuf {
    let trimmed = input.trim();
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty());
    if trimmed == "~" {
        if let Some(h) = home {
            return PathBuf::from(h);
        }
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        if let Some(h) = home {
            return PathBuf::from(h).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

impl Config {
    /// Whether anything can start sharing without the user.
    pub fn shares_by_itself(&self) -> bool {
        self.triggers.policy != AutomationPolicy::Disabled && self.watches_something()
    }

    pub fn watches_something(&self) -> bool {
        !self.triggers.processes.is_empty() || self.triggers.rules.iter().any(|rule| rule.enabled)
    }

    /// Dosyadan yapılandırmayı okur; yoksa yeni kullanıcılar için varsayılan şablonla başlatır.
    pub fn load_or_default(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        Self::load(path)
    }

    /// Attempts to load a config file; if it is corrupted or fails validation, quarantines the
    /// broken file atomically to `<file>.corrupt.<epoch>.<pid>` (never destroying user data),
    /// attempts to restore a valid `.bak` backup if present, otherwise falls back to defaults.
    pub fn load_or_recover_corrupt(
        path: &Path,
    ) -> Result<Result<Self, CorruptRecoveryReport>, ConfigError> {
        if !path.exists() {
            return Ok(Ok(Self::default()));
        }
        match Self::load(path) {
            Ok(cfg) => Ok(Ok(cfg)),
            Err(ConfigError::ParseFailed { source, .. }) => {
                Self::quarantine_and_recover(path, source.to_string())
            }
            Err(ConfigError::Validation(msg)) => Self::quarantine_and_recover(path, msg),
            // Not UTF-8: saved by an editor or a shell that uses another encoding.
            Err(ConfigError::ReadFailed { source, .. })
                if source.kind() == std::io::ErrorKind::InvalidData =>
            {
                Self::quarantine_and_recover(path, source.to_string())
            }
            Err(other) => Err(other),
        }
    }

    fn quarantine_and_recover(
        path: &Path,
        reason: String,
    ) -> Result<Result<Self, CorruptRecoveryReport>, ConfigError> {
        let lock = ConfigLock::acquire(path);
        // Another writer may have repaired the file while this process waited for the lock.
        if let Ok(cfg) = Self::load(path) {
            return Ok(Ok(cfg));
        }
        let backup = fs::read_to_string(config_backup_path(path))
            .ok()
            .and_then(|raw| Self::parse_str(&raw).ok().map(|cfg| (raw, cfg)));
        let replaced = lock.and_then(|_lock| {
            replace_broken_file(path, backup.as_ref().map(|(raw, _)| raw.as_str()))
        });

        // The caller gets a usable config even if the disk is full. The broken file is still in its
        // place then, so the next start tries again instead of quietly using the defaults.
        let (backup_path, parse_error) = match replaced {
            Ok(copy) => (copy, reason),
            Err(err) => (path.to_path_buf(), format!("{reason}; {err}")),
        };
        Ok(Err(CorruptRecoveryReport {
            original_path: path.to_path_buf(),
            backup_path,
            parse_error,
            recovered_config: backup.map(|(_, cfg)| cfg).unwrap_or_default(),
        }))
    }

    /// Executes an exclusive read-modify-write transaction on `config.toml` under an OS advisory
    /// file lock (`fs4`) so concurrent CLI, GUI, and MCP writers never lose updates.
    ///
    /// A result equal to the current config is not written: rewriting it would replace the backup
    /// that `rollback` needs with the very state the user may want to leave.
    pub fn update_atomic<R, F>(path: &Path, dry_run: bool, mutate: F) -> Result<R, ConfigError>
    where
        F: FnOnce(&Config, Option<&str>) -> Result<(Option<Config>, R), ConfigError>,
    {
        Self::transaction(path, dry_run, false, mutate)
    }

    /// Like [`Config::update_atomic`], but also writes a config whose values did not change. Needed
    /// by migration, which only adds the `schema_version` key that loading already implies.
    pub(crate) fn rewrite_atomic<R, F>(
        path: &Path,
        dry_run: bool,
        mutate: F,
    ) -> Result<R, ConfigError>
    where
        F: FnOnce(&Config, Option<&str>) -> Result<(Option<Config>, R), ConfigError>,
    {
        Self::transaction(path, dry_run, true, mutate)
    }

    fn transaction<R, F>(
        path: &Path,
        dry_run: bool,
        rewrite_unchanged: bool,
        mutate: F,
    ) -> Result<R, ConfigError>
    where
        F: FnOnce(&Config, Option<&str>) -> Result<(Option<Config>, R), ConfigError>,
    {
        // A dry run must leave no trace, not even a lock file. It does not need the lock either:
        // writers replace the file with a rename, so a reader always sees one complete version.
        let _lock = if dry_run {
            None
        } else {
            Some(ConfigLock::acquire(path)?)
        };

        let existing_raw = read_existing(path)?;
        let current = match &existing_raw {
            Some(raw) => Self::parse_at(path, raw)?,
            None => Self::default(),
        };

        let (maybe_next, out) = mutate(&current, existing_raw.as_deref())?;
        if let Some(next) = maybe_next {
            next.validate_schema()?;
            if !dry_run {
                write_locked_config(&next, path, existing_raw.as_deref(), rewrite_unchanged)?;
            }
        }
        Ok(out)
    }

    /// Saves configuration atomically while:
    /// 1. Acquiring an advisory write lock so concurrent CLI/GUI/MCP writers never lose updates.
    /// 2. Preserving existing user comments and formatting via `toml_edit` when updating an existing file.
    /// 3. Writing a backup (`.bak`) of the prior valid file before replacing it (never clobbering
    ///    a good `.bak` with unparseable corrupt TOML).
    /// 4. Flushing to disk via `sync_all()` before atomic `rename`.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate_schema()?;
        let _lock = ConfigLock::acquire(path)?;
        let existing = read_existing(path)?;
        write_locked_config(self, path, existing.as_deref(), false)
    }

    /// Saves only what differs from `base`, the config this copy was loaded from, and returns the
    /// result. For editors that hold a copy for a long time (the GUI): a plain `save` would undo
    /// whatever the CLI or an MCP client changed in the meantime.
    pub fn save_changes_since(&self, base: &Self, path: &Path) -> Result<Self, ConfigError> {
        self.validate_schema()?;
        let _lock = ConfigLock::acquire(path)?;
        let existing = read_existing(path)?;
        let merged = match existing.as_deref().map(Self::parse_str) {
            Some(Ok(current)) => merge_changes(base, self, &current)?,
            _ => self.clone(),
        };
        write_locked_config(&merged, path, existing.as_deref(), false)?;
        Ok(merged)
    }

    /// Atomically restores the previous `.bak` backup created before the last save/migration,
    /// serialized under the exclusive config write lock.
    ///
    /// The file it replaces is kept under a name of its own before anything else changes. The backup
    /// stays as it is: it holds the state the user went back to, which recovery may need again, and
    /// repeating the rollback changes nothing.
    pub fn rollback(path: &Path) -> Result<Rollback, ConfigError> {
        let bak = config_backup_path(path);
        if !bak.is_file() {
            return Err(ConfigError::BackupNotFound { path: bak });
        }
        let _lock = ConfigLock::acquire(path)?;
        let content = fs::read_to_string(&bak).map_err(read_failed(&bak))?;
        let config = Self::parse_at(&bak, &content)?;
        // Read as bytes: a file that is not even text is one to roll back from.
        let replaced = match fs::read(path) {
            Ok(raw) if raw == content.as_bytes() => {
                return Ok(Rollback {
                    config,
                    changed: false,
                    kept: None,
                })
            }
            Ok(raw) => Some(raw),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(source) => return Err(read_failed(path)(source)),
        };
        let like = if replaced.is_some() { path } else { &bak };
        let staged = StagedFile::create(path, content.as_bytes(), like)?;
        let kept = replaced.map(|raw| {
            let copy = kept_copy_path(path, "before-rollback");
            write_backup(&copy, &raw, path).map(|()| copy)
        });
        let kept = kept.transpose()?;
        staged.commit()?;
        Ok(Rollback {
            config,
            changed: true,
            kept,
        })
    }

    /// Renders what `save()` would write without modifying the file on disk (for `--dry-run` / diff).
    pub fn render_for_path(&self, path: &Path) -> Result<String, ConfigError> {
        self.validate_schema()?;
        match read_existing(path)? {
            Some(existing) => render_preserving_comments(path, &existing, self),
            None => render_fresh(self),
        }
    }

    /// Applies a named profile override onto a cloned config without losing unrelated settings.
    pub fn with_profile_applied(&self, profile_name: &str) -> Result<Self, ConfigError> {
        let Some(profile) = self.profiles.get(profile_name) else {
            return Err(ConfigError::Validation(localized!(
                "Profil bulunamadı: \"{profile_name}\"",
                "There is no profile named \"{profile_name}\""
            )));
        };
        let mut next = self.clone();
        if let Some(bg) = &profile.background {
            next.poster.select_background(bg.clone());
        }
        if profile.clear_logo == Some(true) {
            next.poster.logo = None;
        } else if let Some(logo) = &profile.logo {
            next.poster.logo = Some(logo.clone());
        }
        if let Some(color) = profile.background_color {
            next.poster.background_color = color;
        }
        if let Some(fit) = profile.fit {
            next.poster.fit = fit;
        }
        if let Some(prot) = profile.protection_mode {
            next.poster.protection_mode = prot;
        }
        if let Some(pol) = profile.pointer_policy {
            next.general.pointer_policy = pol;
            next.general.pointer_jail = pol != PointerPolicy::Disabled;
        }
        next.validate_schema()?;
        Ok(next)
    }

    /// Dosyadan yapılandırmayı okur, ayrıştırır ve şema kurallarını doğrular.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let content = fs::read_to_string(path).map_err(read_failed(path))?;
        Self::parse_at(path, &content)
    }

    /// TOML metnini ayrıştırır ve temel şema doğrulamasını çalıştırır (dosya varlığı hariç).
    pub fn parse_str(content: &str) -> Result<Self, ConfigError> {
        Self::parse_at(Path::new("<memory>"), content)
    }

    fn parse_at(path: &Path, content: &str) -> Result<Self, ConfigError> {
        let cfg = toml::from_str::<Self>(content)
            .or_else(|_| {
                // The rejected file may still say which language the error should be in.
                note_message_language(content);
                toml::from_str::<Self>(content)
            })
            .map_err(|source| ConfigError::ParseFailed {
                path: path.to_path_buf(),
                source: Box::new(source),
            })?;
        cfg.validate_schema()?;
        Ok(cfg)
    }

    /// Yalnızca şema ve değer aralıklarını doğrular (dosya sistemi erişimi yapmaz).
    pub fn validate_schema(&self) -> Result<(), ConfigError> {
        // Every config that is loaded, previewed or saved passes here first.
        MESSAGE_LANGUAGE.store(self.ui.language as u8, Ordering::Relaxed);
        if self.poster.is_video()
            && self
                .poster
                .background_path()
                .is_some_and(|p| !crate::video::local_name(&p))
        {
            return Err(ConfigError::Validation(localized!(
                "Video için bilgisayarınızdaki bir dosyayı seçin.",
                "Choose a local file for the video."
            )));
        }
        if !(25..=200).contains(&self.poster.video_speed) {
            return Err(ConfigError::Validation(localized!(
                "Video hızı %25 ile %200 arasında olmalı.",
                "Video speed must be between 25% and 200%."
            )));
        }
        if self.poster.background.trim().starts_with("perdeon:") && self.poster.preset().is_none() {
            return Err(ConfigError::Validation(localized!(
                "Bu hazır poster bulunamadı.",
                "Unknown built-in poster."
            )));
        }
        if self.schema_version == 0 || self.schema_version > CURRENT_CONFIG_SCHEMA_VERSION {
            return Err(ConfigError::Validation(localized!(
                "Desteklenmeyen schema_version: {} (beklenen: 1..={CURRENT_CONFIG_SCHEMA_VERSION})",
                "Unsupported schema_version: {} (expected 1..={CURRENT_CONFIG_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        if self.general.primary.trim().is_empty() {
            return Err(ConfigError::Validation(localized!(
                "general.primary boş olamaz (\"auto\" veya çıktı adı verin)",
                "general.primary must not be empty (use \"auto\" or an output name)"
            )));
        }
        if self.general.poll_ms < 50 || self.general.poll_ms > i64::MAX as u64 {
            return Err(ConfigError::Validation(localized!(
                "general.poll_ms 50..={} ms aralığında olmalı (alınan: {})",
                "general.poll_ms must be within 50..={} ms (got {})",
                i64::MAX,
                self.general.poll_ms
            )));
        }
        if self.triggers.poll_ms < 50 || self.triggers.poll_ms > i64::MAX as u64 {
            return Err(ConfigError::Validation(localized!(
                "triggers.poll_ms 50..={} ms aralığında olmalı (alınan: {})",
                "triggers.poll_ms must be within 50..={} ms (got {})",
                i64::MAX,
                self.triggers.poll_ms
            )));
        }
        if self.mirror.grace_ms > i64::MAX as u64 {
            return Err(ConfigError::Validation(localized!(
                "mirror.grace_ms geçersiz üst sınır (alınan: {})",
                "mirror.grace_ms is too large (got {})",
                self.mirror.grace_ms
            )));
        }
        if self.triggers.session_timeout_min > i64::MAX as u64 {
            return Err(ConfigError::Validation(localized!(
                "triggers.session_timeout_min geçersiz üst sınır (alınan: {})",
                "triggers.session_timeout_min is too large (got {})",
                self.triggers.session_timeout_min
            )));
        }
        if !self.mirror.max_refresh.is_finite() || self.mirror.max_refresh <= 0.0 {
            return Err(ConfigError::Validation(localized!(
                "mirror.max_refresh pozitif bir sayı olmalı (alınan: {})",
                "mirror.max_refresh must be a positive number (got {})",
                self.mirror.max_refresh
            )));
        }
        for proc_name in &self.triggers.processes {
            if proc_name.trim().is_empty() {
                return Err(ConfigError::Validation(localized!(
                    "triggers.processes içinde boş süreç adı olamaz",
                    "triggers.processes must not contain an empty process name"
                )));
            }
        }
        for rule in &self.triggers.rules {
            if rule.name.trim().is_empty() {
                return Err(ConfigError::Validation(localized!(
                    "triggers.rules içinde boş kural adı olamaz",
                    "triggers.rules must not contain a rule with an empty name"
                )));
            }
            if let RuleTrigger::Schedule {
                start_hhmm,
                end_hhmm,
            } = &rule.when
            {
                validate_hhmm(start_hhmm)?;
                validate_hhmm(end_hhmm)?;
            }
        }
        Ok(())
    }

    /// Şema doğrulamasına ek olarak tanımlı arka plan ve logo dosyalarının varlığını doğrular.
    /// `background` boş bırakıldıysa yalnızca `background_color` (ve varsa logo) ile düz perde çizilir.
    pub fn validate_files(&self) -> Result<(), ConfigError> {
        self.check_files(self.poster.background_path(), self.poster.logo_path())
    }

    /// [`Self::validate_files`] for a config that replaces `current`. A file that `current` names too
    /// may be missing: it already is, and that must not block some other change.
    pub fn validate_new_files(&self, current: &Self) -> Result<(), ConfigError> {
        let new = |path: Option<PathBuf>, old| path.filter(|path| Some(path) != old);
        self.check_files(
            new(
                self.poster.background_path(),
                current.poster.background_path().as_ref(),
            ),
            new(self.poster.logo_path(), current.poster.logo_path().as_ref()),
        )
    }

    fn check_files(
        &self,
        background: Option<PathBuf>,
        logo: Option<PathBuf>,
    ) -> Result<(), ConfigError> {
        self.validate_schema()?;
        let results = check_pictures([background.as_deref(), logo.as_deref()]);
        for ((key, path), result) in [("background", background), ("logo", logo)]
            .into_iter()
            .zip(results)
        {
            let (Some(path), Err(err)) = (path, result) else {
                continue;
            };
            let absent = matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidInput
            );
            return Err(ConfigError::Validation(if absent {
                localized!(
                    "poster.{} dosyası bulunamadı veya normal dosya değil: {}",
                    "the poster.{} file does not exist or is not a regular file: {}",
                    key,
                    path.display()
                )
            } else {
                localized!(
                    "poster.{} okunamıyor ({}): {}",
                    "the poster.{} file cannot be read ({}): {}",
                    key,
                    path.display(),
                    err
                )
            }));
        }
        Ok(())
    }
}

fn validate_hhmm(raw: &str) -> Result<(), ConfigError> {
    let Some((h_str, m_str)) = raw.trim().split_once(':') else {
        return Err(ConfigError::Validation(localized!(
            "Saat biçimi HH:MM olmalı (alınan: \"{raw}\")",
            "a time must look like HH:MM (got \"{raw}\")"
        )));
    };
    let h: u32 = h_str.parse().map_err(|_| {
        ConfigError::Validation(localized!(
            "Geçersiz saat: \"{raw}\"",
            "invalid hour: \"{raw}\""
        ))
    })?;
    let m: u32 = m_str.parse().map_err(|_| {
        ConfigError::Validation(localized!(
            "Geçersiz dakika: \"{raw}\"",
            "invalid minute: \"{raw}\""
        ))
    })?;
    if h >= 24 || m >= 60 {
        return Err(ConfigError::Validation(localized!(
            "Saat aralığı 00:00..23:59 olmalı (alınan: \"{raw}\")",
            "a time must be within 00:00..23:59 (got \"{raw}\")"
        )));
    }
    Ok(())
}

fn read_failed(path: &Path) -> impl FnOnce(std::io::Error) -> ConfigError + '_ {
    move |source| ConfigError::ReadFailed {
        path: path.to_path_buf(),
        source,
    }
}

fn write_failed(path: &Path) -> impl FnOnce(std::io::Error) -> ConfigError + '_ {
    move |source| ConfigError::WriteFailed {
        path: path.to_path_buf(),
        source,
    }
}

fn read_existing(path: &Path) -> Result<Option<String>, ConfigError> {
    match fs::read_to_string(path) {
        Ok(raw) => Ok(Some(raw)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(read_failed(path)(source)),
    }
}

/// Follows a symlinked `config.toml` (dotfile managers) to the file that has to be replaced: a rename
/// onto the link itself would cut the user's repository off. Also works while the target is missing,
/// which `fs::canonicalize` does not.
fn resolve_symlinks(path: &Path) -> Result<PathBuf, ConfigError> {
    let mut current = path.to_path_buf();
    for _ in 0..40 {
        match fs::read_link(&current) {
            Ok(target) => {
                current = match current.parent() {
                    Some(parent) => parent.join(target),
                    None => target,
                };
            }
            Err(_) => return Ok(current),
        }
    }
    Err(write_failed(path)(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "too many levels of symbolic links",
    )))
}

/// A new name next to `path` for a copy that nothing removes or writes again. The caller holds the
/// config lock.
fn kept_copy_path(path: &Path, kind: &str) -> PathBuf {
    let mut epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.toml");
    loop {
        let copy = path.with_file_name(format!("{name}.{kind}.{epoch}.{}", std::process::id()));
        if fs::symlink_metadata(&copy).is_err() {
            return copy;
        }
        epoch += 1;
    }
}

/// Moves a config file that cannot be used out of the way and returns its new place. A `backup` takes
/// its place in one step, and is on disk before the broken file is touched.
fn replace_broken_file(path: &Path, backup: Option<&str>) -> Result<PathBuf, ConfigError> {
    let target = resolve_symlinks(path)?;
    let copy = kept_copy_path(&target, "corrupt");
    match backup {
        Some(raw) => {
            let staged = StagedFile::create(path, raw.as_bytes(), &config_backup_path(path))?;
            let broken = fs::read(&target).map_err(read_failed(&target))?;
            write_backup(&copy, &broken, &target)?;
            staged.commit()?;
        }
        None => {
            crate::state::rename_atomic_with_retry(&target, &copy).map_err(write_failed(&copy))?
        }
    }
    Ok(copy)
}

/// Writers need milliseconds. If nobody has saved anything for this long, the one that holds the lock
/// is stuck, for example on a dead network drive.
const LOCK_LIMIT: Duration = Duration::from_secs(5);

/// Exclusive advisory lock held by every writer of one config file until it is dropped.
struct ConfigLock(File);

impl ConfigLock {
    fn acquire(path: &Path) -> Result<Self, ConfigError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(write_failed(parent))?;
        }
        // The lock belongs to the file that gets replaced: another writer may reach it without the link.
        let target = resolve_symlinks(path)?;
        let lock_path = config_lock_path(&target);
        let file = open_lock_file(&lock_path, &target).map_err(write_failed(&lock_path))?;
        let last_save = || fs::metadata(&target).and_then(|meta| meta.modified()).ok();
        let mut seen = last_save();
        let mut deadline = Instant::now() + LOCK_LIMIT;
        while let Err(err) = file.try_lock_exclusive() {
            let contended = err.kind() == std::io::ErrorKind::WouldBlock
                || err.raw_os_error() == fs4::lock_contended_error().raw_os_error();
            if !contended {
                return Err(write_failed(&lock_path)(err));
            }
            // Not on every round: on Windows, looking at the file can get in the way of its writer.
            if Instant::now() >= deadline {
                let now = last_save();
                if now == seen {
                    return Err(ConfigError::Locked { path: lock_path });
                }
                seen = now;
                deadline = Instant::now() + LOCK_LIMIT;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        // Temporary files only exist while their writer holds this lock, so any that are left now
        // belong to a writer that was killed.
        remove_stale_temp_files(&target);
        remove_stale_temp_files(&config_backup_path(path));
        if target != path {
            remove_stale_temp_files(path);
        }
        Ok(Self(file))
    }
}

fn open_lock_file(lock_path: &Path, target: &Path) -> std::io::Result<File> {
    let opened = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path);
    match opened {
        Ok(file) => {
            // `sudo perdeon config apply` may be the first writer. The user has to be able to lock
            // this file afterwards.
            #[cfg(unix)]
            if let Some(like) = fs::metadata(target)
                .ok()
                .or_else(|| fs::metadata(lock_path.parent()?).ok())
            {
                copy_owner(&file, &like);
            }
            #[cfg(not(unix))]
            let _ = target;
            Ok(file)
        }
        // Left behind by such a command of an older version. Reading is enough to lock it.
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            File::open(lock_path).map_err(|_| err)
        }
        Err(err) => Err(err),
    }
}

impl Drop for ConfigLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.0);
    }
}

const TEMP_SUFFIX: &str = "cfg";

fn remove_stale_temp_files(target: &Path) {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name().and_then(|n| n.to_str()))
    else {
        return;
    };
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let prefix = format!(".{name}.{TEMP_SUFFIX}.");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        if file_name
            .to_str()
            .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".tmp"))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Complete, synced content waiting next to its target. Dropping it without a commit removes it.
struct StagedFile {
    tmp: PathBuf,
    target: PathBuf,
}

impl StagedFile {
    /// `like` is the file whose permissions the new content takes over, if that file exists.
    fn create(path: &Path, bytes: &[u8], like: &Path) -> Result<Self, ConfigError> {
        let target = resolve_symlinks(path)?;
        let staged = Self {
            tmp: unique_temp_path(&target, TEMP_SUFFIX),
            target,
        };
        staged
            .fill(bytes, fs::metadata(like).ok().as_ref())
            .map_err(write_failed(&staged.target))?;
        Ok(staged)
    }

    fn fill(&self, bytes: &[u8], like: Option<&fs::Metadata>) -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        if like.is_some() {
            use std::os::unix::fs::OpenOptionsExt;
            // The content of a private config must not be readable while it is being written.
            options.mode(0o600);
        }
        let mut file = options.open(&self.tmp)?;
        file.write_all(bytes)?;
        #[cfg(unix)]
        if let Some(like) = like {
            copy_owner_and_mode(&file, like);
        }
        #[cfg(not(unix))]
        let _ = like;
        file.sync_all()
    }

    fn commit(self) -> Result<(), ConfigError> {
        crate::state::rename_atomic_with_retry(&self.tmp, &self.target)
            .map_err(write_failed(&self.target))
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        // Already gone after a successful commit.
        let _ = fs::remove_file(&self.tmp);
    }
}

/// Best effort: a file system without Unix permissions rejects these calls and has nothing to keep.
#[cfg(unix)]
fn copy_owner_and_mode(file: &File, like: &fs::Metadata) {
    copy_owner(file, like);
    let _ = file.set_permissions(like.permissions());
}

#[cfg(unix)]
fn copy_owner(file: &File, like: &fs::Metadata) {
    use std::os::unix::fs::{fchown, MetadataExt};

    if let Ok(own) = file.metadata() {
        if own.gid() != like.gid() {
            let _ = fchown(file, None, Some(like.gid()));
        }
        // Only root can do this, and only root needs it: `sudo perdeon config apply`.
        if own.uid() != like.uid() {
            let _ = fchown(file, Some(like.uid()), None);
        }
    }
}

/// Keeps `raw` at `keep` before the config is replaced.
fn write_backup(keep: &Path, raw: &[u8], like: &Path) -> Result<(), ConfigError> {
    StagedFile::create(keep, raw, like)
        .and_then(StagedFile::commit)
        .map_err(|err| match err {
            ConfigError::WriteFailed { path, source } => ConfigError::BackupFailed { path, source },
            other => other,
        })
}

fn write_locked_config(
    cfg: &Config,
    path: &Path,
    existing: Option<&str>,
    rewrite_unchanged: bool,
) -> Result<(), ConfigError> {
    let current = existing.and_then(|raw| Config::parse_str(raw).ok());
    if !rewrite_unchanged && current.as_ref() == Some(cfg) {
        return Ok(());
    }
    let rendered = match existing {
        Some(raw) => render_preserving_comments(path, raw, cfg)?,
        None => render_fresh(cfg)?,
    };
    if existing == Some(rendered.as_str()) {
        return Ok(());
    }

    // The new content is staged first, so a full disk fails before the backup is touched.
    let staged = StagedFile::create(path, rendered.as_bytes(), path)?;
    if let Some(raw) = existing {
        // A file that does not parse must not replace a good backup, but it is still the user's.
        let keep = if current.is_some() {
            config_backup_path(path)
        } else {
            kept_copy_path(path, "corrupt")
        };
        write_backup(&keep, raw.as_bytes(), path)?;
    }
    staged.commit()
}

/// Three-way merge: `ours` where it differs from `base`, `theirs` everywhere else.
fn merge_changes(base: &Config, ours: &Config, theirs: &Config) -> Result<Config, ConfigError> {
    use serde_json::Value as Json;

    fn merge(base: Option<&Json>, ours: Option<&Json>, theirs: Option<&Json>) -> Option<Json> {
        if ours == base {
            return theirs.cloned();
        }
        match (base, ours, theirs) {
            (Some(Json::Object(b)), Some(Json::Object(o)), Some(Json::Object(t))) => {
                let keys: std::collections::BTreeSet<&String> = o.keys().chain(t.keys()).collect();
                Some(Json::Object(
                    keys.into_iter()
                        .filter_map(|k| Some((k.clone(), merge(b.get(k), o.get(k), t.get(k))?)))
                        .collect(),
                ))
            }
            // Lists (watched processes, rules): both sides may have added entries.
            (Some(Json::Array(b)), Some(Json::Array(o)), Some(Json::Array(t)))
                if theirs != base =>
            {
                let mut list = o.clone();
                list.extend(
                    t.iter()
                        .filter(|v| !b.contains(v) && !o.contains(v))
                        .cloned(),
                );
                list.retain(|v| t.contains(v) || !b.contains(v));
                Some(Json::Array(list))
            }
            _ => ours.cloned(),
        }
    }

    let as_json = |cfg: &Config| serde_json::to_value(cfg).map_err(serialization_failed);
    let merged = merge(
        Some(&as_json(base)?),
        Some(&as_json(ours)?),
        Some(&as_json(theirs)?),
    );
    let merged: Config =
        serde_json::from_value(merged.unwrap_or_default()).map_err(serialization_failed)?;
    merged.validate_schema()?;
    Ok(merged)
}

fn serialization_failed(err: impl fmt::Display) -> ConfigError {
    ConfigError::Validation(localized!(
        "TOML serileştirme hatası: {err}",
        "the config could not be serialized: {err}"
    ))
}

fn render_fresh(cfg: &Config) -> Result<String, ConfigError> {
    toml::to_string_pretty(cfg).map_err(serialization_failed)
}

/// Sets a key inside a TOML table. A value that is already right keeps its exact text, a changed one
/// keeps the spacing and `# comment` around it.
fn set_preserving_inline(tbl: &mut dyn TableLike, key: &str, new_val: impl Into<Value>) {
    let mut val: Value = new_val.into();
    let Some(item) = tbl.get_mut(key) else {
        tbl.insert(key, Item::Value(val));
        return;
    };
    if let Some(existing) = item.as_value() {
        let same = match (existing, &val) {
            (Value::String(a), Value::String(b)) => a.value() == b.value(),
            (Value::Integer(a), Value::Integer(b)) => a.value() == b.value(),
            (Value::Boolean(a), Value::Boolean(b)) => a.value() == b.value(),
            (Value::Float(a), Value::Float(b)) => a.value() == b.value(),
            (Value::Integer(a), Value::Float(b)) => *a.value() as f64 == *b.value(),
            _ => false,
        };
        if same {
            return;
        }
        *val.decor_mut() = existing.decor().clone();
    }
    *item = Item::Value(val);
}

/// True if the text in the file already means `value`, for fields with several spellings (`#ABC`).
fn already_means<T: PartialEq>(
    tbl: &dyn TableLike,
    key: &str,
    parse: fn(&str) -> Result<T, String>,
    value: &T,
) -> bool {
    tbl.get(key)
        .and_then(Item::as_str)
        .and_then(|text| parse(text).ok())
        .as_ref()
        == Some(value)
}

fn decor_text(raw: Option<&toml_edit::RawString>) -> String {
    raw.and_then(|r| r.as_str()).unwrap_or_default().to_string()
}

/// Removes a key but leaves the comment lines above it, which usually document the setting itself.
fn remove_keeping_comments(tbl: &mut dyn TableLike, key: &str) {
    let above = tbl
        .key(key)
        .map(|k| decor_text(k.leaf_decor().prefix()))
        .filter(|prefix| prefix.contains('#'));
    let keys: Vec<(String, bool)> = tbl
        .iter()
        .map(|(k, item)| (k.to_string(), item.is_value()))
        .collect();
    tbl.remove(key);

    let (Some(above), Some(index)) = (above, keys.iter().position(|(k, _)| k == key)) else {
        return;
    };
    let above = above.trim_end();
    let previous = keys[..index].iter().rfind(|(_, is_value)| *is_value);
    let next = keys[index + 1..].iter().find(|(_, is_value)| *is_value);
    if let Some((previous, _)) = previous {
        if let Some(value) = tbl.get_mut(previous).and_then(Item::as_value_mut) {
            let suffix = decor_text(value.decor().suffix());
            value.decor_mut().set_suffix(format!("{suffix}\n{above}"));
        }
    } else if let Some((next, _)) = next {
        if let Some(mut next) = tbl.key_mut(next) {
            let prefix = decor_text(next.leaf_decor().prefix());
            next.leaf_decor_mut()
                .set_prefix(format!("{above}\n{prefix}"));
        }
    }
}

/// Splits the text in front of a list entry into the rest of the previous line, where a comment
/// belongs to the previous entry, and the lines that belong to this entry.
fn split_first_line(text: &str) -> (&str, Option<&str>) {
    match text.split_once('\n') {
        Some((head, rest)) => (head, Some(rest)),
        None => (text, None),
    }
}

/// Removes a list entry together with the comment behind it on the same line.
fn remove_element(arr: &mut Array, index: usize) {
    let is_last = index + 1 == arr.len();
    let after = match arr.get(index + 1) {
        Some(next) => decor_text(next.decor().prefix()),
        None => decor_text(Some(arr.trailing())),
    };
    let removed = arr.remove(index);
    let before = decor_text(removed.decor().prefix());
    let after = decor_text(removed.decor().suffix()) + &after;

    let text = match (split_first_line(&before), split_first_line(&after)) {
        ((head, Some(own_lines)), (_, Some(rest))) => {
            let own_lines = own_lines.rsplit_once('\n').map_or("", |(lines, _)| lines);
            if own_lines.contains('#') {
                format!("{head}\n{own_lines}\n{rest}")
            } else {
                format!("{head}\n{rest}")
            }
        }
        // The entry shared its line with the one before it, and so does the comment behind it.
        ((_, None), (_, Some(_))) => after,
        ((_, _), (_, None)) if !is_last => before,
        ((_, _), (_, None)) if before.contains('#') => format!("{}\n", before.trim_end()),
        _ => after,
    };
    match arr.get_mut(index) {
        Some(next) => next.decor_mut().set_prefix(text),
        None => arr.set_trailing(text),
    }
}

/// Inserts a list entry in the layout the list already has (one line, or one entry per line).
fn insert_element(arr: &mut Array, index: usize, mut value: Value) {
    let own_line = arr
        .iter()
        .map(|v| decor_text(v.decor().prefix()))
        .find_map(|prefix| prefix.rsplit_once('\n').map(|(_, ws)| format!("\n{ws}")));

    let prefix = if let Some(next) = arr.get_mut(index) {
        let text = decor_text(next.decor().prefix());
        let (head, rest) = split_first_line(&text);
        match (rest, &own_line) {
            (Some(rest), Some(own_line)) => {
                next.decor_mut().set_prefix(format!("\n{rest}"));
                format!("{head}{own_line}")
            }
            _ => {
                next.decor_mut().set_prefix(" ");
                text
            }
        }
    } else {
        // What stands between the last entry and the bracket: its comment and the closing indent.
        let mut tail = decor_text(Some(arr.trailing()));
        if !arr.trailing_comma() {
            if let Some(last) = index.checked_sub(1).and_then(|i| arr.get_mut(i)) {
                tail = decor_text(last.decor().suffix()) + &tail;
                last.decor_mut().set_suffix("");
            }
        }
        let first_or_same_line = if arr.is_empty() { "" } else { " " };
        match tail.rsplit_once('\n') {
            Some((_, closing_indent)) => {
                arr.set_trailing(format!("\n{closing_indent}"));
                let own_line = own_line.as_deref().unwrap_or("\n    ");
                format!("{}{own_line}", tail.trim_end())
            }
            None => own_line.unwrap_or_else(|| first_or_same_line.to_string()),
        }
    };
    *value.decor_mut() = toml_edit::Decor::new(prefix, "");
    arr.insert_formatted(index, value);
}

/// Brings a list of names up to date entry by entry, so comments between the entries survive.
fn set_strings(tbl: &mut dyn TableLike, key: &str, wanted: &[String]) {
    let Some(arr) = tbl.get_mut(key).and_then(Item::as_array_mut) else {
        let fresh: Array = wanted.iter().map(String::as_str).collect();
        set_preserving_inline(tbl, key, Value::Array(fresh));
        return;
    };
    let at = |arr: &Array, i: usize| arr.get(i).and_then(Value::as_str).map(str::to_string);
    for i in (0..arr.len()).rev() {
        if !at(arr, i).is_some_and(|name| wanted.contains(&name)) {
            remove_element(arr, i);
        }
    }
    for (i, name) in wanted.iter().enumerate() {
        if at(arr, i).as_ref() == Some(name) {
            continue;
        }
        if let Some(later) = (i + 1..arr.len()).find(|&j| at(arr, j).as_ref() == Some(name)) {
            remove_element(arr, later);
        }
        insert_element(arr, i, Value::from(name.as_str()));
    }
    while arr.len() > wanted.len() {
        remove_element(arr, arr.len() - 1);
    }
}

fn to_inline_table<T: Serialize>(value: &T) -> Result<InlineTable, ConfigError> {
    let doc = toml::to_string(value)
        .map_err(serialization_failed)?
        .parse::<DocumentMut>()
        .map_err(serialization_failed)?;
    Ok(doc.into_table().into_inline_table())
}

/// Updates one profile or rule field by field, so the comments between its lines survive.
fn merge_fields(target: &mut dyn TableLike, fresh: &InlineTable) {
    let gone: Vec<String> = target
        .iter()
        .map(|(key, _)| key.to_string())
        .filter(|key| !fresh.contains_key(key))
        .collect();
    for key in gone {
        remove_keeping_comments(target, &key);
    }
    for (key, value) in fresh {
        if let (Some(fresh), Some(existing)) = (
            value.as_inline_table(),
            target.get_mut(key).and_then(Item::as_table_like_mut),
        ) {
            merge_fields(existing, fresh);
        } else {
            set_preserving_inline(target, key, value.clone());
        }
    }
}

fn sync_rules(
    triggers: &mut dyn TableLike,
    old: &[AutomationRule],
    new: &[AutomationRule],
) -> Result<(), ConfigError> {
    if old == new {
        return Ok(());
    }
    if new.is_empty() {
        triggers.remove("rules");
        return Ok(());
    }

    // Pairs the leading rules with their tables in the file; whatever follows is written afresh.
    let mut kept: Vec<usize> = Vec::new();
    for rule in new {
        let from = kept.last().map_or(0, |i| i + 1);
        match old[from..].iter().position(|r| r.name == rule.name) {
            Some(offset) => kept.push(from + offset),
            None => break,
        }
    }
    let changed = |i: usize| old[kept[i]] != new[i];

    match triggers.get_mut("rules") {
        Some(Item::ArrayOfTables(tables)) => {
            for i in (0..old.len()).rev().filter(|i| !kept.contains(i)) {
                tables.remove(i);
            }
            for i in (0..kept.len()).filter(|&i| changed(i)) {
                if let Some(table) = tables.get_mut(i) {
                    merge_fields(table, &to_inline_table(&new[i])?);
                }
            }
            for rule in &new[kept.len()..] {
                tables.push(to_inline_table(rule)?.into_table());
            }
        }
        Some(Item::Value(Value::Array(list))) => {
            for i in (0..old.len()).rev().filter(|i| !kept.contains(i)) {
                remove_element(list, i);
            }
            for i in (0..kept.len()).filter(|&i| changed(i)) {
                if let Some(table) = list.get_mut(i).and_then(Value::as_inline_table_mut) {
                    merge_fields(table, &to_inline_table(&new[i])?);
                }
            }
            for rule in &new[kept.len()..] {
                insert_element(list, list.len(), Value::from(to_inline_table(rule)?));
            }
        }
        _ => {
            let mut tables = ArrayOfTables::new();
            for rule in new {
                tables.push(to_inline_table(rule)?.into_table());
            }
            triggers.insert("rules", Item::ArrayOfTables(tables));
        }
    }
    Ok(())
}

fn sync_profiles(
    doc: &mut DocumentMut,
    old: &BTreeMap<String, ProfileOverride>,
    new: &BTreeMap<String, ProfileOverride>,
) -> Result<(), ConfigError> {
    if old == new {
        return Ok(());
    }
    if !doc.contains_key("profiles") {
        let mut table = Table::new();
        table.set_implicit(true);
        doc.insert("profiles", Item::Table(table));
    }
    let parent_is_inline = doc["profiles"].is_inline_table();
    let Some(profiles) = doc["profiles"].as_table_like_mut() else {
        return Ok(());
    };

    // The comment directly above a removed profile describes it and goes with it. Anything a blank
    // line apart (a heading over all profiles) stays.
    let mut detached = String::new();
    for name in old.keys().filter(|name| !new.contains_key(*name)) {
        let above = profiles.get(name).and_then(Item::as_table).map(|table| {
            let prefix = decor_text(table.decor().prefix());
            prefix
                .rsplit_once("\n\n")
                .map_or(String::new(), |(detached, _)| format!("{detached}\n"))
        });
        let names: Vec<String> = profiles.iter().map(|(k, _)| k.to_string()).collect();
        profiles.remove(name);
        let Some(above) = above.filter(|text| text.contains('#')) else {
            continue;
        };
        let next = names
            .iter()
            .skip_while(|k| *k != name)
            .nth(1)
            .and_then(|next| profiles.get_mut(next))
            .and_then(Item::as_table_mut);
        match next {
            Some(table) => {
                let prefix = decor_text(table.decor().prefix());
                table.decor_mut().set_prefix(format!("{above}{prefix}"));
            }
            None => detached.push_str(&above),
        }
    }

    for (name, profile) in new {
        if old.get(name) == Some(profile) {
            continue;
        }
        let fresh = to_inline_table(profile)?;
        if let Some(existing) = profiles.get_mut(name).and_then(Item::as_table_like_mut) {
            merge_fields(existing, &fresh);
        } else if parent_is_inline {
            profiles.insert(name, Item::Value(Value::InlineTable(fresh)));
        } else {
            profiles.insert(name, Item::Table(fresh.into_table()));
        }
    }

    if new.is_empty() && doc["profiles"].as_table().is_some_and(Table::is_implicit) {
        doc.remove("profiles");
    }
    if !detached.is_empty() {
        let trailing = decor_text(Some(doc.trailing()));
        doc.set_trailing(format!("{detached}{trailing}"));
    }
    Ok(())
}

/// Patches existing TOML content in-place using `toml_edit` so user comments, whitespace, and key
/// ordering are preserved across saves from GUI, CLI, or MCP.
fn render_preserving_comments(
    path: &Path,
    existing: &str,
    cfg: &Config,
) -> Result<String, ConfigError> {
    let Ok(mut doc) = existing.parse::<DocumentMut>() else {
        return render_fresh(cfg);
    };
    // Unlike `parse_str` this accepts out-of-range values, which this write may be about to repair.
    let old: Config = toml::from_str(existing).map_err(|source| ConfigError::ParseFailed {
        path: path.to_path_buf(),
        source: Box::new(source),
    })?;

    if !doc.contains_key("schema_version") {
        // Insert schema_version cleanly so migrated/updated configs are explicitly versioned
        // while preserving all existing comments and tables below.
        let existing_str = doc.to_string();
        if let Ok(prefixed) = format!("schema_version = {}\n\n{existing_str}", cfg.schema_version)
            .parse::<DocumentMut>()
        {
            doc = prefixed;
        }
    } else {
        set_preserving_inline(
            doc.as_table_mut(),
            "schema_version",
            i64::from(cfg.schema_version),
        );
    }

    // [general]
    {
        let tbl = ensure_table(&mut doc, "general");
        set_preserving_inline(tbl, "primary", cfg.general.primary.as_str());
        match &cfg.general.poster_outputs {
            PosterOutputsSpec::Auto => set_preserving_inline(tbl, "poster_outputs", "auto"),
            PosterOutputsSpec::Outputs(list) => set_strings(tbl, "poster_outputs", list),
        }
        set_preserving_inline(tbl, "pointer_jail", cfg.general.pointer_jail);
        if tbl.contains_key("pointer_policy")
            || cfg.general.pointer_policy != PointerPolicy::BlockPosterOutputs
        {
            set_preserving_inline(tbl, "pointer_policy", cfg.general.pointer_policy.as_str());
        }
        // Versions before this key refuse a file that has it, so it only appears once it is chosen.
        if tbl.contains_key("pointer_guard") || cfg.general.pointer_guard != PointerGuard::Auto {
            set_preserving_inline(tbl, "pointer_guard", cfg.general.pointer_guard.as_str());
        }
        set_preserving_inline(tbl, "poster_on_sleep", cfg.general.poster_on_sleep);
        set_preserving_inline(tbl, "listen_randr", cfg.general.listen_randr);
        set_preserving_inline(tbl, "poll_ms", cfg.general.poll_ms as i64);
    }

    // [poster]
    {
        let poster = &cfg.poster;
        let tbl = ensure_table(&mut doc, "poster");
        set_preserving_inline(tbl, "background", poster.background.as_str());
        if poster.video_speed != normal_speed() || tbl.contains_key("video_speed") {
            set_preserving_inline(tbl, "video_speed", i64::from(poster.video_speed));
        }
        for (key, value, default) in [
            ("video_loop", poster.video_loop, true),
            ("video_muted", poster.video_muted, true),
            ("video_paused", poster.video_paused, false),
        ] {
            if value != default || tbl.contains_key(key) {
                set_preserving_inline(tbl, key, value);
            }
        }
        match &poster.logo {
            Some(logo) => set_preserving_inline(tbl, "logo", logo.as_str()),
            None => remove_keeping_comments(tbl, "logo"),
        }
        if !already_means(tbl, "logo_width", parse_logo_width, &poster.logo_width) {
            set_preserving_inline(tbl, "logo_width", poster.logo_width.to_string());
        }
        set_preserving_inline(
            tbl,
            "logo_position",
            logo_position_str(poster.logo_position),
        );
        set_preserving_inline(tbl, "fit", fit_mode_str(poster.fit));
        let color = &poster.background_color;
        if !already_means(tbl, "background_color", parse_hex_color, color) {
            set_preserving_inline(tbl, "background_color", color.to_string());
        }
        set_preserving_inline(tbl, "window_mode", window_mode_str(poster.window_mode));
        if tbl.contains_key("protection_mode") || poster.protection_mode != ProtectionMode::Standard
        {
            set_preserving_inline(
                tbl,
                "protection_mode",
                match poster.protection_mode {
                    ProtectionMode::Standard => "standard",
                    ProtectionMode::Strict => "strict",
                },
            );
        }
        match poster.evacuate_windows {
            Some(v) => set_preserving_inline(tbl, "evacuate_windows", v),
            None => remove_keeping_comments(tbl, "evacuate_windows"),
        }
    }

    // [mirror]
    {
        let tbl = ensure_table(&mut doc, "mirror");
        let restore_mode = &cfg.mirror.restore_mode;
        if !already_means(tbl, "restore_mode", parse_restore_mode, restore_mode) {
            set_preserving_inline(tbl, "restore_mode", restore_mode.to_string());
        }
        set_preserving_inline(tbl, "max_refresh", cfg.mirror.max_refresh);
        set_preserving_inline(tbl, "placement", placement_str(cfg.mirror.placement));
        set_preserving_inline(tbl, "grace_ms", cfg.mirror.grace_ms as i64);
    }

    // [triggers]
    {
        let tbl = ensure_table(&mut doc, "triggers");
        set_strings(tbl, "processes", &cfg.triggers.processes);
        set_preserving_inline(tbl, "poll_ms", cfg.triggers.poll_ms as i64);
        set_preserving_inline(
            tbl,
            "session_timeout_min",
            cfg.triggers.session_timeout_min as i64,
        );
        if tbl.contains_key("policy") || cfg.triggers.policy != AutomationPolicy::Auto {
            set_preserving_inline(
                tbl,
                "policy",
                match cfg.triggers.policy {
                    AutomationPolicy::Auto => "auto",
                    AutomationPolicy::Confirm => "confirm",
                    AutomationPolicy::Disabled => "disabled",
                },
            );
        }
        if tbl.contains_key("match_current_user_only") || !cfg.triggers.match_current_user_only {
            set_preserving_inline(
                tbl,
                "match_current_user_only",
                cfg.triggers.match_current_user_only,
            );
        }
        sync_rules(tbl, &old.triggers.rules, &cfg.triggers.rules)?;
    }

    // [ui]
    {
        let tbl = ensure_table(&mut doc, "ui");
        set_preserving_inline(tbl, "tray", cfg.ui.tray);
        set_preserving_inline(tbl, "notify", cfg.ui.notify);
        set_preserving_inline(
            tbl,
            "language",
            match cfg.ui.language {
                UiLanguage::Auto => "auto",
                UiLanguage::Tr => "tr",
                UiLanguage::En => "en",
            },
        );
        set_preserving_inline(
            tbl,
            "theme",
            match cfg.ui.theme {
                UiTheme::Auto => "auto",
                UiTheme::Light => "light",
                UiTheme::Dark => "dark",
            },
        );
    }

    // [profiles.*]
    sync_profiles(&mut doc, &old.profiles, &cfg.profiles)?;

    // The file is edited in place, so prove that it now says what was asked before it is written.
    let rendered = doc.to_string();
    if Config::parse_str(&rendered)? != Config::parse_str(&render_fresh(cfg)?)? {
        return Err(ConfigError::Validation(localized!(
            "değişiklik yorumlar korunarak dosyaya işlenemedi; dosya değiştirilmedi",
            "the change could not be merged into the file without losing comments; nothing was written"
        )));
    }
    Ok(rendered)
}

fn ensure_table<'a>(doc: &'a mut DocumentMut, key: &str) -> &'a mut dyn TableLike {
    if !doc.contains_key(key) || !doc[key].is_table_like() {
        doc[key] = Item::Table(Table::new());
    }
    doc[key].as_table_like_mut().expect("table ensured")
}

const fn logo_position_str(pos: LogoPosition) -> &'static str {
    match pos {
        LogoPosition::Center => "center",
        LogoPosition::TopLeft => "top-left",
        LogoPosition::TopCenter => "top-center",
        LogoPosition::TopRight => "top-right",
        LogoPosition::CenterLeft => "center-left",
        LogoPosition::CenterRight => "center-right",
        LogoPosition::BottomLeft => "bottom-left",
        LogoPosition::BottomCenter => "bottom-center",
        LogoPosition::BottomRight => "bottom-right",
    }
}

const fn fit_mode_str(fit: FitMode) -> &'static str {
    match fit {
        FitMode::Zoom => "zoom",
        FitMode::Fit => "fit",
        FitMode::Stretch => "stretch",
        FitMode::Center => "center",
    }
}

const fn window_mode_str(mode: WindowMode) -> &'static str {
    match mode {
        WindowMode::EwmhBelow => "ewmh-below",
        WindowMode::StrictAbove => "strict-above",
        WindowMode::Desktop => "desktop",
        WindowMode::Override => "override",
    }
}

const fn placement_str(p: Placement) -> &'static str {
    match p {
        Placement::RightOfPrimary => "right_of_primary",
        Placement::LeftOfPrimary => "left_of_primary",
        Placement::AbovePrimary => "above_primary",
        Placement::BelowPrimary => "below_primary",
    }
}
