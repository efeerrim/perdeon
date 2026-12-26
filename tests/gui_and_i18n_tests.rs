#![cfg(feature = "gui")]

use eframe::egui::Color32;
use perdeon::config::{Config, ProtectionMode, UiLanguage};
use perdeon::gui::i18n::Lang;
use perdeon::gui::ipc_bridge::compute_pending_diff;
use perdeon::gui::theme::Palette;

fn relative_luminance(c: Color32) -> f64 {
    fn channel(v: u8) -> f64 {
        let s = f64::from(v) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn gui_light_and_dark_palettes_meet_wcag_aa_contrast() {
    for p in [Palette::light(), Palette::dark()] {
        assert!(
            contrast_ratio(p.text_primary, p.surface) >= 7.0,
            "Primary text on surface must exceed WCAG AAA"
        );
        assert!(
            contrast_ratio(p.text_primary, p.canvas) >= 7.0,
            "Primary text on canvas must exceed WCAG AAA"
        );
        assert!(
            contrast_ratio(p.text_secondary, p.surface) >= 4.5,
            "Secondary text on surface must meet WCAG AA (>= 4.5:1)"
        );
        assert!(
            contrast_ratio(p.accent_text, p.accent) >= 4.5,
            "Accent button label must meet WCAG AA (>= 4.5:1)"
        );
        assert!(
            contrast_ratio(p.status_ok, p.surface) >= 4.5,
            "Status OK text must meet WCAG AA (>= 4.5:1)"
        );
        assert!(
            contrast_ratio(p.status_warn, p.surface) >= 4.5,
            "Status Warn text must meet WCAG AA (>= 4.5:1)"
        );
        assert!(
            contrast_ratio(p.status_err, p.surface) >= 4.5,
            "Status Error text must meet WCAG AA (>= 4.5:1)"
        );
    }
}

#[test]
fn gui_i18n_and_pending_diff_preview_work() {
    assert_eq!(Lang::resolve(UiLanguage::En).t("Merhaba", "Hello"), "Hello");
    assert_eq!(
        Lang::resolve(UiLanguage::Tr).t("Merhaba", "Hello"),
        "Merhaba"
    );

    let saved = Config::default();
    let mut draft = saved.clone();
    draft.poster.protection_mode = ProtectionMode::Strict;
    draft.mirror.grace_ms = 3000;

    let diff = compute_pending_diff(&saved, &draft);
    assert!(diff.iter().any(|d| d.key == "poster.protection_mode"));
    assert!(diff.iter().any(|d| d.key == "mirror.grace_ms"));
}
