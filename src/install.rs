use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const SERVICE_TEMPLATE: &str = include_str!("../contrib/perdeon.service");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const DESKTOP_TEMPLATE: &str = include_str!("../contrib/perdeon.desktop");
pub(crate) const EXAMPLE_CONFIG: &str = include_str!("../contrib/config.example.toml");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const ICON_PNG: &[u8] = include_bytes!("../contrib/ekran-modu-simgesi.png");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const APPLET_METADATA: &str =
    include_str!("../contrib/cinnamon-applet/perdeon-ekran-modu@perdeon/metadata.json");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const APPLET_JS: &str =
    include_str!("../contrib/cinnamon-applet/perdeon-ekran-modu@perdeon/applet.js");

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const SERVICE_UNIT: &str = "perdeon.service";

pub const APPLET_UUID: &str = "perdeon-ekran-modu@perdeon";

#[derive(Debug, Clone)]
pub struct UserInstallPaths {
    pub home: PathBuf,
    pub stable_bin: PathBuf,
    pub systemd_unit: PathBuf,
    pub desktop_entry: PathBuf,
    pub config_file: PathBuf,
    pub icon_file: PathBuf,
    pub cinnamon_applets_dir: PathBuf,
    pub applet_dir: PathBuf,
}

impl UserInstallPaths {
    pub fn from_env() -> Result<Self> {
        #[cfg(target_os = "windows")]
        {
            let home = std::env::var_os("USERPROFILE")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .context("USERPROFILE environment variable is not set")?;
            let appdata = std::env::var_os("APPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Roaming"));
            let local_appdata = std::env::var_os("LOCALAPPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Local"));
            let stable_bin = local_appdata
                .join("Perdeon")
                .join("bin")
                .join("perdeon.exe");
            let config_file = appdata.join("Perdeon").join("config.toml");
            Ok(Self {
                home: home.clone(),
                stable_bin,
                systemd_unit: local_appdata.join("Perdeon").join("autostart-hkcu-run.txt"),
                desktop_entry: appdata
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
                    .join("Perdeon.url"),
                config_file,
                icon_file: local_appdata.join("Perdeon").join("perdeon.png"),
                cinnamon_applets_dir: local_appdata.join("Perdeon").join("unused-applets"),
                applet_dir: local_appdata.join("Perdeon").join("unused-applet"),
            })
        }

        #[cfg(target_os = "macos")]
        {
            let home = std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .context("HOME environment variable is not set")?;
            let app_support = home
                .join("Library")
                .join("Application Support")
                .join("Perdeon");
            Ok(Self {
                home: home.clone(),
                stable_bin: home.join(".local").join("bin").join("perdeon"),
                systemd_unit: home
                    .join("Library")
                    .join("LaunchAgents")
                    .join("io.perdeon.agent.plist"),
                desktop_entry: app_support.join("Perdeon.desktop.unused"),
                config_file: app_support.join("config.toml"),
                icon_file: app_support.join("perdeon.png"),
                cinnamon_applets_dir: app_support.join("unused-applets"),
                applet_dir: app_support.join("unused-applet"),
            })
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let home = std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .context("HOME ortam değişkeni tanımlı değil")?;
            let config_root = std::env::var_os("XDG_CONFIG_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".config"));
            let data_root = std::env::var_os("XDG_DATA_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".local").join("share"));

            let cinnamon_applets_dir = data_root.join("cinnamon").join("applets");
            let stable_bin = home.join(".local").join("bin").join("perdeon");
            Ok(Self {
                home,
                stable_bin,
                systemd_unit: config_root
                    .join("systemd")
                    .join("user")
                    .join("perdeon.service"),
                desktop_entry: data_root.join("applications").join("perdeon.desktop"),
                config_file: config_root.join("perdeon").join("config.toml"),
                icon_file: data_root
                    .join("icons")
                    .join("hicolor")
                    .join("128x128")
                    .join("apps")
                    .join("perdeon.png"),
                applet_dir: cinnamon_applets_dir.join(APPLET_UUID),
                cinnamon_applets_dir,
            })
        }
    }

    pub fn for_home(home: &Path) -> Self {
        let config_root = home.join(".config");
        let data_root = home.join(".local").join("share");
        let cinnamon_applets_dir = data_root.join("cinnamon").join("applets");
        Self {
            home: home.to_path_buf(),
            stable_bin: home.join(".local").join("bin").join("perdeon"),
            systemd_unit: config_root
                .join("systemd")
                .join("user")
                .join("perdeon.service"),
            desktop_entry: data_root.join("applications").join("perdeon.desktop"),
            config_file: config_root.join("perdeon").join("config.toml"),
            icon_file: data_root
                .join("icons")
                .join("hicolor")
                .join("128x128")
                .join("apps")
                .join("perdeon.png"),
            applet_dir: cinnamon_applets_dir.join(APPLET_UUID),
            cinnamon_applets_dir,
        }
    }
}

/// Detects whether `binary_path` lives inside a temporary or build directory (such as `target/`,
/// OS temp dir, `/tmp/`, or `/var/tmp/`) that should NOT be hardcoded into autostart entries.
pub fn is_ephemeral_binary_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    let temp = std::env::temp_dir();
    (!temp.as_os_str().is_empty() && path.starts_with(&temp))
        || s.starts_with("/tmp/")
        || s.starts_with("/var/tmp/")
        || s.contains("/target/debug/")
        || s.contains("/target/release/")
        || s.contains("\\target\\debug\\")
        || s.contains("\\target\\release\\")
}

#[cfg(target_os = "macos")]
fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Escapes an executable path safely for systemd `ExecStart=` and Freedesktop `.desktop` `Exec=`.
pub fn format_exec_path(path: &Path) -> String {
    let raw = path.display().to_string();
    if raw.contains([' ', '\t', '"', '\\', '$', '`']) {
        let escaped = raw
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$")
            .replace('`', "\\`");
        format!("\"{escaped}\"")
    } else {
        raw
    }
}

/// Kullanıcı düzeyinde kurulum (idempotent; `--dry-run` destekli; var olan `config.toml` üzerine yazmaz).
/// If invoked from an ephemeral build/temp path (`target/release/perdeon`, `/tmp/...`), copies the
/// binary into `paths.stable_bin` (`~/.local/bin/perdeon`) so systemd & desktop entries stay valid!
pub fn install_user(
    paths: &UserInstallPaths,
    binary_path: &Path,
    dry_run: bool,
) -> Result<Vec<String>> {
    refuse_from_isolated_instance(dry_run)?;
    let mut actions = Vec::new();

    let effective_bin = if is_ephemeral_binary_path(binary_path) && binary_path.is_file() {
        let bytes = fs::read(binary_path)
            .with_context(|| format!("Geçici ikili dosya okunamadı ({})", binary_path.display()))?;
        let action = write_executable_atomic_if_changed(
            &paths.stable_bin,
            &bytes,
            dry_run,
            "kalıcı kullanıcı ikili dosyası (geçici derleme yolundan kopyalandı)",
        )?;
        actions.push(action);
        paths.stable_bin.clone()
    } else {
        binary_path.to_path_buf()
    };

    #[cfg(target_os = "windows")]
    {
        if dry_run {
            actions.push(format!(
                "[DRY-RUN] REG  HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\Perdeon -> {}",
                effective_bin.display()
            ));
        } else {
            perdeon_native::win32::install_user_autostart(
                &effective_bin.display().to_string(),
                Some(&paths.config_file.display().to_string()),
            )
            .map_err(|e| anyhow::anyhow!(e))?;
            actions.push(format!(
                "REG    HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\Perdeon -> {}",
                effective_bin.display()
            ));
        }

        if paths.config_file.exists() {
            actions.push(format!(
                "KEEP   {} (existing user configuration preserved)",
                paths.config_file.display()
            ));
        } else {
            actions.push(write_if_changed(
                &paths.config_file,
                EXAMPLE_CONFIG.as_bytes(),
                dry_run,
                "example configuration",
            )?);
        }
        Ok(actions)
    }

    #[cfg(target_os = "macos")]
    {
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
  <key>Label</key><string>io.perdeon.agent</string>\n\
  <key>ProgramArguments</key>\n\
  <array>\n\
    <string>{}</string>\n\
    <string>daemon</string>\n\
    <string>--config</string>\n\
    <string>{}</string>\n\
  </array>\n\
  <key>RunAtLoad</key><true/>\n\
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>\n\
  <key>ProcessType</key><string>Interactive</string>\n\
</dict>\n\
</plist>\n",
            xml_escape(&effective_bin.display().to_string()),
            xml_escape(&paths.config_file.display().to_string())
        );
        actions.push(write_if_changed(
            &paths.systemd_unit,
            plist.as_bytes(),
            dry_run,
            "macOS LaunchAgent plist",
        )?);
        if paths.config_file.exists() {
            actions.push(format!(
                "KEEP   {} (existing user configuration preserved)",
                paths.config_file.display()
            ));
        } else {
            actions.push(write_if_changed(
                &paths.config_file,
                EXAMPLE_CONFIG.as_bytes(),
                dry_run,
                "example configuration",
            )?);
        }
        Ok(actions)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let exec_path = format_exec_path(&effective_bin);
        let unit_content = SERVICE_TEMPLATE.replace("@PERDEON_BIN@", &exec_path);
        let desktop_content = DESKTOP_TEMPLATE.replace("@PERDEON_BIN@", &exec_path);

        actions.push(write_if_changed(
            &paths.systemd_unit,
            unit_content.as_bytes(),
            dry_run,
            "systemd kullanıcı birimi",
        )?);

        actions.push(write_if_changed(
            &paths.desktop_entry,
            desktop_content.as_bytes(),
            dry_run,
            "uygulama menüsü başlatıcısı",
        )?);

        if paths.config_file.exists() {
            actions.push(format!(
                "ATLA   {} (var olan kullanıcı yapılandırması korundu)",
                paths.config_file.display()
            ));
        } else {
            actions.push(write_if_changed(
                &paths.config_file,
                EXAMPLE_CONFIG.as_bytes(),
                dry_run,
                "örnek yapılandırma",
            )?);
        }

        actions.push(write_if_changed(
            &paths.icon_file,
            ICON_PNG,
            dry_run,
            "uygulama simgesi",
        )?);

        let has_cinnamon = paths.cinnamon_applets_dir.exists()
            || which_in_path("cinnamon")
            || std::env::var("XDG_CURRENT_DESKTOP")
                .is_ok_and(|d| d.to_ascii_lowercase().contains("cinnamon"));

        if has_cinnamon {
            actions.push(write_if_changed(
                &paths.applet_dir.join("metadata.json"),
                APPLET_METADATA.as_bytes(),
                dry_run,
                "Cinnamon applet metadata",
            )?);
            actions.push(write_if_changed(
                &paths.applet_dir.join("applet.js"),
                APPLET_JS.as_bytes(),
                dry_run,
                "Cinnamon applet kodu",
            )?);
            actions.push(write_if_changed(
                &paths.applet_dir.join("icon.png"),
                ICON_PNG,
                dry_run,
                "Cinnamon applet simgesi",
            )?);
        } else {
            actions.push(format!(
                "ATLA   {} (Cinnamon algılanmadı; elle kurmak için contrib/cinnamon-applet dizinini kullanın)",
                paths.applet_dir.display()
            ));
        }

        Ok(actions)
    }
}

#[cfg(not(target_os = "windows"))]
fn is_same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Runs a service manager command and returns its standard output, or its complaint as an error.
#[cfg(not(target_os = "windows"))]
fn run_service_manager(program: &str, args: &[&str]) -> Result<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("{program} could not be started"))?;
    if !out.status.success() {
        anyhow::bail!(
            "`{program} {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The installed program belongs to the user's own Perdeon. An isolated instance must neither
/// replace nor remove it, nor stop its daemon.
fn refuse_from_isolated_instance(dry_run: bool) -> Result<()> {
    if !dry_run && crate::ipc::is_isolated_instance() {
        anyhow::bail!(
            "PERDEON_STATE_DIR or PERDEON_IPC_ENDPOINT is set, so this instance must not change the installed Perdeon. Unset them to install or uninstall it; nothing was changed"
        );
    }
    Ok(())
}

/// Whether the login entry of this user starts a Perdeon from another place, for example the one a
/// setup program installed. Its daemon and its entry are not ours to stop or remove.
pub fn autostarts_other_program(paths: &UserInstallPaths) -> bool {
    #[cfg(target_os = "windows")]
    {
        run_entry().is_some_and(|command| !starts_this_installation(&command, paths))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = paths;
        false
    }
}

/// The command in `HKCU\...\Run\Perdeon`, as `reg.exe` prints it.
#[cfg(target_os = "windows")]
fn run_entry() -> Option<String> {
    let out = crate::service::quiet_command("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "Perdeon",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (_, command) = text.split_once("REG_SZ")?;
    Some(command.trim().to_string())
}

#[cfg(target_os = "windows")]
pub fn has_login_entry() -> bool {
    run_entry().is_some()
}

#[cfg(target_os = "windows")]
fn starts_this_installation(command: &str, paths: &UserInstallPaths) -> bool {
    std::env::current_exe()
        .iter()
        .chain([&paths.stable_bin])
        .any(|program| run_entry_starts(command, &program.display().to_string()))
}

/// Whether the `Run` command starts `program`, or the other one of `perdeon.exe` and `perdeonw.exe`
/// next to it. `reg.exe` prints letters outside ASCII in the console's code page, so the part of the
/// path with such letters is not compared.
#[cfg(any(target_os = "windows", test))]
fn run_entry_starts(command: &str, program: &str) -> bool {
    let started = match command.trim_start().strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default(),
        None => command.split_whitespace().next().unwrap_or_default(),
    };
    let normal = |path: &str| {
        path.to_ascii_lowercase()
            .replace("perdeonw.exe", "perdeon.exe")
    };
    let (started, program) = (normal(started), normal(program));
    let mut parts = program.split(|c: char| !c.is_ascii());
    let start = parts.next().unwrap_or_default();
    match parts.next_back() {
        None => started == program,
        Some(end) => {
            started.len() >= start.len() + end.len()
                && started.starts_with(start)
                && started.ends_with(end)
        }
    }
}

/// Stops and disables the user unit, and returns whether systemd had it loaded from `unit`. A
/// `perdeon.service` from another place (another HOME, a distribution package) is left alone.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn retire_systemd_unit(unit: &Path, dry_run: bool, actions: &mut Vec<String>) -> Result<bool> {
    let is_ours = run_service_manager(
        "systemctl",
        &["--user", "show", "--property=FragmentPath", SERVICE_UNIT],
    )
    .is_ok_and(|out| {
        out.trim()
            .strip_prefix("FragmentPath=")
            .is_some_and(|path| is_same_file(Path::new(path), unit))
    });
    if is_ours {
        if dry_run {
            actions.push(format!(
                "[DRY-RUN] DURDUR {SERVICE_UNIT} (systemctl --user disable --now)"
            ));
        } else {
            run_service_manager("systemctl", &["--user", "disable", "--now", SERVICE_UNIT])?;
            actions.push(format!(
                "DURDUR {SERVICE_UNIT} (durduruldu ve devre dışı bırakıldı)"
            ));
        }
        return Ok(true);
    }

    // Without a reachable systemd nobody else would remove the link that enables the unit.
    let link = unit
        .with_file_name("graphical-session.target.wants")
        .join(SERVICE_UNIT);
    if link.symlink_metadata().is_ok() {
        if dry_run {
            actions.push(format!(
                "[DRY-RUN] SİL {} (otomatik başlatma)",
                link.display()
            ));
        } else {
            fs::remove_file(&link)
                .with_context(|| format!("Dosya silinemedi: {}", link.display()))?;
            actions.push(format!("SİL    {} (otomatik başlatma)", link.display()));
        }
    }
    Ok(false)
}

/// Stops the LaunchAgent loaded from `plist`; an agent loaded from another place is left alone.
#[cfg(target_os = "macos")]
fn retire_launch_agent(
    home: &Path,
    plist: &Path,
    dry_run: bool,
    actions: &mut Vec<String>,
) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let uid = fs::metadata(home)
        .with_context(|| format!("Cannot read {}", home.display()))?
        .uid();
    let target = format!("gui/{uid}/io.perdeon.agent");
    let is_ours = run_service_manager("launchctl", &["print", &target]).is_ok_and(|out| {
        out.lines()
            .filter_map(|line| line.trim().strip_prefix("path = "))
            .any(|path| is_same_file(Path::new(path), plist))
    });
    if !is_ours {
        return Ok(());
    }
    if dry_run {
        actions.push(format!("[DRY-RUN] STOP {target} (launchctl bootout)"));
        return Ok(());
    }
    let stopped = run_service_manager("launchctl", &["bootout", &target]);
    // bootout can report "Operation now in progress" while the daemon puts the layout back.
    if stopped.is_err() && run_service_manager("launchctl", &["print", &target]).is_ok() {
        std::thread::sleep(std::time::Duration::from_secs(5));
        if run_service_manager("launchctl", &["print", &target]).is_ok() {
            stopped?;
        }
    }
    actions.push(format!("STOP   {target} (stopped and unloaded)"));
    Ok(())
}

/// Kullanıcı düzeyinde kurulumu geri alır (idempotent; `--dry-run` destekli; kullanıcı `config.toml`'a dokunmaz).
pub fn uninstall_user(paths: &UserInstallPaths, dry_run: bool) -> Result<Vec<String>> {
    refuse_from_isolated_instance(dry_run)?;
    #[cfg(target_os = "windows")]
    {
        let mut actions = Vec::new();
        if autostarts_other_program(paths) {
            actions.push(
                "KEEP   HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\Perdeon (starts a Perdeon from another place)"
                    .to_string(),
            );
        } else if dry_run {
            actions.push(
                "[DRY-RUN] DEL  HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\Perdeon"
                    .to_string(),
            );
        } else {
            perdeon_native::win32::uninstall_user_autostart().map_err(|e| anyhow::anyhow!(e))?;
            actions.push(
                "DEL    HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\Perdeon"
                    .to_string(),
            );
        }
        if paths.config_file.exists() {
            actions.push(format!(
                "KEEP   {} (user configuration preserved)",
                paths.config_file.display()
            ));
        }
        if paths.stable_bin.is_file() {
            actions.push(format!(
                "KEEP   {} (program file, delete it by hand if you no longer need it)",
                paths.stable_bin.display()
            ));
        }
        Ok(actions)
    }

    #[cfg(target_os = "macos")]
    {
        let mut actions = Vec::new();
        retire_launch_agent(&paths.home, &paths.systemd_unit, dry_run, &mut actions)?;
        actions.push(remove_file_if_exists(
            &paths.systemd_unit,
            dry_run,
            "macOS LaunchAgent plist",
        )?);
        if paths.config_file.exists() {
            actions.push(format!(
                "KEEP   {} (user configuration preserved)",
                paths.config_file.display()
            ));
        }
        if paths.stable_bin.is_file() {
            actions.push(format!(
                "KEEP   {} (program file, delete it by hand if you no longer need it)",
                paths.stable_bin.display()
            ));
        }
        Ok(actions)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let mut actions = Vec::new();
        let was_loaded = retire_systemd_unit(&paths.systemd_unit, dry_run, &mut actions)?;
        actions.extend([
            remove_file_if_exists(&paths.systemd_unit, dry_run, "systemd kullanıcı birimi")?,
            remove_file_if_exists(&paths.desktop_entry, dry_run, "uygulama menüsü başlatıcısı")?,
            remove_file_if_exists(&paths.icon_file, dry_run, "uygulama simgesi")?,
            remove_dir_if_exists(&paths.applet_dir, dry_run, "Cinnamon appleti")?,
        ]);
        if was_loaded && !dry_run {
            // Only tidies up: systemd forgets the unit at the next login anyway.
            let _ = run_service_manager("systemctl", &["--user", "daemon-reload"]);
        }

        if paths.config_file.exists() {
            actions.push(format!(
                "KORU   {} (kullanıcı yapılandırması silinmedi; gerekirse elle kaldırın)",
                paths.config_file.display()
            ));
        }
        if paths.stable_bin.is_file() {
            actions.push(format!(
                "KORU   {} (program dosyası silinmedi; gerekirse elle kaldırın)",
                paths.stable_bin.display()
            ));
        }

        Ok(actions)
    }
}

/// Writes an executable atomically via sibling temp file + `chmod 0755` + `rename` so upgrading
/// while `perdeon daemon` is already running NEVER fails with Linux `ETXTBSY` (Text file busy).
fn write_executable_atomic_if_changed(
    path: &Path,
    content: &[u8],
    dry_run: bool,
    label: &str,
) -> Result<String> {
    if let Ok(existing) = fs::read(path) {
        if existing == content {
            return Ok(format!("GÜNCEL {} ({label})", path.display()));
        }
    }
    if dry_run {
        return Ok(format!(
            "[DRY-RUN] YAZ {} ({label}, {} bayt)",
            path.display(),
            content.len()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Dizin oluşturulamadı: {}", parent.display()))?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("perdeon"),
        std::process::id()
    ));
    fs::write(&tmp, content)
        .with_context(|| format!("Geçici ikili yazılamadı: {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
    }
    crate::state::rename_atomic_with_retry(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        anyhow::anyhow!(
            "İkili dosya atomik olarak güncellenemedi ({}): {err}",
            path.display()
        )
    })?;
    Ok(format!("YAZ    {} ({label})", path.display()))
}

fn write_if_changed(path: &Path, content: &[u8], dry_run: bool, label: &str) -> Result<String> {
    if let Ok(existing) = fs::read(path) {
        if existing == content {
            return Ok(format!("GÜNCEL {} ({label})", path.display()));
        }
    }
    if dry_run {
        return Ok(format!(
            "[DRY-RUN] YAZ {} ({label}, {} bayt)",
            path.display(),
            content.len()
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Dizin oluşturulamadı: {}", parent.display()))?;
    }
    fs::write(path, content).with_context(|| format!("Dosya yazılamadı: {}", path.display()))?;
    Ok(format!("YAZ    {} ({label})", path.display()))
}

#[cfg(not(target_os = "windows"))]
fn remove_file_if_exists(path: &Path, dry_run: bool, label: &str) -> Result<String> {
    if !path.exists() {
        return Ok(format!("YOK    {} ({label})", path.display()));
    }
    if dry_run {
        return Ok(format!("[DRY-RUN] SİL {} ({label})", path.display()));
    }
    fs::remove_file(path).with_context(|| format!("Dosya silinemedi: {}", path.display()))?;
    Ok(format!("SİL    {} ({label})", path.display()))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn remove_dir_if_exists(path: &Path, dry_run: bool, label: &str) -> Result<String> {
    if !path.exists() {
        return Ok(format!("YOK    {} ({label})", path.display()));
    }
    if dry_run {
        return Ok(format!("[DRY-RUN] SİL {} ({label})", path.display()));
    }
    fs::remove_dir_all(path).with_context(|| format!("Dizin silinemedi: {}", path.display()))?;
    Ok(format!("SİL    {} ({label})", path.display()))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn which_in_path(binary: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(binary).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_entry_is_ours_only_if_it_starts_this_program() {
        let ours = r"C:\Users\Tester\AppData\Local\Perdeon\bin\perdeon.exe";
        let entry = |program: &str| {
            perdeon_native::format_windows_run_command(program, Some(r"C:\cfg\config.toml"))
        };
        assert!(run_entry_starts(&entry(ours), ours));
        // Setup registers the variant without a console, and Windows ignores the case.
        let windowed = r"c:\users\tester\appdata\local\perdeon\bin\PerdeonW.exe";
        assert!(run_entry_starts(&entry(windowed), ours));
        assert!(run_entry_starts(ours, ours), "without quotes");

        for other in [
            r"C:\Program Files\Perdeon\perdeonw.exe",
            r"D:\Users\Tester\AppData\Local\Perdeon\bin\perdeon.exe",
            "",
        ] {
            assert!(!run_entry_starts(&entry(other), ours), "{other}");
        }

        // The same path in a console code page, as `reg.exe` prints it.
        let accented = r"C:\Users\Çağla\Perdeon\perdeon.exe";
        let shown = "\"C:\\Users\\\u{fffd}a\u{fffd}la\\Perdeon\\perdeonw.exe\" daemon";
        assert!(run_entry_starts(shown, accented));
        assert!(run_entry_starts(&entry(accented), accented));
        assert!(!run_entry_starts(&entry(ours), accented));
    }
}
