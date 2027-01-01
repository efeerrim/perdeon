use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use crate::config::{
    config_backup_path, parse_hex_color, parse_logo_width, parse_restore_mode, AutomationPolicy,
    AutomationRule, Config, ConfigError, FitMode, LogoPosition, Placement, PointerGuard,
    PointerPolicy, PosterOutputsSpec, ProfileOverride, ProtectionMode, Rollback, UiLanguage,
    UiTheme, WindowMode, CURRENT_CONFIG_SCHEMA_VERSION,
};
use crate::core::capabilities::PlatformCapabilities;
use crate::state::default_state_path;

pub const CONTROL_API_VERSION: &str = "1.0";

/// Stable, language-independent machine error codes shared across CLI, IPC, GUI, and MCP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidArguments,
    ConfigReadError,
    ConfigParseError,
    ConfigValidationError,
    BackupNotFound,
    DaemonNotRunning,
    DisplayBackendError,
    UnsupportedCapability,
    PermissionRequired,
    NotFound,
    Conflict,
    InternalError,
}

impl ErrorCode {
    /// Meaningful process exit code for CLI callers and automation scripts.
    pub const fn exit_code(self) -> i32 {
        match self {
            Self::InvalidArguments => 2,
            Self::ConfigReadError | Self::ConfigParseError | Self::ConfigValidationError => 3,
            Self::DaemonNotRunning => 4,
            Self::DisplayBackendError => 5,
            Self::UnsupportedCapability => 6,
            Self::PermissionRequired => 7,
            Self::NotFound | Self::BackupNotFound => 8,
            Self::Conflict => 9,
            Self::InternalError => 1,
        }
    }
}

/// Structured error payload returned by the unified Control API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn from_config_error(err: ConfigError) -> Self {
        match err {
            ConfigError::ReadFailed { .. }
            | ConfigError::WriteFailed { .. }
            | ConfigError::BackupFailed { .. } => {
                Self::new(ErrorCode::ConfigReadError, err.to_string())
            }
            ConfigError::ParseFailed { .. } => {
                Self::new(ErrorCode::ConfigParseError, err.to_string()).with_hint(
                    "Run `perdeon config validate` or `perdeon config rollback` to inspect/recover",
                )
            }
            ConfigError::Validation(_) => {
                Self::new(ErrorCode::ConfigValidationError, err.to_string())
            }
            ConfigError::BackupNotFound { .. } => {
                Self::new(ErrorCode::BackupNotFound, err.to_string())
            }
            ConfigError::Locked { .. } => Self::new(ErrorCode::Conflict, err.to_string())
                .with_hint("Try again, or end the other `perdeon` command if it hangs"),
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{:?}] {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

/// Versioned machine-readable JSON response envelope for CLI `--json`, IPC, and MCP.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiEnvelope<T> {
    pub api_version: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

impl<T> ApiEnvelope<T> {
    pub fn ok(data: T) -> Self {
        Self {
            api_version: CONTROL_API_VERSION.to_string(),
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn err(error: ApiError) -> Self {
        Self {
            api_version: CONTROL_API_VERSION.to_string(),
            ok: false,
            data: None,
            error: Some(error),
        }
    }
}

/// Keeps an explicit `null` apart from a missing key; serde maps both to the outer `None` otherwise.
fn null_clears<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Partial, non-destructive configuration patch. Any `None` field leaves existing user settings untouched.
/// Unknown keys are strictly rejected (`#[serde(deny_unknown_fields)]`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigPatch {
    pub primary: Option<String>,
    pub poster_outputs: Option<PosterOutputsSpec>,
    pub pointer_policy: Option<PointerPolicy>,
    pub pointer_guard: Option<PointerGuard>,
    /// Older switch: turns confinement on or off without choosing a policy.
    pub pointer_jail: Option<bool>,
    pub poster_on_sleep: Option<bool>,
    pub listen_randr: Option<bool>,
    pub poll_ms: Option<u64>,
    pub background: Option<String>,
    pub video_speed: Option<u16>,
    pub video_muted: Option<bool>,
    pub video_paused: Option<bool>,
    pub video_loop: Option<bool>,
    /// `Some(Some(path))` sets logo; `Some(None)` removes logo; `None` leaves logo untouched.
    #[serde(
        default,
        deserialize_with = "null_clears",
        skip_serializing_if = "Option::is_none"
    )]
    pub logo: Option<Option<String>>,
    pub logo_width: Option<String>,
    pub logo_position: Option<LogoPosition>,
    pub fit: Option<FitMode>,
    pub background_color: Option<String>,
    pub protection_mode: Option<ProtectionMode>,
    /// `Some(None)` returns to the default of the protection mode.
    #[serde(
        default,
        deserialize_with = "null_clears",
        skip_serializing_if = "Option::is_none"
    )]
    pub evacuate_windows: Option<Option<bool>>,
    pub window_mode: Option<WindowMode>,
    pub restore_mode: Option<String>,
    pub max_refresh: Option<f64>,
    pub placement: Option<Placement>,
    pub grace_ms: Option<u64>,
    pub triggers_processes: Option<Vec<String>>,
    pub triggers_poll_ms: Option<u64>,
    pub session_timeout_min: Option<u64>,
    pub automation_policy: Option<AutomationPolicy>,
    pub match_current_user_only: Option<bool>,
    pub tray: Option<bool>,
    pub notify: Option<bool>,
    pub language: Option<UiLanguage>,
    pub theme: Option<UiTheme>,
}

impl ConfigPatch {
    /// Parses a JSON patch accepting BOTH canonical nested TOML sections
    /// (`{"mirror":{"grace_ms":3000},"triggers":{"processes":["remmina"]}}`)
    /// AND flat `ConfigPatch` keys (`{"grace_ms":3000}`), while strictly rejecting unknown keys.
    pub fn from_json_value(val: &serde_json::Value) -> Result<Self, ApiError> {
        let Some(obj) = val.as_object() else {
            return Err(ApiError::new(
                ErrorCode::InvalidArguments,
                "Config patch must be a JSON object",
            ));
        };
        let mut flat = serde_json::Map::new();
        for (k, v) in obj {
            match k.as_str() {
                "general" => {
                    let sub = v.as_object().ok_or_else(|| {
                        ApiError::new(ErrorCode::InvalidArguments, "`general` must be an object")
                    })?;
                    for (sk, sv) in sub {
                        match sk.as_str() {
                            "primary" | "poster_outputs" | "pointer_policy" | "pointer_guard"
                            | "poster_on_sleep" | "listen_randr" | "poll_ms" => {
                                flat.insert(sk.clone(), sv.clone());
                            }
                            "pointer_jail" => {
                                if !sv.is_boolean() {
                                    return Err(ApiError::new(
                                        ErrorCode::InvalidArguments,
                                        "`general.pointer_jail` must be a boolean",
                                    ));
                                }
                                flat.insert(sk.clone(), sv.clone());
                            }
                            other => {
                                return Err(ApiError::new(
                                    ErrorCode::InvalidArguments,
                                    format!("Unknown field `general.{other}` in config patch"),
                                ));
                            }
                        }
                    }
                }
                "poster" => {
                    let sub = v.as_object().ok_or_else(|| {
                        ApiError::new(ErrorCode::InvalidArguments, "`poster` must be an object")
                    })?;
                    for (sk, sv) in sub {
                        match sk.as_str() {
                            "background" | "logo" | "logo_width" | "logo_position" | "fit"
                            | "video_speed" | "video_muted" | "video_paused" | "video_loop"
                            | "background_color" | "protection_mode" | "evacuate_windows"
                            | "window_mode" => {
                                flat.insert(sk.clone(), sv.clone());
                            }
                            other => {
                                return Err(ApiError::new(
                                    ErrorCode::InvalidArguments,
                                    format!("Unknown field `poster.{other}` in config patch"),
                                ));
                            }
                        }
                    }
                }
                "mirror" => {
                    let sub = v.as_object().ok_or_else(|| {
                        ApiError::new(ErrorCode::InvalidArguments, "`mirror` must be an object")
                    })?;
                    for (sk, sv) in sub {
                        match sk.as_str() {
                            "restore_mode" | "max_refresh" | "placement" | "grace_ms" => {
                                flat.insert(sk.clone(), sv.clone());
                            }
                            other => {
                                return Err(ApiError::new(
                                    ErrorCode::InvalidArguments,
                                    format!("Unknown field `mirror.{other}` in config patch"),
                                ));
                            }
                        }
                    }
                }
                "triggers" => {
                    let sub = v.as_object().ok_or_else(|| {
                        ApiError::new(ErrorCode::InvalidArguments, "`triggers` must be an object")
                    })?;
                    for (sk, sv) in sub {
                        match sk.as_str() {
                            "processes" => {
                                flat.insert("triggers_processes".into(), sv.clone());
                            }
                            "poll_ms" => {
                                flat.insert("triggers_poll_ms".into(), sv.clone());
                            }
                            "policy" => {
                                flat.insert("automation_policy".into(), sv.clone());
                            }
                            "session_timeout_min" | "match_current_user_only" => {
                                flat.insert(sk.clone(), sv.clone());
                            }
                            other => {
                                return Err(ApiError::new(
                                    ErrorCode::InvalidArguments,
                                    format!("Unknown field `triggers.{other}` in config patch"),
                                ));
                            }
                        }
                    }
                }
                "ui" => {
                    let sub = v.as_object().ok_or_else(|| {
                        ApiError::new(ErrorCode::InvalidArguments, "`ui` must be an object")
                    })?;
                    for (sk, sv) in sub {
                        match sk.as_str() {
                            "tray" | "notify" | "language" | "theme" => {
                                flat.insert(sk.clone(), sv.clone());
                            }
                            other => {
                                return Err(ApiError::new(
                                    ErrorCode::InvalidArguments,
                                    format!("Unknown field `ui.{other}` in config patch"),
                                ));
                            }
                        }
                    }
                }
                _ => {
                    flat.insert(k.clone(), v.clone());
                }
            }
        }
        // serde reads `null` as "not given", so a field sent as null would be ignored in silence.
        if let Some((key, _)) = flat
            .iter()
            .find(|(k, v)| v.is_null() && !matches!(k.as_str(), "logo" | "evacuate_windows"))
        {
            return Err(ApiError::new(
                ErrorCode::InvalidArguments,
                format!("`{key}` must not be null; leave it out to keep the current value"),
            ));
        }
        serde_json::from_value(serde_json::Value::Object(flat)).map_err(|e| {
            ApiError::new(
                ErrorCode::InvalidArguments,
                format!("Invalid config patch: {e}"),
            )
        })
    }
}

/// Single field-level diff entry for dry-run previews.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigDiffEntry {
    pub key: String,
    pub before: String,
    pub after: String,
}

/// Output of `preview_config_changes` / `apply_config --dry-run`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigPreviewReport {
    pub config_path: String,
    pub valid: bool,
    pub file_warnings: Vec<String>,
    pub changes: Vec<ConfigDiffEntry>,
    pub rendered_toml: String,
}

/// Output of `config migrate`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigMigrationReport {
    pub config_path: String,
    pub dry_run: bool,
    pub already_current: bool,
    pub from_version: u32,
    pub to_version: u32,
    pub backup_path: Option<String>,
    pub changes: Vec<ConfigDiffEntry>,
}

/// Structured diagnostics bundle (`perdeon diagnose` / MCP `diagnose`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsReport {
    pub version: String,
    pub api_version: String,
    pub config_path: String,
    pub config_exists: bool,
    pub config_valid: bool,
    pub config_error: Option<String>,
    pub backup_exists: bool,
    pub state_path: String,
    pub state_exists: bool,
    pub ipc_endpoint: String,
    pub daemon_reachable: bool,
    pub capabilities: PlatformCapabilities,
    pub checks: Vec<DiagnosticCheck>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// Single authoritative Control API shared by CLI, GUI, IPC server, and MCP server.
pub struct ControlService {
    config_path: PathBuf,
}

impl ControlService {
    pub fn new(config_path: PathBuf) -> Self {
        Self { config_path }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn get_config(&self) -> Result<Config, ApiError> {
        Config::load_or_default(&self.config_path).map_err(ApiError::from_config_error)
    }

    pub fn validate_config(&self, check_files: bool) -> Result<Config, ApiError> {
        let cfg = Config::load(&self.config_path).map_err(ApiError::from_config_error)?;
        if check_files {
            cfg.validate_files().map_err(ApiError::from_config_error)?;
        } else {
            cfg.validate_schema().map_err(ApiError::from_config_error)?;
        }
        Ok(cfg)
    }

    /// Computes a dry-run preview and field-level diff without modifying the file on disk.
    pub fn preview_patch(&self, patch: &ConfigPatch) -> Result<ConfigPreviewReport, ApiError> {
        let current = self.get_config()?;
        let next = apply_patch_to_config(&current, patch)?;
        let changes = diff_configs(&current, &next);
        let rendered_toml = next
            .render_for_path(&self.config_path)
            .map_err(ApiError::from_config_error)?;
        Ok(ConfigPreviewReport {
            config_path: self.config_path.display().to_string(),
            valid: true,
            file_warnings: file_warnings(&next),
            changes,
            rendered_toml,
        })
    }

    /// Runs one write and reports what it changed.
    ///
    /// The files the config names are looked at only after the lock is released: they may be on a
    /// network drive that does not answer, and that must not block every other writer.
    fn change_config(
        &self,
        dry_run: bool,
        change: impl FnOnce(&Config) -> Result<Config, ConfigError>,
    ) -> Result<ConfigPreviewReport, ConfigError> {
        let path = &self.config_path;
        let (next, mut report) = Config::update_atomic(path, dry_run, |current, _raw| {
            let next = change(current)?;
            let report = ConfigPreviewReport {
                config_path: path.display().to_string(),
                valid: true,
                file_warnings: Vec::new(),
                changes: diff_configs(current, &next),
                rendered_toml: next.render_for_path(path)?,
            };
            Ok((Some(next.clone()), (next, report)))
        })?;
        report.file_warnings = file_warnings(&next);
        Ok(report)
    }

    /// Applies a partial config patch atomically under an exclusive read-modify-write lock,
    /// preserving comments and writing `.bak` for rollback without losing concurrent updates.
    pub fn apply_patch(
        &self,
        patch: &ConfigPatch,
        dry_run: bool,
        require_existing_files: bool,
    ) -> Result<ConfigPreviewReport, ApiError> {
        let mut api_err: Option<ApiError> = None;
        let res = self.change_config(dry_run, |current| {
            let next = match apply_patch_to_config(current, patch) {
                Ok(n) => n,
                Err(e) => {
                    api_err = Some(e);
                    return Err(ConfigError::Validation("patch error".into()));
                }
            };
            if require_existing_files {
                next.validate_files()?;
            }
            Ok(next)
        });
        if let Some(e) = api_err {
            return Err(e);
        }
        res.map_err(ApiError::from_config_error)
    }

    /// Adds a process trigger atomically under exclusive lock (preserving all other settings & comments).
    pub fn add_process_trigger(
        &self,
        process_name: &str,
        dry_run: bool,
    ) -> Result<ConfigPreviewReport, ApiError> {
        self.add_process_trigger_with_grace(process_name, None, dry_run)
    }

    /// Like [`Self::add_process_trigger`] and optionally sets `mirror.grace_ms` in the same write.
    pub fn add_process_trigger_with_grace(
        &self,
        process_name: &str,
        grace_ms: Option<u64>,
        dry_run: bool,
    ) -> Result<ConfigPreviewReport, ApiError> {
        let clean = process_name.trim().to_string();
        if clean.is_empty() {
            return Err(ApiError::new(
                ErrorCode::InvalidArguments,
                "Process trigger name cannot be empty",
            ));
        }
        self.change_config(dry_run, |current| {
            let mut next = current.clone();
            if !next.triggers.processes.iter().any(|p| p == &clean) {
                next.triggers.processes.push(clean.clone());
            }
            if let Some(ms) = grace_ms {
                next.mirror.grace_ms = ms;
            }
            Ok(next)
        })
        .map_err(ApiError::from_config_error)
    }

    /// Removes a process trigger atomically under exclusive lock.
    pub fn remove_process_trigger(
        &self,
        process_name: &str,
        dry_run: bool,
    ) -> Result<ConfigPreviewReport, ApiError> {
        let clean = process_name.trim().to_string();
        let mut not_found = false;
        let res = self.change_config(dry_run, |current| {
            if !current.triggers.processes.iter().any(|p| p == &clean) {
                not_found = true;
                return Err(ConfigError::Validation("trigger not found".into()));
            }
            let mut next = current.clone();
            next.triggers.processes.retain(|p| p != &clean);
            Ok(next)
        });
        if not_found {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("Trigger process \"{clean}\" is not configured"),
            ));
        }
        res.map_err(ApiError::from_config_error)
    }

    /// Adds or updates a structured priority automation rule atomically under exclusive lock.
    pub fn upsert_rule(&self, rule: AutomationRule, dry_run: bool) -> Result<Config, ApiError> {
        Config::update_atomic(&self.config_path, dry_run, |current, _raw| {
            let mut next = current.clone();
            if let Some(existing) = next.triggers.rules.iter_mut().find(|r| r.name == rule.name) {
                *existing = rule.clone();
            } else {
                next.triggers.rules.push(rule.clone());
            }
            next.validate_schema()?;
            let out = next.clone();
            Ok((Some(next), out))
        })
        .map_err(ApiError::from_config_error)
    }

    /// Lists all named profiles in config.
    pub fn list_profiles(&self) -> Result<BTreeMap<String, ProfileOverride>, ApiError> {
        Ok(self.get_config()?.profiles)
    }

    /// Creates a named profile, or updates the given fields of an existing one, atomically under
    /// exclusive lock.
    pub fn upsert_profile(
        &self,
        name: &str,
        profile: ProfileOverride,
        dry_run: bool,
    ) -> Result<Config, ApiError> {
        let clean = name.trim().to_string();
        if clean.is_empty() {
            return Err(ApiError::new(
                ErrorCode::InvalidArguments,
                "Profile name cannot be empty",
            ));
        }
        Config::update_atomic(&self.config_path, dry_run, |current, _raw| {
            let mut next = current.clone();
            next.profiles
                .entry(clean.clone())
                .or_default()
                .update(profile);
            next.validate_schema()?;
            let out = next.clone();
            Ok((Some(next), out))
        })
        .map_err(ApiError::from_config_error)
    }

    /// Removes a named profile atomically under exclusive lock.
    pub fn remove_profile(&self, name: &str, dry_run: bool) -> Result<Config, ApiError> {
        let clean = name.trim().to_string();
        let mut missing = false;
        let res = Config::update_atomic(&self.config_path, dry_run, |current, _raw| {
            if !current.profiles.contains_key(&clean) {
                missing = true;
                return Err(ConfigError::Validation("profile not found".into()));
            }
            let mut next = current.clone();
            next.profiles.remove(&clean);
            let out = next.clone();
            Ok((Some(next), out))
        });
        if missing {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("Profile \"{clean}\" not found"),
            ));
        }
        res.map_err(ApiError::from_config_error)
    }

    /// Applies a named profile onto active config settings atomically under exclusive lock.
    pub fn apply_profile(
        &self,
        name: &str,
        dry_run: bool,
    ) -> Result<ConfigPreviewReport, ApiError> {
        self.change_config(dry_run, |current| current.with_profile_applied(name))
            .map_err(ApiError::from_config_error)
    }

    /// Idempotent, reversible schema migration for legacy v0.1/v0.2 configs under exclusive lock.
    /// Never overwrites user values or strips comments; creates `.bak` atomically with `sync_all()`.
    pub fn migrate_config(&self, dry_run: bool) -> Result<ConfigMigrationReport, ApiError> {
        if !self.config_path.is_file() {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("Config file does not exist: {}", self.config_path.display()),
            ));
        }
        let path = self.config_path.clone();
        Config::rewrite_atomic(&self.config_path, dry_run, |current, existing_raw| {
            let raw = existing_raw.unwrap_or_default();
            let has_schema_key = raw
                .lines()
                .any(|l| l.trim_start().starts_with("schema_version"));
            let from_version = if has_schema_key {
                current.schema_version
            } else {
                0
            };

            if has_schema_key && current.schema_version == CURRENT_CONFIG_SCHEMA_VERSION {
                return Ok((
                    None,
                    ConfigMigrationReport {
                        config_path: path.display().to_string(),
                        dry_run,
                        already_current: true,
                        from_version,
                        to_version: CURRENT_CONFIG_SCHEMA_VERSION,
                        backup_path: None,
                        changes: Vec::new(),
                    },
                ));
            }

            let mut migrated = current.clone();
            migrated.schema_version = CURRENT_CONFIG_SCHEMA_VERSION;
            let mut changes = vec![ConfigDiffEntry {
                key: "schema_version".into(),
                before: if has_schema_key {
                    from_version.to_string()
                } else {
                    "(legacy unversioned)".into()
                },
                after: CURRENT_CONFIG_SCHEMA_VERSION.to_string(),
            }];
            changes.extend(diff_configs(current, &migrated));

            let backup_path = if !dry_run {
                Some(config_backup_path(&path).display().to_string())
            } else {
                None
            };

            Ok((
                Some(migrated),
                ConfigMigrationReport {
                    config_path: path.display().to_string(),
                    dry_run,
                    already_current: false,
                    from_version,
                    to_version: CURRENT_CONFIG_SCHEMA_VERSION,
                    backup_path,
                    changes,
                },
            ))
        })
        .map_err(ApiError::from_config_error)
    }

    /// See [`Config::rollback`].
    pub fn rollback_config(&self) -> Result<Rollback, ApiError> {
        Config::rollback(&self.config_path).map_err(ApiError::from_config_error)
    }

    /// Generates a comprehensive diagnostics bundle without leaking sensitive values.
    pub fn diagnose(
        &self,
        capabilities: PlatformCapabilities,
        ipc_endpoint: String,
        daemon_reachable: bool,
    ) -> DiagnosticsReport {
        let config_exists = self.config_path.is_file();
        let (config_valid, config_error) = if config_exists {
            match Config::load(&self.config_path).and_then(|c| c.validate_files().map(|()| c)) {
                Ok(_) => (true, None),
                Err(e) => (false, Some(e.to_string())),
            }
        } else {
            (true, None)
        };
        let backup_exists = config_backup_path(&self.config_path).is_file();
        let state_path = default_state_path();
        let state_exists = state_path.is_file();

        let mut checks = vec![
            DiagnosticCheck {
                name: "config".into(),
                ok: config_valid,
                detail: if !config_exists {
                    "No config file yet (defaults apply)".into()
                } else if config_valid {
                    "Config schema and referenced assets valid".into()
                } else {
                    config_error.clone().unwrap_or_default()
                },
            },
            DiagnosticCheck {
                name: "daemon_ipc".into(),
                ok: daemon_reachable,
                detail: if daemon_reachable {
                    format!("Daemon reachable at {ipc_endpoint}")
                } else {
                    format!("Daemon not running ({ipc_endpoint})")
                },
            },
            DiagnosticCheck {
                name: "display_server".into(),
                ok: capabilities.monitor_discovery.state
                    != crate::core::capabilities::CapabilityState::Unsupported,
                detail: format!(
                    "{} ({})",
                    capabilities.display_server.as_str(),
                    capabilities.monitor_discovery.mechanism
                ),
            },
        ];

        for perm in &capabilities.permissions {
            checks.push(DiagnosticCheck {
                name: format!("permission:{}", perm.name),
                ok: perm.granted,
                detail: if perm.granted {
                    format!("{} granted", perm.name)
                } else {
                    format!("{} missing: {}", perm.name, perm.instructions)
                },
            });
        }

        DiagnosticsReport {
            version: env!("CARGO_PKG_VERSION").to_string(),
            api_version: CONTROL_API_VERSION.to_string(),
            config_path: self.config_path.display().to_string(),
            config_exists,
            config_valid,
            config_error,
            backup_exists,
            state_path: state_path.display().to_string(),
            state_exists,
            ipc_endpoint,
            daemon_reachable,
            capabilities,
            checks,
        }
    }
}

fn file_warnings(cfg: &Config) -> Vec<String> {
    cfg.validate_files()
        .err()
        .map(|err| err.to_string())
        .into_iter()
        .collect()
}

/// Applies a [`ConfigPatch`] to a cloned [`Config`] and validates the resulting schema.
pub fn apply_patch_to_config(current: &Config, patch: &ConfigPatch) -> Result<Config, ApiError> {
    let mut next = current.clone();
    if let Some(primary) = &patch.primary {
        next.general.primary = primary.clone();
    }
    if let Some(outputs) = &patch.poster_outputs {
        next.general.poster_outputs = outputs.clone();
    }
    if let Some(policy) = patch.pointer_policy {
        next.general.pointer_policy = policy;
        next.general.pointer_jail = policy != PointerPolicy::Disabled;
    } else if let Some(jail) = patch.pointer_jail {
        next.general.switch_pointer_jail(jail);
    }
    if let Some(guard) = patch.pointer_guard {
        next.general.pointer_guard = guard;
    }
    if let Some(v) = patch.poster_on_sleep {
        next.general.poster_on_sleep = v;
    }
    if let Some(v) = patch.listen_randr {
        next.general.listen_randr = v;
    }
    if let Some(v) = patch.poll_ms {
        next.general.poll_ms = v;
    }
    if let Some(bg) = &patch.background {
        next.poster.select_background(bg.clone());
    }
    if let Some(rate) = patch.video_speed {
        next.poster.video_speed = rate;
    }
    if let Some(muted) = patch.video_muted {
        next.poster.video_muted = muted;
    }
    if let Some(paused) = patch.video_paused {
        next.poster.video_paused = paused;
    }
    if let Some(repeat) = patch.video_loop {
        next.poster.video_loop = repeat;
    }
    if let Some(logo_opt) = &patch.logo {
        next.poster.logo = logo_opt.clone();
    }
    if let Some(lw) = &patch.logo_width {
        next.poster.logo_width =
            parse_logo_width(lw).map_err(|e| ApiError::new(ErrorCode::ConfigValidationError, e))?;
    }
    if let Some(pos) = patch.logo_position {
        next.poster.logo_position = pos;
    }
    if let Some(fit) = patch.fit {
        next.poster.fit = fit;
    }
    if let Some(hex) = &patch.background_color {
        next.poster.background_color =
            parse_hex_color(hex).map_err(|e| ApiError::new(ErrorCode::ConfigValidationError, e))?;
    }
    if let Some(pm) = patch.protection_mode {
        next.poster.protection_mode = pm;
    }
    if let Some(evac) = patch.evacuate_windows {
        next.poster.evacuate_windows = evac;
    }
    if let Some(wm) = patch.window_mode {
        next.poster.window_mode = wm;
    }
    if let Some(rm) = &patch.restore_mode {
        next.mirror.restore_mode = parse_restore_mode(rm)
            .map_err(|e| ApiError::new(ErrorCode::ConfigValidationError, e))?;
    }
    if let Some(hz) = patch.max_refresh {
        next.mirror.max_refresh = hz;
    }
    if let Some(pl) = patch.placement {
        next.mirror.placement = pl;
    }
    if let Some(ms) = patch.grace_ms {
        next.mirror.grace_ms = ms;
    }
    if let Some(procs) = &patch.triggers_processes {
        next.triggers.processes = procs.clone();
    }
    if let Some(ms) = patch.triggers_poll_ms {
        next.triggers.poll_ms = ms;
    }
    if let Some(mins) = patch.session_timeout_min {
        next.triggers.session_timeout_min = mins;
    }
    if let Some(pol) = patch.automation_policy {
        next.triggers.policy = pol;
    }
    if let Some(uid_only) = patch.match_current_user_only {
        next.triggers.match_current_user_only = uid_only;
    }
    if let Some(v) = patch.tray {
        next.ui.tray = v;
    }
    if let Some(v) = patch.notify {
        next.ui.notify = v;
    }
    if let Some(v) = patch.language {
        next.ui.language = v;
    }
    if let Some(v) = patch.theme {
        next.ui.theme = v;
    }

    next.validate_schema()
        .map_err(ApiError::from_config_error)?;
    Ok(next)
}

/// Computes human- and machine-readable field diffs between two configs.
pub fn diff_configs(before: &Config, after: &Config) -> Vec<ConfigDiffEntry> {
    let a = serde_json::to_value(before).unwrap_or(Value::Null);
    let b = serde_json::to_value(after).unwrap_or(Value::Null);
    let mut out = Vec::new();
    diff_json_values("", &a, &b, &mut out);
    out
}

fn diff_json_values(prefix: &str, a: &Value, b: &Value, out: &mut Vec<ConfigDiffEntry>) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(ma), Value::Object(mb)) => {
            let mut keys: Vec<&String> = ma.keys().chain(mb.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let path = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                let va = ma.get(k).unwrap_or(&Value::Null);
                let vb = mb.get(k).unwrap_or(&Value::Null);
                diff_json_values(&path, va, vb, out);
            }
        }
        _ => {
            out.push(ConfigDiffEntry {
                key: prefix.to_string(),
                before: a.to_string(),
                after: b.to_string(),
            });
        }
    }
}

/// Machine-readable JSON Schema (Draft 2020-12) describing Perdeon's versioned `config.toml` schema
/// including defaults, valid ranges, descriptions, and platform-specific notes.
pub fn config_json_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://perdeon.dev/schemas/config.v1.json",
        "title": "Perdeon Configuration",
        "description": "Versioned configuration schema for Perdeon — Your displays, your rules.",
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "schema_version": {
                "type": "integer",
                "minimum": 1,
                "maximum": CURRENT_CONFIG_SCHEMA_VERSION,
                "default": CURRENT_CONFIG_SCHEMA_VERSION,
                "description": "Configuration schema version."
            },
            "general": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "primary": {
                        "type": "string",
                        "minLength": 1,
                        "default": "auto",
                        "description": "Primary display connector/identifier or \"auto\"."
                    },
                    "poster_outputs": {
                        "oneOf": [
                            { "const": "auto" },
                            { "type": "array", "minItems": 1, "items": { "type": "string", "minLength": 1 } }
                        ],
                        "default": "auto",
                        "description": "Secondary outputs displaying the poster (\"auto\" or explicit list)."
                    },
                    "pointer_jail": {
                        "type": "boolean",
                        "default": true,
                        "description": "Legacy boolean switch enabling pointer confinement in poster mode."
                    },
                    "pointer_policy": {
                        "type": "string",
                        "enum": ["block_poster_outputs", "primary_only", "disabled"],
                        "default": "block_poster_outputs",
                        "description": "Pointer confinement scope. Supported on Linux X11, Windows, and macOS; unsupported globally on Wayland."
                    },
                    "pointer_guard": {
                        "type": "string",
                        "enum": ["auto", "standard", "strict"],
                        "default": "auto",
                        "description": "macOS only. standard puts the pointer back as soon as it is on a poster and needs no permission; strict lets no movement onto a poster and needs Accessibility; auto is strict if that permission is already there, otherwise standard."
                    },
                    "poster_on_sleep": {
                        "type": "boolean",
                        "default": true,
                        "description": "Switch to and preserve poster mode across suspend/resume."
                    },
                    "listen_randr": {
                        "type": "boolean",
                        "default": true,
                        "description": "Subscribe to live display hotplug/mode events (X11 RandR / platform equivalent)."
                    },
                    "poll_ms": {
                        "type": "integer",
                        "minimum": 50,
                        "default": 500,
                        "description": "General polling cadence in milliseconds."
                    }
                }
            },
            "poster": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "background": { "type": "string", "default": "", "description": "Local image or video file, perdeon:<preset>, or empty for solid color." },
                    "video_speed": { "type": "integer", "minimum": 25, "maximum": 200, "default": 100 },
                    "video_loop": { "type": "boolean", "default": true },
                    "video_muted": { "type": "boolean", "default": true },
                    "video_paused": { "type": "boolean", "default": false },
                    "logo": { "type": ["string", "null"], "default": null, "description": "Optional transparent PNG logo overlay path." },
                    "logo_width": { "type": "string", "default": "24%", "description": "Logo width as percentage (\"24%\") or pixels (\"800px\")." },
                    "logo_position": {
                        "type": "string",
                        "enum": ["center", "top-left", "top-center", "top-right", "center-left", "center-right", "bottom-left", "bottom-center", "bottom-right"],
                        "default": "center"
                    },
                    "fit": { "type": "string", "enum": ["zoom", "fit", "stretch", "center"], "default": "zoom" },
                    "background_color": { "type": "string", "pattern": "^#?([0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$", "default": "#101014" },
                    "protection_mode": {
                        "type": "string",
                        "enum": ["standard", "strict"],
                        "default": "standard",
                        "description": "standard: decorative curtain below normal windows; strict: kept raised above normal windows with stray-window guard."
                    },
                    "evacuate_windows": { "type": ["boolean", "null"], "default": null, "description": "Override whether strict mode moves stray managed windows back to primary (X11)." },
                    "window_mode": {
                        "type": "string",
                        "enum": ["ewmh-below", "strict-above", "desktop", "override"],
                        "default": "ewmh-below",
                        "description": "X11 window stacking strategy (Linux X11 specific)."
                    }
                }
            },
            "mirror": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "restore_mode": { "type": "string", "default": "snapshot", "description": "\"snapshot\", \"max\", or \"<W>x<H>[@<Hz>]\"." },
                    "max_refresh": { "type": "number", "exclusiveMinimum": 0, "default": 30.0 },
                    "placement": { "type": "string", "enum": ["right_of_primary", "left_of_primary", "above_primary", "below_primary"], "default": "right_of_primary" },
                    "grace_ms": { "type": "integer", "minimum": 0, "default": 2000, "description": "Hysteresis delay before returning to poster mode after trigger exit." }
                }
            },
            "triggers": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "processes": { "type": "array", "items": { "type": "string", "minLength": 1 } },
                    "poll_ms": { "type": "integer", "minimum": 50, "default": 500 },
                    "session_timeout_min": { "type": "integer", "minimum": 0, "default": 0 },
                    "policy": { "type": "string", "enum": ["auto", "confirm", "disabled"], "default": "auto" },
                    "match_current_user_only": { "type": "boolean", "default": true },
                    "rules": {
                        "type": "array",
                        "description": "Deterministic priority automation rules (higher priority wins).",
                        "items": {
                            "type": "object",
                            "required": ["name", "when", "action"],
                            "properties": {
                                "name": { "type": "string", "minLength": 1 },
                                "enabled": { "type": "boolean", "default": true },
                                "priority": { "type": "integer", "default": 50 },
                                "when": { "type": "object" },
                                "action": { "type": "object" }
                            }
                        }
                    }
                }
            },
            "ui": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "tray": { "type": "boolean", "default": false },
                    "notify": { "type": "boolean", "default": false },
                    "language": { "type": "string", "enum": ["auto", "tr", "en"], "default": "auto" },
                    "theme": { "type": "string", "enum": ["auto", "light", "dark"], "default": "auto" }
                }
            },
            "profiles": {
                "type": "object",
                "description": "Named display/curtain preset overrides.",
                "additionalProperties": { "type": "object" }
            }
        }
    })
}
