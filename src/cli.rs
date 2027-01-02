use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{json, Value};
use tracing_subscriber::EnvFilter;

use crate::config::{
    default_config_path, expand_tilde, AutomationPolicy, Config, ConfigError, FitMode,
    PointerGuard, PointerPolicy, PosterOutputsSpec, ProfileOverride, ProtectionMode,
};
use crate::core::capabilities::PlatformCapabilities;
use crate::core::control::{
    config_json_schema, ApiEnvelope, ApiError, ConfigPatch, ConfigPreviewReport, ControlService,
    ErrorCode,
};
use crate::core::layout::resolve_roles;
use crate::core::types::{RequestedMode, ScreenTopology};
use crate::daemon::{run_daemon, DaemonOptions};
use crate::install::{autostarts_other_program, install_user, uninstall_user, UserInstallPaths};
use crate::ipc::{default_ipc_endpoint, ensure_endpoint_is_free, IpcClient};
use crate::mcp::{run_stdio_server, McpContext};
use crate::modes::StatusReport;
use crate::platform::{query_monitors_platform, runtime_capabilities};
use crate::poster::{check_picture, render_preview_to_file};
use crate::state::StateError;

/// Replaces the std macro in this file: that one panics when the reader has gone away, as in
/// `perdeon displays | head`.
macro_rules! println {
    () => {
        write_stdout(format_args!(""))
    };
    ($($arg:tt)*) => {
        write_stdout(format_args!($($arg)*))
    };
}

fn write_stdout(text: std::fmt::Arguments<'_>) {
    use std::io::Write;
    let Err(err) = writeln!(std::io::stdout(), "{text}") else {
        return;
    };
    if err.kind() == std::io::ErrorKind::BrokenPipe {
        std::process::exit(0);
    }
    emit_cli_error(
        ApiError::new(
            ErrorCode::InternalError,
            format!("Cannot write the output: {err}"),
        ),
        false,
    );
}

#[derive(Debug, Parser)]
#[command(
    name = "perdeon",
    version,
    about = "Perdeon — Your displays, your rules. Cross-platform secondary display curtain, mirroring, and automation utility."
)]
pub struct Cli {
    /// Emit versioned machine-readable JSON output (`api_version = "1.0"`)
    #[arg(long, global = true)]
    pub json: bool,

    /// Override config.toml path for subcommands
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Run the background daemon in the foreground (systemd/launchd/user-agent friendly)
    Daemon(DaemonArgs),

    /// Switch live daemon mode (auto | poster | mirror)
    Mode {
        #[arg(value_enum)]
        mode: ModeArg,
    },

    /// Toggle poster <-> mirror (exits auto mode into manual hold)
    Toggle,

    /// Approve a pending mirror confirmation (under automation policy = confirm) while keeping Auto mode
    Confirm,

    /// Cleanly stop the running background daemon over local IPC / D-Bus
    Quit,

    /// Inspect live daemon status
    Status {
        /// Output raw JSON status (backward-compatible flag; global `--json` outputs versioned envelope)
        #[arg(long)]
        json: bool,
    },

    /// List connected and available displays (alias: `monitors`)
    #[command(alias = "monitors")]
    Displays {
        /// Optional display name filter
        #[arg(long)]
        name: Option<String>,
        /// Output JSON
        #[arg(long)]
        json: bool,
    },

    /// Query runtime OS/display-server capabilities and OS permission status
    Capabilities,

    /// Configure poster outputs, presets, pictures, video, logo and curtain protection
    Poster {
        #[command(subcommand)]
        action: PosterAction,
    },

    /// Configure pointer confinement policy
    Pointer {
        #[command(subcommand)]
        action: PointerAction,
    },

    /// Manage automatic mirror triggers, grace period, and automation policy
    Trigger {
        #[command(subcommand)]
        action: TriggerAction,
    },

    /// Create, list, apply, or delete named display profiles
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },

    /// Inspect, validate, diff, apply, migrate, or roll back config.toml
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },

    /// Render the configured poster to a PNG file on disk
    Preview(PreviewArgs),

    /// Signal an external session start/end trigger
    Session {
        #[arg(value_enum)]
        action: SessionArg,
    },

    /// Live-reload config and poster assets in the running daemon
    Reload,

    /// Run diagnostics across config, IPC, display server, capabilities, and permissions
    Diagnose,

    /// Subscribe to live daemon events as newline-delimited JSON
    Events {
        /// Optional maximum number of events to print before exiting (0 = stream until interrupted)
        #[arg(long, default_value_t = 0)]
        count: usize,
    },

    /// Start the local stdio MCP server for AI agents (Hermes, Claude, Codex, etc.)
    Mcp,

    /// Open the native desktop settings GUI
    Settings,

    /// Install user autostart service, launcher, icon, and optional desktop integrations
    InstallUser {
        /// Print planned actions without writing to disk
        #[arg(long)]
        dry_run: bool,
    },

    /// Remove files installed by install-user (never deletes user config.toml)
    UninstallUser {
        /// Print planned removals without deleting files
        #[arg(long)]
        dry_run: bool,
    },

    // 🥚 easter egg: hidden backstage command, unlisted in help or README
    #[command(hide = true)]
    Sahne,
}

#[derive(Debug, Args)]
pub struct DaemonArgs {
    /// Disable pointer confinement for this daemon run
    #[arg(long)]
    pub no_jail: bool,

    /// Log verbosity (error, warn, info, debug, trace)
    #[arg(long, default_value = "info", value_name = "LEVEL")]
    pub log_level: String,

    /// Override IPC socket / named pipe endpoint
    #[arg(long, value_name = "ENDPOINT")]
    pub ipc: Option<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ModeArg {
    Auto,
    Poster,
    Mirror,
}

impl ModeArg {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Poster => "poster",
            Self::Mirror => "mirror",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum PosterAction {
    /// Update poster outputs, artwork, layout, color, or protection mode non-destructively
    Set {
        /// Poster outputs: "auto" or comma-separated connector names (e.g. "HDMI-2,DP-1")
        #[arg(long)]
        outputs: Option<String>,
        /// Local image or video, perdeon:tide|cove|silk|atrium|oled|aurora|dusk, or "" for color
        #[arg(long)]
        background: Option<String>,
        /// Video speed in percent (25 to 200)
        #[arg(long)]
        video_speed: Option<u16>,
        #[arg(long)]
        video_muted: Option<bool>,
        #[arg(long)]
        video_paused: Option<bool>,
        #[arg(long)]
        video_loop: Option<bool>,
        /// Transparent PNG logo path
        #[arg(long)]
        logo: Option<String>,
        /// Remove configured logo
        #[arg(long)]
        clear_logo: bool,
        /// Logo width ("24%" or "640px")
        #[arg(long)]
        logo_width: Option<String>,
        /// Logo position (center|top-left|top-center|top-right|center-left|center-right|bottom-left|bottom-center|bottom-right)
        #[arg(long)]
        logo_position: Option<String>,
        /// Scaling mode (zoom|fit|stretch|center)
        #[arg(long)]
        fit: Option<String>,
        /// Solid/letterbox hex color (e.g. #101014)
        #[arg(long)]
        background_color: Option<String>,
        /// Curtain protection mode (standard|strict)
        #[arg(long)]
        protection_mode: Option<String>,
        /// Evacuate stray windows off poster displays back to primary in strict mode (true|false)
        #[arg(long)]
        evacuate_windows: Option<bool>,
        /// X11 window stacking mode (ewmh-below|strict-above|desktop|override)
        #[arg(long)]
        window_mode: Option<String>,
        /// Preview diff without saving to disk
        #[arg(long)]
        dry_run: bool,
        /// Reload running daemon after applying
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum PointerAction {
    /// Set pointer confinement policy (block_poster_outputs | primary_only | disabled)
    Set {
        policy: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
    /// Choose how firmly macOS holds the pointer (auto | standard | strict). Only strict needs a
    /// permission
    Guard {
        guard: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum TriggerAction {
    /// List configured triggers, grace period, and automation policy
    List,
    /// Add a process trigger (and optionally update grace_ms)
    Add {
        process: String,
        #[arg(long)]
        grace_ms: Option<u64>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
    /// Remove a process trigger
    Remove {
        process: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
    /// Update automation policy (auto | confirm | disabled) and/or timing parameters
    Policy {
        #[arg(long)]
        policy: Option<String>,
        #[arg(long)]
        grace_ms: Option<u64>,
        #[arg(long)]
        poll_ms: Option<u64>,
        #[arg(long)]
        session_timeout_min: Option<u64>,
        #[arg(long)]
        match_current_user_only: Option<bool>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProfileAction {
    /// List all configured profiles
    List,
    /// Create a named profile, or update the given fields of an existing one
    Set {
        name: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        background: Option<String>,
        #[arg(long)]
        fit: Option<String>,
        #[arg(long)]
        protection_mode: Option<String>,
        #[arg(long)]
        pointer_policy: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Apply a named profile onto active config
    Apply {
        name: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
    /// Delete a named profile without touching other settings
    Remove {
        name: String,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Validate TOML schema and referenced asset files
    Validate {
        /// Skip checking whether referenced image files exist on disk
        #[arg(long)]
        schema_only: bool,
    },
    /// Print current resolved configuration
    Get,
    /// Print machine-readable JSON Schema (Draft 2020-12) for config.toml
    Schema,
    /// Preview field-level diff for a JSON ConfigPatch without writing disk
    Diff {
        /// JSON ConfigPatch payload
        #[arg(long, value_name = "JSON")]
        patch_json: String,
    },
    /// Atomically apply a JSON ConfigPatch (preserves comments, writes .bak)
    Apply {
        /// JSON ConfigPatch payload
        #[arg(long, value_name = "JSON")]
        patch_json: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
    /// Idempotent, reversible migration for legacy unversioned config files
    Migrate {
        #[arg(long)]
        dry_run: bool,
    },
    /// Atomically restore previous config.toml.bak backup
    Rollback {
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        reload: bool,
    },
}

#[derive(Debug, Args)]
pub struct PreviewArgs {
    /// Output PNG path (default: ./perdeon-preview.png)
    #[arg(
        long,
        short = 'o',
        value_name = "PATH",
        default_value = "perdeon-preview.png"
    )]
    pub output: PathBuf,

    /// Target resolution (e.g. 3840x2160). Auto-detected from connected poster monitor if omitted.
    #[arg(long, value_name = "GxY")]
    pub size: Option<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum SessionArg {
    Start,
    End,
}

/// Shared entrypoint for both `perdeon` and `perdeonw` binaries.
///
/// Filters macOS Finder `-psn_*` launch flags, opens the Settings GUI when launched with no
/// subcommand (if compiled with `gui`), and ensures `perdeon mcp` NEVER corrupts stdout framing
/// with JSON error envelopes even if `--json` was passed.
pub fn run_binary_entry() {
    let filtered_args: Vec<std::ffi::OsString> = std::env::args_os()
        .filter(|a| !a.to_str().is_some_and(|s| s.starts_with("-psn_")))
        .collect();
    let cli = Cli::parse_from(filtered_args);
    if matches!(cli.command, Some(Commands::Daemon(_))) && !crate::watchdog::enter() {
        return;
    }
    let is_mcp = matches!(cli.command, Some(Commands::Mcp));
    let json_errors = cli.json && !is_mcp;

    // Bare launch (`perdeon` / macOS Finder double-click / Windows shortcut): launch Settings GUI
    // if enabled, otherwise print CLI help cleanly.
    match &cli.command {
        None => {
            #[cfg(feature = "gui")]
            {
                open_settings(cli.config, true, json_errors);
                return;
            }
            #[cfg(not(feature = "gui"))]
            {
                use clap::CommandFactory;
                let _ = Cli::command().print_help();
                println!();
                return;
            }
        }
        Some(Commands::Settings) => {
            open_settings(cli.config, false, json_errors);
            return;
        }
        #[cfg(target_os = "macos")]
        Some(Commands::Daemon(args)) => {
            init_logging(&args.log_level);
            let opts = DaemonOptions {
                config_path: cli.config.unwrap_or_else(default_config_path),
                no_jail: args.no_jail,
                state_path: None,
                lock_path: None,
                ipc_endpoint: args.ipc.clone(),
            };
            let started = new_runtime()
                .and_then(|rt| rt.block_on(prepare_daemon_endpoint(args.ipc.as_deref())))
                .and_then(|()| {
                    crate::daemon::run_macos_daemon_on_main_thread(opts).map_err(daemon_error)
                });
            if let Err(err) = started {
                emit_cli_error(err, json_errors);
            }
            return;
        }
        _ => {}
    }

    let ended = new_runtime().and_then(|rt| {
        let ended = rt.block_on(dispatch(cli));
        // A picture may still be loading from a server that does not answer.
        rt.shutdown_timeout(std::time::Duration::from_secs(2));
        ended
    });
    if let Err(err) = ended {
        emit_cli_error(err, json_errors);
    }
}

fn new_runtime() -> Result<tokio::runtime::Runtime, ApiError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| {
            ApiError::new(
                ErrorCode::InternalError,
                format!("Failed to initialize Tokio runtime: {err}"),
            )
        })
}

fn emit_cli_error(err: ApiError, json_mode: bool) -> ! {
    use std::io::Write;
    // A closed pipe must not replace the exit code, so failed writes are ignored here and below.
    if json_mode {
        exit_with_failure(err, None)
    } else {
        let exit_code = err.code.exit_code();
        let mut stderr = std::io::stderr();
        let _ = writeln!(stderr, "Error [{:?}]: {}", err.code, err.message);
        if let Some(hint) = &err.hint {
            let _ = writeln!(stderr, "Hint: {hint}");
        }
        std::process::exit(exit_code)
    }
}

/// Ends the process with the JSON answer of a command that failed. `data` tells what it did before.
fn exit_with_failure(err: ApiError, data: Option<Value>) -> ! {
    use std::io::Write;
    let exit_code = err.code.exit_code();
    let env = ApiEnvelope {
        data,
        ..ApiEnvelope::err(err)
    };
    if let Ok(s) = serde_json::to_string_pretty(&env) {
        let _ = writeln!(std::io::stdout(), "{s}");
    }
    std::process::exit(exit_code)
}

/// `--ipc` isolates a daemon exactly like PERDEON_IPC_ENDPOINT, so it becomes that variable before
/// anything else reads it. Then the daemon is refused while its displays are still untouched if
/// another one is already listening.
async fn prepare_daemon_endpoint(ipc: Option<&str>) -> Result<(), ApiError> {
    if let Some(endpoint) = ipc {
        std::env::set_var("PERDEON_IPC_ENDPOINT", endpoint);
    }
    ensure_endpoint_is_free(&default_ipc_endpoint()).await
}

/// Keeps the code of an error that already has one; everything else that stops a daemon comes from
/// the display system.
fn daemon_error(err: anyhow::Error) -> ApiError {
    let err = match err.downcast::<ApiError>() {
        Ok(api) => return api,
        Err(err) => err,
    };
    if let Some(StateError::AlreadyRunning { .. }) = err.downcast_ref::<StateError>() {
        return ApiError::new(ErrorCode::Conflict, format!("{err:#}"))
            .with_hint("A second daemon needs its own PERDEON_STATE_DIR");
    }
    match err.downcast::<ConfigError>() {
        Ok(config) => ApiError::from_config_error(config),
        Err(err) => ApiError::new(ErrorCode::DisplayBackendError, format!("{err:#}")),
    }
}

fn open_settings(config: Option<PathBuf>, start_service: bool, json_errors: bool) {
    #[cfg(all(feature = "gui", target_os = "linux"))]
    crate::gui::on_missing_library(move |library| {
        emit_cli_error(
            ApiError::new(
                ErrorCode::DisplayBackendError,
                format!("The settings window needs {library}, which is not installed"),
            )
            .with_hint(
                "Install libxkbcommon-x11-0 (Debian, Ubuntu, openSUSE) or libxkbcommon-x11 (Fedora, Arch)",
            ),
            json_errors,
        )
    });
    #[cfg(feature = "gui")]
    let (clicked, config_path) = (
        start_service || runs_without_console(),
        config.clone().unwrap_or_else(default_config_path),
    );
    if let Err(err) = run_settings_command(config, start_service) {
        #[cfg(feature = "gui")]
        if clicked {
            crate::gui::say_window_failed(&config_path, &err.message);
        }
        emit_cli_error(err, json_errors);
    }
}

/// Whether this is `perdeonw`, which the Start menu and the tray use: its errors have no terminal.
#[cfg(feature = "gui")]
fn runs_without_console() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.file_stem().is_some_and(|name| name == "perdeonw"))
}

/// Launches the native settings GUI on the main thread (outside Tokio). `start_service` starts the
/// background program as well: a click on the app icon means "use Perdeon", `perdeon settings` does
/// not.
pub fn run_settings_command(config: Option<PathBuf>, start_service: bool) -> Result<(), ApiError> {
    let path = config.unwrap_or_else(default_config_path);
    #[cfg(feature = "gui")]
    {
        crate::gui::launch_settings(path, start_service)
            .map_err(|e| ApiError::new(ErrorCode::DisplayBackendError, format!("{e:#}")))
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = (path, start_service);
        Err(ApiError::new(
            ErrorCode::UnsupportedCapability,
            "This binary was compiled without the `gui` feature.",
        )
        .with_hint("Rebuild with default features (`cargo build --release`)"))
    }
}

/// Dispatches CLI subcommands with unified structured error codes and optional versioned JSON output.
pub async fn dispatch(cli: Cli) -> Result<(), ApiError> {
    let json_mode = cli.json;
    let explicit_config = cli.config.clone();
    let config_path = cli.config.unwrap_or_else(default_config_path);
    let svc = ControlService::new(config_path.clone());
    let ipc = IpcClient::default();

    let Some(command) = cli.command else {
        return run_settings_command(Some(config_path), true);
    };

    match command {
        Commands::Daemon(args) => {
            init_logging(&args.log_level);
            prepare_daemon_endpoint(args.ipc.as_deref()).await?;
            run_daemon(DaemonOptions {
                config_path,
                no_jail: args.no_jail,
                state_path: None,
                lock_path: None,
                ipc_endpoint: args.ipc,
            })
            .await
            .map_err(daemon_error)
        }

        Commands::Mode { mode } => {
            let parsed = RequestedMode::parse(mode.as_str())
                .map_err(|e| ApiError::new(ErrorCode::InvalidArguments, e))?;
            call_daemon(&ipc, "set_mode", json!({ "mode": parsed.as_str() })).await?;
            let status_val = call_daemon(&ipc, "get_status", json!({})).await.ok();
            let current = status_val
                .as_ref()
                .and_then(|v| v.get("mode"))
                .and_then(|v| v.as_str())
                .unwrap_or(parsed.as_str())
                .to_string();
            let auto = status_val
                .as_ref()
                .and_then(|v| v.get("auto"))
                .and_then(|v| v.as_bool())
                .unwrap_or(matches!(parsed, RequestedMode::Auto));

            if json_mode {
                print_envelope(&json!({ "mode": current, "auto": auto }))?;
            } else {
                println!(
                    "Mode updated: {} ({})",
                    current,
                    if auto { "auto" } else { "manual" }
                );
            }
            Ok(())
        }

        Commands::Toggle => {
            let answer = call_daemon(&ipc, "toggle", json!({})).await?;
            let new_mode = answer["mode"].as_str().unwrap_or("poster");
            if json_mode {
                print_envelope(&json!({ "mode": new_mode, "auto": false }))?;
            } else {
                println!("Mode toggled: {new_mode} (manual)");
            }
            Ok(())
        }

        Commands::Confirm => {
            call_daemon(&ipc, "confirm_mirror", json!({})).await?;
            if json_mode {
                print_envelope(&json!({ "confirmed": true, "mode": "mirror", "auto": true }))?;
            } else {
                println!("Confirmed mirror transition (staying in auto mode).");
            }
            Ok(())
        }

        Commands::Quit => {
            stop_daemon(&ipc).await?;
            if json_mode {
                print_envelope(&json!({ "quitting": true, "stopped": true }))?;
            } else {
                println!("Perdeon daemon stopped.");
            }
            Ok(())
        }

        Commands::Status { json: local_json } => {
            let val = call_daemon(&ipc, "get_status", json!({})).await?;
            if json_mode {
                print_envelope(&val)?;
            } else if local_json {
                println!("{}", serde_json::to_string(&val).unwrap_or_default());
            } else {
                let report: StatusReport = serde_json::from_value(val).map_err(|e| {
                    ApiError::new(
                        ErrorCode::InternalError,
                        format!("Failed to parse status JSON: {e}"),
                    )
                })?;
                print_status_table(&report);
            }
            Ok(())
        }

        Commands::Displays {
            name,
            json: local_json,
        } => {
            let mut topology = query_monitors_platform()
                .map_err(|e| ApiError::new(ErrorCode::DisplayBackendError, format!("{e:#}")))?;
            if let Some(ref filter) = name {
                topology.outputs.retain(|o| o.name == *filter);
                if topology.outputs.is_empty() {
                    return Err(ApiError::new(
                        ErrorCode::NotFound,
                        format!("Display \"{filter}\" not found"),
                    ));
                }
            }
            if json_mode {
                print_envelope(&topology)?;
            } else if local_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&topology).unwrap_or_default()
                );
            } else {
                print_monitors_table(&topology);
            }
            Ok(())
        }

        Commands::Capabilities => {
            let caps = session_capabilities(&ipc).await;
            if json_mode {
                print_envelope(&caps)?;
            } else {
                println!(
                    "Perdeon Capabilities — {} / {} ({})",
                    caps.os,
                    caps.arch,
                    caps.display_server.as_str()
                );
                println!("  Desktop             : {}", caps.desktop_environment);
                println!(
                    "  Monitor discovery   : {} ({})",
                    caps.monitor_discovery.state.as_str(),
                    caps.monitor_discovery.mechanism
                );
                println!(
                    "  Layout & mirroring  : {} / {}",
                    caps.layout_change.state.as_str(),
                    caps.mirroring.state.as_str()
                );
                println!(
                    "  Poster & layers     : {} / {}",
                    caps.poster_surface.state.as_str(),
                    caps.window_layer_control.state.as_str()
                );
                println!(
                    "  Pointer confinement : {} ({})",
                    caps.pointer_confinement.state.as_str(),
                    caps.pointer_confinement.mechanism
                );
                println!(
                    "  Sleep/Lock/Hotplug  : {} / {} / {}",
                    caps.sleep_wake_events.state.as_str(),
                    caps.screen_lock_events.state.as_str(),
                    caps.hotplug_events.state.as_str()
                );
                for perm in &caps.permissions {
                    println!(
                        "  Permission [{}] : {}",
                        perm.name,
                        if perm.granted {
                            "granted"
                        } else {
                            &perm.instructions
                        }
                    );
                }
            }
            Ok(())
        }

        Commands::Poster { action } => match action {
            PosterAction::Set {
                outputs,
                background,
                video_speed,
                video_muted,
                video_paused,
                video_loop,
                logo,
                clear_logo,
                logo_width,
                logo_position,
                fit,
                background_color,
                protection_mode,
                evacuate_windows,
                window_mode,
                dry_run,
                reload,
            } => {
                let mut patch = ConfigPatch {
                    background,
                    video_speed,
                    video_muted,
                    video_paused,
                    video_loop,
                    logo_width,
                    background_color,
                    evacuate_windows: evacuate_windows.map(Some),
                    ..Default::default()
                };
                if let Some(out_str) = outputs {
                    patch.poster_outputs = Some(parse_outputs_arg(&out_str)?);
                }
                if clear_logo {
                    patch.logo = Some(None);
                } else if let Some(l) = logo {
                    patch.logo = Some(Some(l));
                }
                if let Some(pos) = logo_position {
                    patch.logo_position = Some(parse_serde_enum("logo_position", &pos)?);
                }
                if let Some(f) = fit {
                    patch.fit = Some(parse_serde_enum("fit", &f)?);
                }
                if let Some(pm) = protection_mode {
                    patch.protection_mode = Some(parse_serde_enum("protection_mode", &pm)?);
                }
                if let Some(wm) = window_mode {
                    patch.window_mode = Some(parse_serde_enum("window_mode", &wm)?);
                }

                let report = svc.apply_patch(&patch, dry_run, false)?;
                finish_change(&ipc, report, dry_run, reload, json_mode).await
            }
        },

        Commands::Pointer { action } => {
            let invalid = |e| ApiError::new(ErrorCode::InvalidArguments, e);
            let mut patch = ConfigPatch::default();
            let (dry_run, reload) = match action {
                PointerAction::Set {
                    policy,
                    dry_run,
                    reload,
                } => {
                    patch.pointer_policy = Some(PointerPolicy::parse(&policy).map_err(invalid)?);
                    (dry_run, reload)
                }
                PointerAction::Guard {
                    guard,
                    dry_run,
                    reload,
                } => {
                    patch.pointer_guard = Some(PointerGuard::parse(&guard).map_err(invalid)?);
                    (dry_run, reload)
                }
            };
            let report = svc.apply_patch(&patch, dry_run, false)?;
            finish_change(&ipc, report, dry_run, reload, json_mode).await
        }

        Commands::Trigger { action } => match action {
            TriggerAction::List => {
                let cfg = svc.get_config()?;
                let payload = json!({
                    "processes": cfg.triggers.processes,
                    "policy": cfg.triggers.policy,
                    "match_current_user_only": cfg.triggers.match_current_user_only,
                    "grace_ms": cfg.mirror.grace_ms,
                    "session_timeout_min": cfg.triggers.session_timeout_min,
                    "rules": cfg.triggers.rules
                });
                if json_mode {
                    print_envelope(&payload)?;
                } else {
                    println!(
                        "Triggers (policy: {:?}, grace: {} ms):",
                        cfg.triggers.policy, cfg.mirror.grace_ms
                    );
                    println!("  Processes : {}", cfg.triggers.processes.join(", "));
                    println!("  UID filter: {}", cfg.triggers.match_current_user_only);
                    println!("  Rules     : {}", cfg.triggers.rules.len());
                }
                Ok(())
            }
            TriggerAction::Add {
                process,
                grace_ms,
                dry_run,
                reload,
            } => {
                let report = svc.add_process_trigger_with_grace(&process, grace_ms, dry_run)?;
                finish_change(&ipc, report, dry_run, reload, json_mode).await
            }
            TriggerAction::Remove {
                process,
                dry_run,
                reload,
            } => {
                let report = svc.remove_process_trigger(&process, dry_run)?;
                finish_change(&ipc, report, dry_run, reload, json_mode).await
            }
            TriggerAction::Policy {
                policy,
                grace_ms,
                poll_ms,
                session_timeout_min,
                match_current_user_only,
                dry_run,
                reload,
            } => {
                let parsed_policy = match policy {
                    Some(p) => Some(parse_serde_enum::<AutomationPolicy>("policy", &p)?),
                    None => None,
                };
                let patch = ConfigPatch {
                    automation_policy: parsed_policy,
                    grace_ms,
                    triggers_poll_ms: poll_ms,
                    session_timeout_min,
                    match_current_user_only,
                    ..Default::default()
                };
                let report = svc.apply_patch(&patch, dry_run, false)?;
                finish_change(&ipc, report, dry_run, reload, json_mode).await
            }
        },

        Commands::Profile { action } => match action {
            ProfileAction::List => {
                let profiles = svc.list_profiles()?;
                if json_mode {
                    print_envelope(&profiles)?;
                } else if profiles.is_empty() {
                    println!("No named profiles configured.");
                } else {
                    for (name, p) in &profiles {
                        println!(
                            "  {name}: {}",
                            p.description.as_deref().unwrap_or("(no description)")
                        );
                    }
                }
                Ok(())
            }
            ProfileAction::Set {
                name,
                description,
                background,
                fit,
                protection_mode,
                pointer_policy,
                dry_run,
            } => {
                let fit_val = match fit {
                    Some(f) => Some(parse_serde_enum::<FitMode>("fit", &f)?),
                    None => None,
                };
                let prot_val = match protection_mode {
                    Some(p) => Some(parse_serde_enum::<ProtectionMode>("protection_mode", &p)?),
                    None => None,
                };
                let ptr_val = match pointer_policy {
                    Some(p) => Some(
                        PointerPolicy::parse(&p)
                            .map_err(|e| ApiError::new(ErrorCode::InvalidArguments, e))?,
                    ),
                    None => None,
                };
                let profile = ProfileOverride {
                    description,
                    background,
                    fit: fit_val,
                    protection_mode: prot_val,
                    pointer_policy: ptr_val,
                    ..Default::default()
                };
                let cfg = svc.upsert_profile(&name, profile, dry_run)?;
                if json_mode {
                    print_envelope(
                        &json!({ "dry_run": dry_run, "profile": name, "profiles": cfg.profiles }),
                    )?;
                } else {
                    println!(
                        "{} profile \"{name}\".",
                        if dry_run {
                            "[DRY-RUN] Would save"
                        } else {
                            "Saved"
                        }
                    );
                }
                Ok(())
            }
            ProfileAction::Apply {
                name,
                dry_run,
                reload,
            } => {
                let report = svc.apply_profile(&name, dry_run)?;
                finish_change(&ipc, report, dry_run, reload, json_mode).await
            }
            ProfileAction::Remove { name, dry_run } => {
                let cfg = svc.remove_profile(&name, dry_run)?;
                if json_mode {
                    print_envelope(&json!({
                        "dry_run": dry_run,
                        "removed": name,
                        "profiles": cfg.profiles
                    }))?;
                } else {
                    println!(
                        "{} profile \"{name}\".",
                        if dry_run {
                            "[DRY-RUN] Would remove"
                        } else {
                            "Removed"
                        }
                    );
                }
                Ok(())
            }
        },

        Commands::Config { action } => match action {
            ConfigAction::Validate { schema_only } => {
                let cfg = svc.validate_config(!schema_only)?;
                if json_mode {
                    print_envelope(&json!({
                        "valid": true,
                        "config_path": config_path.display().to_string(),
                        "schema_version": cfg.schema_version,
                        "checked_files": !schema_only
                    }))?;
                } else {
                    println!("Configuration valid: {}", config_path.display());
                    println!("  Schema version : {}", cfg.schema_version);
                    println!("  Primary        : {}", cfg.general.primary);
                    println!("  Poster outputs : {:?}", cfg.general.poster_outputs);
                    println!("  Protection     : {:?}", cfg.poster.protection_mode);
                    println!(
                        "  Pointer policy : {:?}",
                        cfg.general.effective_pointer_policy()
                    );
                    println!(
                        "  Triggers       : {} (policy: {:?}, grace: {} ms)",
                        cfg.triggers.processes.join(", "),
                        cfg.triggers.policy,
                        cfg.mirror.grace_ms
                    );
                }
                Ok(())
            }
            ConfigAction::Get => {
                let cfg = svc.get_config()?;
                if json_mode {
                    print_envelope(&cfg)?;
                } else {
                    println!("{}", toml::to_string_pretty(&cfg).unwrap_or_default());
                }
                Ok(())
            }
            ConfigAction::Schema => {
                let schema = config_json_schema();
                if json_mode {
                    print_envelope(&schema)?;
                } else {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&schema).unwrap_or_default()
                    );
                }
                Ok(())
            }
            ConfigAction::Diff { patch_json } => {
                let val: Value = serde_json::from_str(&patch_json).map_err(|e| {
                    ApiError::new(
                        ErrorCode::InvalidArguments,
                        format!("Invalid --patch-json: {e}"),
                    )
                })?;
                let patch = ConfigPatch::from_json_value(&val)?;
                let report = svc.preview_patch(&patch)?;
                if json_mode {
                    print_envelope(&report)?;
                } else {
                    print_diff_summary(&report, true);
                }
                Ok(())
            }
            ConfigAction::Apply {
                patch_json,
                dry_run,
                reload,
            } => {
                let val: Value = serde_json::from_str(&patch_json).map_err(|e| {
                    ApiError::new(
                        ErrorCode::InvalidArguments,
                        format!("Invalid --patch-json: {e}"),
                    )
                })?;
                let patch = ConfigPatch::from_json_value(&val)?;
                let report = svc.apply_patch(&patch, dry_run, false)?;
                finish_change(&ipc, report, dry_run, reload, json_mode).await
            }
            ConfigAction::Migrate { dry_run } => {
                let report = svc.migrate_config(dry_run)?;
                if json_mode {
                    print_envelope(&report)?;
                } else if report.already_current {
                    println!(
                        "Config {} is already at schema_version {}.",
                        report.config_path, report.to_version
                    );
                } else {
                    println!(
                        "{} migration v{} -> v{} ({})",
                        if dry_run { "[DRY-RUN]" } else { "Applied" },
                        report.from_version,
                        report.to_version,
                        report.config_path
                    );
                    if let Some(bak) = &report.backup_path {
                        println!("  Backup saved at: {bak}");
                    }
                }
                Ok(())
            }
            ConfigAction::Rollback { reload } => {
                let rollback = svc.rollback_config()?;
                let outcome = Reload::request(&ipc, reload).await;
                if !json_mode {
                    if rollback.changed {
                        println!("Restored previous configuration backup cleanly.");
                    } else {
                        println!("Nothing to roll back: the configuration already is the backup.");
                    }
                    if let Some(kept) = &rollback.kept {
                        println!("  Replaced configuration kept at: {}", kept.display());
                    }
                }
                outcome.report(
                    json!({
                        "rolled_back": rollback.changed,
                        "replaced_config_path": rollback.kept,
                        "config": rollback.config
                    }),
                    json_mode,
                )
            }
        },

        Commands::Preview(args) => {
            let cfg = svc.validate_config(true)?;
            let (w, h) = if let Some(size_str) = args.size {
                parse_size_arg(&size_str)?
            } else {
                detect_preview_resolution(&cfg).unwrap_or((1920, 1080))
            };
            render_preview_to_file(&cfg.poster, w, h, &args.output)
                .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))?;
            if json_mode {
                print_envelope(&json!({
                    "output": args.output.display().to_string(),
                    "width": w,
                    "height": h
                }))?;
            } else {
                println!(
                    "Poster preview generated: {} ({w}x{h})",
                    args.output.display()
                );
            }
            Ok(())
        }

        Commands::Session { action } => {
            let method = match action {
                SessionArg::Start => "session_start",
                SessionArg::End => "session_end",
            };
            call_daemon(&ipc, method, json!({})).await?;
            if json_mode {
                print_envelope(&json!({ "session": method }))?;
            } else {
                match action {
                    SessionArg::Start => println!("External session started (SessionStarted)."),
                    SessionArg::End => println!("External session ended (SessionEnded)."),
                }
            }
            Ok(())
        }

        Commands::Reload => {
            let warning = reload_warning(&call_daemon(&ipc, "reload", json!({})).await?);
            if json_mode {
                print_envelope(&json!({ "reloaded": true, "warning": warning }))?;
            } else {
                println!("Configuration and poster assets reloaded.");
                print_reload_warning(warning.as_deref());
            }
            Ok(())
        }

        Commands::Diagnose => {
            let probe = ipc.call("get_status", json!({})).await;
            let caps = if probe.is_ok() {
                session_capabilities(&ipc).await
            } else {
                runtime_capabilities()
            };
            let mut report = svc.diagnose(caps, default_ipc_endpoint(), probe.is_ok());
            // A daemon that hangs is not one that is stopped, and needs another remedy.
            if let Err(err) = probe {
                if err.code != ErrorCode::DaemonNotRunning {
                    if let Some(check) = report.checks.iter_mut().find(|c| c.name == "daemon_ipc") {
                        check.detail = match err.hint {
                            Some(hint) => format!("{}. {hint}", err.message),
                            None => err.message,
                        };
                    }
                }
            }
            if json_mode {
                print_envelope(&report)?;
            } else {
                println!("Perdeon Diagnostics (v{})", report.version);
                for check in &report.checks {
                    println!(
                        "  [{}] {}: {}",
                        if check.ok { "OK" } else { "WARN" },
                        check.name,
                        check.detail
                    );
                }
            }
            Ok(())
        }

        Commands::Events { count } => {
            let mut seen = 0usize;
            ipc.subscribe_events(|ev| {
                if let Ok(line) = serde_json::to_string(&ev) {
                    println!("{line}");
                }
                seen += 1;
                count == 0 || seen < count
            })
            .await
        }

        Commands::Mcp => {
            let ctx = McpContext::new(config_path, None);
            run_stdio_server(ctx)
                .await
                .map_err(|e| ApiError::new(ErrorCode::InternalError, format!("{e:#}")))
        }

        Commands::Settings => run_settings_command(Some(config_path), false),

        Commands::InstallUser { dry_run } => {
            let mut paths = UserInstallPaths::from_env()
                .map_err(|e| ApiError::new(ErrorCode::InternalError, format!("{e:#}")))?;
            if let Some(custom_cfg) = explicit_config {
                paths.config_file = custom_cfg;
            }
            let bin = std::env::current_exe()
                .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))?;
            let actions = install_user(&paths, &bin, dry_run)
                .map_err(|e| ApiError::new(ErrorCode::InternalError, format!("{e:#}")))?;
            if json_mode {
                print_envelope(&json!({ "dry_run": dry_run, "actions": actions }))?;
            } else {
                for line in actions {
                    println!("{line}");
                }
            }
            Ok(())
        }

        Commands::UninstallUser { dry_run } => {
            let mut paths = UserInstallPaths::from_env()
                .map_err(|e| ApiError::new(ErrorCode::InternalError, format!("{e:#}")))?;
            if let Some(custom_cfg) = explicit_config {
                paths.config_file = custom_cfg;
            }
            let mut actions = uninstall_user(&paths, dry_run)
                .map_err(|e| ApiError::new(ErrorCode::InternalError, format!("{e:#}")))?;
            if !dry_run && !crate::ipc::is_isolated_instance() {
                let may_stop = cfg!(windows) && !autostarts_other_program(&paths);
                actions.extend(retire_running_daemon(&ipc, may_stop).await);
            }
            if json_mode {
                print_envelope(&json!({ "dry_run": dry_run, "actions": actions }))?;
            } else {
                for line in actions {
                    println!("{line}");
                }
            }
            Ok(())
        }

        // 🥚 easter egg: backstage curtain reveal
        Commands::Sahne => {
            println!("╔══════════════════════════════════════╗");
            println!("║  ░░▒▒▓▓   P E R D E O N   ▓▓▒▒░░     ║");
            println!("║  Your displays, your rules.          ║");
            println!("║  Perde aralandı — ışıklar sahnede.   ║");
            println!("╚══════════════════════════════════════╝");
            Ok(())
        }
    }
}

/// Sends one command to the daemon.
///
/// The session bus name is a second way to a daemon that has no control socket (Perdeon 0.2.0). It is
/// tried only when nobody received the command on the socket, so no command runs twice, and never by
/// an isolated process, which would reach the installed daemon instead of its own.
async fn call_daemon(ipc: &IpcClient, method: &str, params: Value) -> Result<Value, ApiError> {
    let answer = ipc.call(method, params.clone()).await;
    #[cfg(target_os = "linux")]
    if matches!(&answer, Err(err) if err.code == ErrorCode::DaemonNotRunning)
        && !crate::ipc::is_isolated_instance()
    {
        if let Some(over_dbus) = crate::dbus::call_name_owner(method, &params).await {
            return over_dbus;
        }
    }
    answer
}

/// Deals with a daemon that no service manager controls: started by hand, or by the Windows login.
/// Returns a line for the user, also about a failure, because the files are already gone by now.
async fn retire_running_daemon(ipc: &IpcClient, may_stop: bool) -> Option<String> {
    // The Windows autostart entry starts the daemon directly, so nobody else can stop it.
    let answer = if may_stop {
        ipc.quit().await
    } else {
        ipc.call("get_status", json!({})).await.map(|_| ())
    };
    match answer {
        Ok(()) if may_stop => Some("STOP   perdeon daemon".to_string()),
        Ok(()) if cfg!(windows) => Some(format!(
            "KEEP   perdeon daemon ({}): the login entry starts a Perdeon from another place",
            ipc.endpoint()
        )),
        Ok(()) => Some(format!(
            "NOTE   A daemon started by hand is still running ({}); stop it with `perdeon quit`",
            ipc.endpoint()
        )),
        Err(err) if err.code == ErrorCode::DaemonNotRunning => None,
        Err(err) => Some(format!(
            "NOTE   {}. {}",
            err.message,
            err.hint.unwrap_or_default()
        )),
    }
}

/// Capabilities as the running daemon sees them: this shell may belong to another session. Without a
/// daemon they are probed from here.
async fn session_capabilities(ipc: &IpcClient) -> PlatformCapabilities {
    match ipc.call("get_capabilities", json!({})).await {
        Ok(caps) => serde_json::from_value(caps).unwrap_or_else(|_| runtime_capabilities()),
        Err(_) => runtime_capabilities(),
    }
}

/// Asks the daemon to quit and waits until it has gone, so that a new one can start.
async fn stop_daemon(ipc: &IpcClient) -> Result<(), ApiError> {
    let answer = ipc.quit().await;
    #[cfg(target_os = "linux")]
    if matches!(&answer, Err(err) if err.code == ErrorCode::DaemonNotRunning)
        && !crate::ipc::is_isolated_instance()
    {
        // As in `call_daemon`.
        if let Some(over_dbus) = crate::dbus::quit_name_owner().await {
            return over_dbus;
        }
    }
    answer
}

/// What the running daemon made of a config that was just written.
enum Reload {
    /// Not asked for, or no daemon is running: the next start reads the file.
    NotNeeded,
    /// The daemon uses the new config. The text says what kept the screens from following it.
    Done(Option<String>),
    Failed(ApiError),
}

impl Reload {
    async fn request(ipc: &IpcClient, wanted: bool) -> Self {
        if !wanted {
            return Self::NotNeeded;
        }
        match call_daemon(ipc, "reload", json!({})).await {
            Ok(answer) => Self::Done(reload_warning(&answer)),
            Err(err) if err.code == ErrorCode::DaemonNotRunning => Self::NotNeeded,
            Err(err) => Self::Failed(err),
        }
    }

    /// Ends a command that has written the config. `answer` is its JSON answer without the fields
    /// about the reload. A failed reload fails the command: the change may not be in effect.
    fn report(self, mut answer: Value, json_mode: bool) -> Result<(), ApiError> {
        let (error, warning) = match &self {
            Self::Failed(err) => (Some(&err.message), None),
            Self::Done(warning) => (None, warning.as_ref()),
            Self::NotNeeded => (None, None),
        };
        answer["daemon_reloaded"] = json!(matches!(self, Self::Done(_)));
        answer["reload_error"] = json!(error);
        answer["reload_warning"] = json!(warning);
        match self {
            Self::Failed(mut err) => {
                err.message = format!(
                    "The change is saved, but the running daemon did not confirm it: {}",
                    err.message
                );
                // A daemon that refused the config says so itself. Without its word nobody knows.
                err.hint.get_or_insert_with(|| {
                    "`perdeon status` shows what is in effect. Run `perdeon reload` to try again, or undo the change with `perdeon config rollback`".into()
                });
                if json_mode {
                    exit_with_failure(err, Some(answer));
                }
                Err(err)
            }
            _ if json_mode => print_envelope(&answer),
            Self::Done(warning) => {
                println!("Running daemon reloaded.");
                print_reload_warning(warning.as_deref());
                Ok(())
            }
            Self::NotNeeded => Ok(()),
        }
    }
}

fn reload_warning(answer: &Value) -> Option<String> {
    answer["warning"].as_str().map(str::to_owned)
}

fn print_reload_warning(warning: Option<&str>) {
    if let Some(warning) = warning {
        println!("Warning: the new settings are in effect, but the screens could not follow them: {warning}");
    }
}

/// Reports a config change and lets the running daemon take it over.
async fn finish_change(
    ipc: &IpcClient,
    report: ConfigPreviewReport,
    dry_run: bool,
    reload: bool,
    json_mode: bool,
) -> Result<(), ApiError> {
    let outcome = Reload::request(ipc, reload && !dry_run).await;
    if !json_mode {
        print_diff_summary(&report, dry_run);
    }
    outcome.report(json!({ "dry_run": dry_run, "report": report }), json_mode)
}

fn print_envelope<T: serde::Serialize>(data: &T) -> Result<(), ApiError> {
    let env = ApiEnvelope::ok(data);
    let out = serde_json::to_string_pretty(&env)
        .map_err(|e| ApiError::new(ErrorCode::InternalError, e.to_string()))?;
    println!("{out}");
    Ok(())
}

fn print_diff_summary(report: &ConfigPreviewReport, dry_run: bool) {
    let changes = &report.changes;
    if changes.is_empty() {
        println!("No configuration changes.");
    } else {
        println!(
            "{} {} change(s):",
            if dry_run {
                "[DRY-RUN] Planned"
            } else {
                "Applied"
            },
            changes.len()
        );
    }
    for c in changes {
        println!("  {}: {} -> {}", c.key, c.before, c.after);
    }
    for warning in &report.file_warnings {
        println!("  Warning: {warning}");
    }
}

fn parse_outputs_arg(raw: &str) -> Result<PosterOutputsSpec, ApiError> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("auto") {
        return Ok(PosterOutputsSpec::Auto);
    }
    let list: Vec<String> = trimmed
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if list.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidArguments,
            "poster outputs cannot be empty; use \"auto\" or comma-separated connector names",
        ));
    }
    Ok(PosterOutputsSpec::Outputs(list))
}

fn parse_serde_enum<T: serde::de::DeserializeOwned>(field: &str, raw: &str) -> Result<T, ApiError> {
    serde_json::from_value(Value::String(raw.trim().to_ascii_lowercase())).map_err(|e| {
        ApiError::new(
            ErrorCode::InvalidArguments,
            format!("Invalid value \"{raw}\" for {field}: {e}"),
        )
    })
}

fn init_logging(level: &str) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(format!("perdeon={level},warn")));
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

fn parse_size_arg(raw: &str) -> Result<(u32, u32), ApiError> {
    let (w_str, h_str) = raw
        .trim()
        .split_once('x')
        .or_else(|| raw.trim().split_once('X'))
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::InvalidArguments,
                "--size must be <W>x<H> (e.g. 3840x2160)",
            )
        })?;
    let w: u32 = w_str
        .trim()
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::InvalidArguments, "Invalid preview width"))?;
    let h: u32 = h_str
        .trim()
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::InvalidArguments, "Invalid preview height"))?;
    if w == 0 || h == 0 {
        return Err(ApiError::new(
            ErrorCode::InvalidArguments,
            "Preview dimensions cannot be 0",
        ));
    }
    Ok((w, h))
}

fn detect_preview_resolution(cfg: &Config) -> Option<(u32, u32)> {
    let topo = query_monitors_platform().ok()?;
    let roles = resolve_roles(&topo, cfg).ok()?;
    let target = roles.poster_outputs.first().unwrap_or(&roles.primary);
    target
        .geometry
        .map(|g| (u32::from(g.width), u32::from(g.height)))
        .or_else(|| {
            target
                .preferred_mode
                .as_ref()
                .map(|m| (u32::from(m.width), u32::from(m.height)))
        })
}

fn print_status_table(r: &StatusReport) {
    println!("Perdeon v{}", r.version);
    println!(
        "  Mode           : {} ({})",
        r.mode,
        if r.auto { "auto" } else { "manual" }
    );
    let triggers_str = if r.active_triggers.is_empty() {
        "-".to_string()
    } else {
        r.active_triggers.join(", ")
    };
    println!(
        "  Triggers       : {} (external: {}, policy: {:?})",
        triggers_str, r.external_session, r.automation_policy
    );
    if let Some(ms) = r.grace_remaining_ms {
        println!("  Grace timer    : {ms} ms remaining");
    }
    if r.pending_mirror_confirmation {
        println!("  Pending confirm: mirror trigger awaiting confirmation");
    }
    if let Some(p) = &r.primary {
        println!(
            "  Primary        : {} [{}]",
            p.name,
            p.mode.as_deref().unwrap_or("off")
        );
    }
    if r.poster_outputs.is_empty() {
        println!("  Poster outputs : (none connected)");
    } else {
        for o in &r.poster_outputs {
            let geom = o
                .geometry
                .map(|g| g.to_string())
                .unwrap_or_else(|| "off".to_string());
            println!(
                "  Poster output  : {} [{} | {}]",
                o.name,
                o.mode.as_deref().unwrap_or("off"),
                geom
            );
        }
    }
    if !r.missing_poster_outputs.is_empty() {
        println!("  Missing outputs: {}", r.missing_poster_outputs.join(", "));
    }
    if let Some(problem) = &r.poster_error {
        println!("  Problem        : {problem}");
    }
    if r.review_primary {
        println!("  Check screens  : Layout changed without a system primary. Confirm outputs before sharing.");
    }
    if let Some(problem) = r.video_problem {
        println!("  Video          : {problem:?}");
    } else if r.video_ended {
        println!("  Video          : Finished");
    }
    println!("  Protection     : {:?}", r.protection_mode);
    println!(
        "  Pointer jail   : {} (backend: {}, policy: {:?}, barriers: {})",
        if r.jail.active {
            "active"
        } else if r.jail.configured {
            "idle"
        } else {
            "disabled"
        },
        r.jail.backend,
        r.jail.policy,
        r.jail.barriers
    );
    // The daemon also runs without these files, so a wrong path has to be visible somewhere.
    let missing = |file: &str| match check_picture(&expand_tilde(file)) {
        Ok(()) => "",
        Err(err) if err.kind() == std::io::ErrorKind::TimedOut => " (file does not answer)",
        Err(_) => " (file not found)",
    };
    let background = &r.poster_files.background;
    if background.is_empty() {
        println!("  Background     : (solid color)");
    } else {
        println!("  Background     : {background}{}", missing(background));
    }
    if let Some(logo) = &r.poster_files.logo {
        println!("  Logo           : {logo}{}", missing(logo));
    }
    println!(
        "  Snapshot       : {}",
        if r.has_snapshot { "present" } else { "none" }
    );
}

fn print_monitors_table(topo: &ScreenTopology) {
    println!(
        "Virtual screen: {}x{} (bounds: {}x{} .. {}x{})\n",
        topo.screen_width,
        topo.screen_height,
        topo.min_width,
        topo.min_height,
        topo.max_width,
        topo.max_height
    );
    println!(
        "{:<12} {:<10} {:<10} {:<18} {:<18} {:<18}",
        "OUTPUT", "STATE", "PRIMARY", "CURRENT MODE", "GEOMETRY", "PREFERRED"
    );
    println!("{}", "-".repeat(88));
    for o in &topo.outputs {
        let status = if o.connected {
            "connected"
        } else {
            "disconnected"
        };
        let primary = if o.is_primary { "yes" } else { "-" };
        let current = o
            .current_mode
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| "-".to_string());
        let geom = o
            .geometry
            .map(|g| g.to_string())
            .unwrap_or_else(|| "-".to_string());
        let pref = o
            .preferred_mode
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| "-".to_string());
        println!(
            "{:<12} {:<10} {:<10} {:<18} {:<18} {:<18}",
            o.name, status, primary, current, geom, pref
        );
    }
}
