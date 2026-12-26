use eframe::egui::{self, Color32, Rounding, Stroke, Style, Visuals};

use crate::config::UiTheme;
use crate::service::quiet_command;

/// WCAG AA (>= 4.5:1) doğrulanmış açık/koyu tema renk seti (bkz. DESIGN.md).
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub canvas: Color32,
    pub surface: Color32,
    pub surface_subtle: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_text: Color32,
    pub focus_ring: Color32,
    pub status_ok: Color32,
    pub status_warn: Color32,
    pub status_err: Color32,
}

impl Palette {
    pub const fn light() -> Self {
        Self {
            dark: false,
            canvas: Color32::from_rgb(0xF5, 0xF6, 0xF8),
            surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            surface_subtle: Color32::from_rgb(0xEB, 0xEE, 0xF3),
            border: Color32::from_rgb(0xD5, 0xDA, 0xE2),
            text_primary: Color32::from_rgb(0x16, 0x18, 0x1D),
            text_secondary: Color32::from_rgb(0x52, 0x58, 0x66),
            accent: Color32::from_rgb(0x1D, 0x5F, 0xD6),
            accent_hover: Color32::from_rgb(0x17, 0x4E, 0xB5),
            accent_text: Color32::WHITE,
            focus_ring: Color32::from_rgb(0x1D, 0x5F, 0xD6),
            status_ok: Color32::from_rgb(0x13, 0x73, 0x33),
            status_warn: Color32::from_rgb(0x9A, 0x52, 0x00),
            status_err: Color32::from_rgb(0xC5, 0x22, 0x1F),
        }
    }

    pub const fn dark() -> Self {
        Self {
            dark: true,
            canvas: Color32::from_rgb(0x14, 0x16, 0x1B),
            surface: Color32::from_rgb(0x1C, 0x1F, 0x26),
            surface_subtle: Color32::from_rgb(0x25, 0x2A, 0x34),
            border: Color32::from_rgb(0x32, 0x38, 0x46),
            text_primary: Color32::from_rgb(0xF1, 0xF3, 0xF7),
            text_secondary: Color32::from_rgb(0xA1, 0xA8, 0xB8),
            accent: Color32::from_rgb(0x25, 0x63, 0xEB),
            accent_hover: Color32::from_rgb(0x1D, 0x4E, 0xD8),
            accent_text: Color32::WHITE,
            focus_ring: Color32::from_rgb(0x6B, 0xA3, 0xFF),
            status_ok: Color32::from_rgb(0x4A, 0xDE, 0x80),
            status_warn: Color32::from_rgb(0xFB, 0xBF, 0x24),
            status_err: Color32::from_rgb(0xF8, 0x71, 0x71),
        }
    }
}

/// Sistem koyu/açık tema tercihini algılar (Linux GTK/gsettings, macOS defaults, Windows registry).
pub fn resolve_dark_mode(pref: UiTheme) -> bool {
    match pref {
        UiTheme::Dark => true,
        UiTheme::Light => false,
        UiTheme::Auto => {
            #[cfg(target_os = "linux")]
            {
                if let Ok(gtk_theme) = std::env::var("GTK_THEME") {
                    if gtk_theme.to_ascii_lowercase().contains("dark") {
                        return true;
                    }
                }
                for args in [
                    ["get", "org.cinnamon.desktop.interface", "gtk-theme"],
                    ["get", "org.gnome.desktop.interface", "color-scheme"],
                ] {
                    if let Ok(out) = quiet_command("gsettings").args(args).output() {
                        if out.status.success() {
                            let s = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                            if s.contains("dark") {
                                return true;
                            }
                            if s.contains("light") {
                                return false;
                            }
                        }
                    }
                }
                false
            }
            #[cfg(target_os = "macos")]
            {
                if let Ok(out) = quiet_command("defaults")
                    .args(["read", "-g", "AppleInterfaceStyle"])
                    .output()
                {
                    return out.status.success()
                        && String::from_utf8_lossy(&out.stdout)
                            .to_ascii_lowercase()
                            .contains("dark");
                }
                false
            }
            #[cfg(target_os = "windows")]
            {
                if let Ok(out) = quiet_command("reg")
                    .args([
                        "query",
                        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                        "/v",
                        "AppsUseLightTheme",
                    ])
                    .output()
                {
                    if out.status.success() {
                        let s = String::from_utf8_lossy(&out.stdout);
                        if s.contains("0x0") {
                            return true;
                        }
                    }
                }
                false
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
            {
                false
            }
        }
    }
}

/// `egui::Context` üzerine açık veya koyu sistem temasını uygular.
pub fn apply_theme(ctx: &egui::Context, dark: bool) -> Palette {
    let p = if dark {
        Palette::dark()
    } else {
        Palette::light()
    };

    let mut style: Style = (*ctx.style()).clone();
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = p.canvas;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.surface;
    visuals.faint_bg_color = p.surface_subtle;
    visuals.override_text_color = Some(p.text_primary);
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.5_f32, p.focus_ring);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border);

    let r_sm = Rounding::same(6.0);
    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.surface_subtle;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.rounding = r_sm;

    visuals.widgets.inactive.bg_fill = p.surface_subtle;
    visuals.widgets.inactive.weak_bg_fill = p.surface_subtle;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.rounding = r_sm;

    visuals.widgets.hovered.bg_fill = p.surface;
    visuals.widgets.hovered.weak_bg_fill = p.surface;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.5_f32, p.focus_ring);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.rounding = r_sm;

    visuals.widgets.active.bg_fill = p.surface_subtle;
    visuals.widgets.active.weak_bg_fill = p.surface_subtle;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, p.focus_ring);
    // egui'de `RichText::strong()` rengi `widgets.active.fg_stroke` alanından okunur;
    // açık temada beyaz-üzerine-beyaz olmaması için `text_primary` tutulur (vurgu düğmeleri rengini açıkça verir).
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.rounding = r_sm;

    visuals.widgets.open.bg_fill = p.surface;
    visuals.widgets.open.bg_stroke = Stroke::new(1.5_f32, p.focus_ring);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.open.rounding = r_sm;

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.interact_size = egui::vec2(36.0, 32.0);
    style.spacing.slider_width = 180.0;
    style.interaction.selectable_labels = true;

    // The toolkit keeps one style per system theme and switches as soon as the system tells its
    // theme. Perdeon has already decided between light and dark, so both get the same style.
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    // The title bar belongs to the system and follows only when asked.
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark {
        egui::SystemTheme::Dark
    } else {
        egui::SystemTheme::Light
    }));
    p
}
