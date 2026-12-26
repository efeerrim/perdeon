use std::fs;
use std::path::Path;

use perdeon::config::{
    expand_tilde, parse_hex_color, parse_logo_width, parse_restore_mode, Config, FitMode,
    LogoPosition, LogoWidth, Placement, PosterOutputsSpec, RestoreMode, WindowMode,
};
use perdeon::install::{install_user, uninstall_user, UserInstallPaths};
use tempfile::TempDir;

/// Renders a path as a quoted TOML string (Windows separators are escape characters in TOML).
fn toml_path(path: &Path) -> String {
    toml::Value::from(path.display().to_string()).to_string()
}

#[test]
fn parses_exact_spec_example_toml() {
    let toml_src = r##"
[general]
primary = "auto"
poster_outputs = "auto"
pointer_jail = true
listen_randr = true
poll_ms = 500

[poster]
background = "~/Resimler/arkaplan.jpg"
logo = "~/Resimler/logo.png"
logo_width = "24%"
logo_position = "center"
fit = "zoom"
background_color = "#101014"

[mirror]
restore_mode = "snapshot"
max_refresh = 30
placement = "right_of_primary"
grace_ms = 2000

[triggers]
processes = ["xfreerdp3", "xfreerdp", "remmina", "wlfreerdp"]
poll_ms = 500
session_timeout_min = 0

[ui]
tray = false
notify = false
"##;
    let cfg = Config::parse_str(toml_src).expect("spec example TOML must parse");
    assert_eq!(cfg.general.primary, "auto");
    assert_eq!(cfg.general.poster_outputs, PosterOutputsSpec::Auto);
    assert!(cfg.general.pointer_jail);
    assert_eq!(cfg.poster.logo_width, LogoWidth::Percent(24.0));
    assert_eq!(cfg.poster.logo_position, LogoPosition::Center);
    assert_eq!(cfg.poster.fit, FitMode::Zoom);
    assert_eq!(cfg.poster.window_mode, WindowMode::EwmhBelow);
    assert_eq!(cfg.poster.background_color.rgba(), [0x10, 0x10, 0x14, 0xff]);
    assert_eq!(cfg.mirror.restore_mode, RestoreMode::Snapshot);
    assert_eq!(cfg.mirror.placement, Placement::RightOfPrimary);
    assert_eq!(cfg.mirror.grace_ms, 2000);
    assert_eq!(cfg.triggers.processes.len(), 4);
}

#[test]
fn contrib_example_config_is_valid_schema() {
    let example = include_str!("../contrib/config.example.toml");
    let cfg = Config::parse_str(example).expect("contrib/config.example.toml must parse cleanly");
    assert!(cfg.general.pointer_jail);
    assert_eq!(cfg.mirror.max_refresh, 30.0);
}

#[test]
fn supports_explicit_poster_outputs_and_rejects_invalid() {
    let ok = r#"
[general]
primary = "eDP-1"
poster_outputs = ["HDMI-2", "DP-1"]
[poster]
background = "/tmp/bg.jpg"
"#;
    let cfg = Config::parse_str(ok).expect("explicit poster_outputs array must parse");
    assert_eq!(
        cfg.general.poster_outputs,
        PosterOutputsSpec::Outputs(vec!["HDMI-2".into(), "DP-1".into()])
    );

    let bad_str = r#"
[general]
poster_outputs = "HDMI-2"
[poster]
background = "/tmp/bg.jpg"
"#;
    assert!(Config::parse_str(bad_str).is_err());

    let empty_arr = r#"
[general]
poster_outputs = []
[poster]
background = "/tmp/bg.jpg"
"#;
    assert!(Config::parse_str(empty_arr).is_err());
}

#[test]
fn rejects_unknown_fields_in_config() {
    let bad = r#"
[general]
primary = "auto"
typo_field = true
[poster]
background = "/tmp/bg.jpg"
"#;
    assert!(Config::parse_str(bad).is_err());
}

#[test]
fn parses_logo_width_restore_mode_and_hex_color() {
    assert_eq!(parse_logo_width("24%").unwrap(), LogoWidth::Percent(24.0));
    assert_eq!(parse_logo_width("800px").unwrap(), LogoWidth::Pixels(800));
    assert_eq!(LogoWidth::Percent(25.0).resolve(3840), 960);
    assert!(parse_logo_width("0%").is_err());
    assert!(parse_logo_width("105%").is_err());
    assert!(parse_logo_width("0px").is_err());

    assert_eq!(
        parse_restore_mode("snapshot").unwrap(),
        RestoreMode::Snapshot
    );
    assert_eq!(parse_restore_mode("max").unwrap(), RestoreMode::Max);
    assert_eq!(
        parse_restore_mode("3840x2160@30").unwrap(),
        RestoreMode::Explicit {
            width: 3840,
            height: 2160,
            refresh: Some(30.0)
        }
    );
    assert_eq!(
        parse_restore_mode("1920x1080").unwrap(),
        RestoreMode::Explicit {
            width: 1920,
            height: 1080,
            refresh: None
        }
    );
    assert!(parse_restore_mode("invalid").is_err());
    assert!(parse_restore_mode("0x1080@30").is_err());

    assert_eq!(
        parse_hex_color("#101014").unwrap().rgba(),
        [16, 16, 20, 255]
    );
    assert_eq!(
        parse_hex_color("#abc").unwrap().rgba(),
        [0xaa, 0xbb, 0xcc, 255]
    );
    assert_eq!(
        parse_hex_color("#11223344").unwrap().rgba(),
        [0x11, 0x22, 0x33, 0x44]
    );
    assert!(parse_hex_color("#12345").is_err());
}

#[test]
fn validate_files_checks_existence_and_expands_tilde() {
    let dir = TempDir::new().unwrap();
    let bg = dir.path().join("bg.png");
    let logo = dir.path().join("logo.png");
    fs::write(&bg, b"dummy").unwrap();
    fs::write(&logo, b"dummy").unwrap();

    let toml_ok = format!(
        "[poster]\nbackground = {}\nlogo = {}\n",
        toml_path(&bg),
        toml_path(&logo)
    );
    let cfg = Config::parse_str(&toml_ok).unwrap();
    assert!(cfg.validate_files().is_ok());

    let toml_missing = format!(
        "[poster]\nbackground = {}\n",
        toml_path(&dir.path().join("yok.jpg"))
    );
    let cfg_missing = Config::parse_str(&toml_missing).unwrap();
    assert!(cfg_missing.validate_files().is_err());

    let expanded = expand_tilde("~/Resimler/arkaplan.jpg");
    // A Windows shell normally defines only USERPROFILE.
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .expect("test host has a home directory");
    assert_eq!(
        expanded,
        Path::new(&home).join("Resimler").join("arkaplan.jpg")
    );
}

/// systemd unit, Freedesktop launcher, icon and Cinnamon applet; each OS has its own variant below.
#[cfg(target_os = "linux")]
#[test]
fn install_and_uninstall_user_are_idempotent_and_preserve_config() {
    let home = TempDir::new().unwrap();
    let paths = UserInstallPaths::for_home(home.path());
    fs::create_dir_all(&paths.cinnamon_applets_dir).unwrap();
    let fake_bin = Path::new("/usr/local/bin/perdeon");

    // Dry run writes nothing.
    let dry = install_user(&paths, fake_bin, true).unwrap();
    assert!(dry.iter().any(|l| l.contains("[DRY-RUN]")));
    assert!(!paths.systemd_unit.exists());
    assert!(!paths.config_file.exists());

    // First real install creates unit, desktop entry, example config, icon, and Cinnamon applet.
    install_user(&paths, fake_bin, false).unwrap();
    assert!(paths.systemd_unit.is_file());
    assert!(paths.desktop_entry.is_file());
    assert!(paths.config_file.is_file());
    assert!(paths.icon_file.is_file());
    assert!(paths.applet_dir.join("applet.js").is_file());
    assert!(paths.applet_dir.join("metadata.json").is_file());
    assert!(paths.applet_dir.join("icon.png").is_file());

    let desktop_text = fs::read_to_string(&paths.desktop_entry).unwrap();
    assert!(desktop_text.contains("Exec=/usr/local/bin/perdeon\n"));

    let unit_text = fs::read_to_string(&paths.systemd_unit).unwrap();
    assert!(unit_text.contains("ExecStart=/usr/local/bin/perdeon daemon"));
    assert!(unit_text.contains("PartOf=graphical-session.target"));

    // Customize config and re-run install-user: must NOT overwrite user's config.
    fs::write(&paths.config_file, "# kullanici ozel\n").unwrap();
    let second = install_user(&paths, fake_bin, false).unwrap();
    assert!(second.iter().any(|l| l.contains("ATLA")));
    assert!(second.iter().any(|l| l.contains("GÜNCEL")));
    assert_eq!(
        fs::read_to_string(&paths.config_file).unwrap(),
        "# kullanici ozel\n"
    );

    // Dry-run uninstall deletes nothing.
    uninstall_user(&paths, true).unwrap();
    assert!(paths.systemd_unit.is_file());

    // Real uninstall removes unit/desktop/icon/applet but preserves user config.
    uninstall_user(&paths, false).unwrap();
    assert!(!paths.systemd_unit.exists());
    assert!(!paths.desktop_entry.exists());
    assert!(!paths.icon_file.exists());
    assert!(!paths.applet_dir.exists());
    assert!(paths.config_file.is_file());

    // Second uninstall is idempotent.
    let again = uninstall_user(&paths, false).unwrap();
    assert!(again.iter().any(|l| l.contains("YOK")));
}

#[cfg(target_os = "macos")]
#[test]
fn launch_agent_install_writes_valid_plist_is_idempotent_and_preserves_config() {
    use std::process::Command;

    let home = TempDir::new().unwrap();
    let paths = UserInstallPaths::for_home(home.path());
    // Space and ampersand must survive XML escaping.
    let bin = Path::new("/Applications/Perdeon & Friends/perdeon");

    let dry = install_user(&paths, bin, true).unwrap();
    assert!(dry.iter().any(|l| l.contains("[DRY-RUN]")));
    assert!(!paths.systemd_unit.exists());
    assert!(!paths.config_file.exists());

    install_user(&paths, bin, false).unwrap();
    assert!(paths.config_file.is_file());

    // Let the OS parse the plist instead of comparing strings.
    let argument = |index: usize| {
        let out = Command::new("/usr/bin/plutil")
            .args(["-extract", &format!("ProgramArguments.{index}"), "raw"])
            .args(["-o", "-"])
            .arg(&paths.systemd_unit)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "plutil rejected the LaunchAgent: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    };
    assert_eq!(argument(0), bin.display().to_string());
    assert_eq!(argument(1), "daemon");
    assert_eq!(argument(2), "--config");
    assert_eq!(argument(3), paths.config_file.display().to_string());

    // Re-running keeps the customized config and leaves the plist alone.
    fs::write(&paths.config_file, "# customized\n").unwrap();
    let second = install_user(&paths, bin, false).unwrap();
    assert!(second.iter().any(|l| l.contains("GÜNCEL")));
    assert!(second.iter().any(|l| l.contains("KEEP")));

    uninstall_user(&paths, true).unwrap();
    assert!(paths.systemd_unit.is_file());

    uninstall_user(&paths, false).unwrap();
    assert!(!paths.systemd_unit.exists());
    assert_eq!(
        fs::read_to_string(&paths.config_file).unwrap(),
        "# customized\n"
    );

    let again = uninstall_user(&paths, false).unwrap();
    assert!(again.iter().any(|l| l.contains("YOK")));
}

#[cfg(windows)]
#[test]
fn install_and_uninstall_dry_runs_describe_the_run_key_and_write_nothing() {
    let home = TempDir::new().unwrap();
    let paths = UserInstallPaths::for_home(home.path());
    let bin = Path::new(r"C:\Program Files\Perdeon\perdeon.exe");

    let plan = install_user(&paths, bin, true).unwrap();
    assert!(plan.iter().all(|l| l.contains("[DRY-RUN]")), "{plan:?}");
    assert!(plan.iter().any(|l| {
        l.contains(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Perdeon")
            && l.ends_with(r"C:\Program Files\Perdeon\perdeon.exe")
    }));
    assert!(!paths.config_file.exists());

    let removal = uninstall_user(&paths, true).unwrap();
    assert!(removal.iter().all(|l| l.contains("[DRY-RUN]")));
}

/// Opt-in because it writes the live per-user autostart value; CI runs it on disposable runners.
/// It refuses to run where Perdeon autostart is already configured.
#[cfg(windows)]
#[test]
#[ignore = "writes HKCU\\...\\Run\\Perdeon; run explicitly on a disposable Windows account"]
fn autostart_round_trips_through_the_real_run_key_and_preserves_config() {
    use std::process::Command;

    fn run_value() -> Option<String> {
        let out = Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "Perdeon",
            ])
            .output()
            .unwrap();
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    struct RemoveOnDrop;
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = perdeon_native::win32::uninstall_user_autostart();
        }
    }

    assert!(
        run_value().is_none(),
        "Perdeon autostart already exists for this user; refusing to overwrite it"
    );
    let _cleanup = RemoveOnDrop;

    let home = TempDir::new().unwrap();
    let paths = UserInstallPaths::for_home(home.path());
    let bin = paths.stable_bin.as_path();

    install_user(&paths, bin, false).unwrap();
    let value = run_value().expect("install must create the Run value");
    let expected = perdeon_native::format_windows_run_command(
        &bin.display().to_string(),
        Some(&paths.config_file.display().to_string()),
    );
    assert!(
        value.contains(&expected),
        "expected {expected}, got {value}"
    );
    assert!(paths.config_file.is_file());

    fs::write(&paths.config_file, "# customized\n").unwrap();
    let second = install_user(&paths, bin, false).unwrap();
    assert!(second.iter().any(|l| l.contains("KEEP")));

    uninstall_user(&paths, false).unwrap();
    assert!(run_value().is_none(), "uninstall must delete the Run value");
    assert_eq!(
        fs::read_to_string(&paths.config_file).unwrap(),
        "# customized\n"
    );
    uninstall_user(&paths, false).expect("a second uninstall is a no-op");

    // What a setup program installed is not ours to remove.
    let other = Path::new(r"C:\Program Files\Perdeon\perdeon.exe");
    install_user(&paths, other, false).unwrap();
    let kept = uninstall_user(&paths, false).unwrap();
    assert!(kept[0].starts_with("KEEP"), "{kept:?}");
    assert!(
        run_value().is_some_and(|value| value.contains(r"C:\Program Files\Perdeon\perdeon.exe"))
    );
}
