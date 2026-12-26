//! Named profiles, unsaved changes, the backup, and settings files to take along.

use eframe::egui::{self, RichText};

use crate::config::{Config, ProfileOverride};
use crate::core::control::ConfigDiffEntry;
use crate::gui::i18n::Lang;
use crate::gui::theme::Palette;
use crate::gui::widgets::{card, heading, note, plain_button, section_header, text_field};

pub enum ProfileTabAction {
    None,
    ApplyProfile(String),
    RollbackFromBackup,
    Export,
    Import,
}

pub fn render_profiles_and_diff_tab(
    ui: &mut egui::Ui,
    p: Palette,
    lang: Lang,
    config: &mut Config,
    new_profile_name: &mut String,
    diff: &[ConfigDiffEntry],
    has_backup: bool,
) -> ProfileTabAction {
    let mut action = ProfileTabAction::None;

    section_header(
        ui,
        p,
        lang.t("Profiller ve yedek", "Profiles and backup"),
        lang.t(
            "Farklı durumlar için ayarlarınızı adla saklayın, kaydedilmemiş değişiklikleri görün veya önceki ayarlara dönün.",
            "Keep settings for different situations by name, see unsaved changes, or return to the previous settings.",
        ),
    );

    // 1. Named Profiles
    card(ui, p, |ui| {
        ui.label(
            RichText::new(lang.t("Kayıtlı profiller", "Saved profiles"))
                .strong()
                .size(14.0),
        );
        ui.add_space(8.0);

        if config.profiles.is_empty() {
            ui.label(
                RichText::new(lang.t(
                    "Henüz profil yok. Şimdiki poster, koruma ve imleç ayarlarınızı aşağıda bir adla saklayabilirsiniz.",
                    "There is no profile yet. Give your present poster, protection and pointer settings a name below to keep them.",
                ))
                .color(p.text_secondary),
            );
        } else {
            let names: Vec<String> = config.profiles.keys().cloned().collect();
            let mut to_remove: Option<String> = None;
            for name in names {
                if let Some(prof) = config.profiles.get(&name) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&name).strong().size(13.5));
                        if let Some(pm) = prof.protection_mode {
                            ui.label(
                                RichText::new(format!("[{pm:?}]"))
                                    .size(12.0)
                                    .color(p.text_secondary),
                            );
                        }
                        if let Some(pp) = prof.pointer_policy {
                            ui.label(
                                RichText::new(format!("[{pp:?}]"))
                                    .size(12.0)
                                    .color(p.text_secondary),
                            );
                        }
                        if let Some(bg) = &prof.background {
                            ui.label(
                                RichText::new(bg)
                                    .size(12.0)
                                    .monospace()
                                    .color(p.text_secondary),
                            );
                        }
                        if ui.button(lang.t("Uygula", "Apply")).clicked() {
                            action = ProfileTabAction::ApplyProfile(name.clone());
                        }
                        if ui.button(lang.t("Sil", "Remove")).clicked() {
                            to_remove = Some(name.clone());
                        }
                    });
                    ui.add_space(4.0);
                }
            }
            if let Some(rem) = to_remove {
                config.profiles.remove(&rem);
            }
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add(
                text_field(new_profile_name).desired_width(220.0).hint_text(
                    lang.t("Profil adı (ör. sunum)", "Profile name (e.g. presentation)"),
                ),
            );
            if ui
                .button(lang.t(
                    "Şimdiki ayarları profil olarak sakla",
                    "Keep the present settings as a profile",
                ))
                .clicked()
            {
                let clean = new_profile_name.trim().to_string();
                if !clean.is_empty() {
                    config.profiles.insert(
                        clean,
                        ProfileOverride {
                            description: Some("Captured from Perdeon Settings".to_string()),
                            background: Some(config.poster.background.clone()),
                            logo: config.poster.logo.clone(),
                            clear_logo: if config.poster.logo.is_none() {
                                Some(true)
                            } else {
                                None
                            },
                            background_color: Some(config.poster.background_color),
                            fit: Some(config.poster.fit),
                            protection_mode: Some(config.poster.protection_mode),
                            pointer_policy: Some(config.general.effective_pointer_policy()),
                            default_mode: None,
                        },
                    );
                    new_profile_name.clear();
                }
            }
        });
    });

    ui.add_space(12.0);

    // 2. Live Diff Preview
    card(ui, p, |ui| {
        ui.label(
            RichText::new(lang.t("Kaydedilmemiş değişiklikler", "Unsaved changes"))
                .strong()
                .size(14.0),
        );
        ui.add_space(8.0);
        if diff.is_empty() {
            ui.label(
                RichText::new(lang.t("Kaydedilmemiş değişiklik yok.", "No unsaved changes."))
                    .color(p.text_secondary),
            );
        } else {
            for entry in diff {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&entry.key).monospace().strong().size(12.5));
                    ui.label(
                        RichText::new(format!("{} -> {}", entry.before, entry.after))
                            .monospace()
                            .size(12.0)
                            .color(p.status_warn),
                    );
                });
            }
        }
    });

    ui.add_space(12.0);

    // 3. Safe Rollback
    card(ui, p, |ui| {
        ui.label(
            RichText::new(lang.t("Önceki ayarlara dönme", "Return to the previous settings"))
                .strong()
                .size(14.0),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(lang.t(
                "Her kayıtta bir önceki ayar dosyası yedek olarak (.bak) saklanır.",
                "Every save keeps the previous settings file as a backup (.bak).",
            ))
            .color(p.text_secondary)
            .size(12.5),
        );
        ui.add_space(8.0);
        if ui
            .add_enabled(
                has_backup,
                egui::Button::new(lang.t("Yedeği geri yükle", "Restore the backup")),
            )
            .clicked()
        {
            action = ProfileTabAction::RollbackFromBackup;
        }
        if !has_backup {
            ui.label(
                RichText::new(lang.t(
                    "Henüz yedek yok. İlk değişiklikten sonra oluşur.",
                    "There is no backup yet. The first change creates one.",
                ))
                .size(12.0)
                .color(p.text_secondary),
            );
        }
    });
    ui.add_space(12.0);

    card(ui, p, |ui| {
        heading(ui, p, 15.0, lang.t("Ayar dosyası", "Settings file"));
        note(
            ui,
            p,
            lang.t(
                "Ayarlarınızı başka bir bilgisayara taşımak için dışa aktarın. Dosyada poster ve logonuzun yeri yazar, resimlerin kendisi yer almaz.",
                "Export your settings to take them to another computer. The file names the place of your poster and logo; it does not contain the pictures.",
            ),
        );
        ui.horizontal_wrapped(|ui| {
            if plain_button(ui, lang.t("Dışa aktar", "Export")).clicked() {
                action = ProfileTabAction::Export;
            }
            if plain_button(ui, lang.t("İçe aktar", "Import")).clicked() {
                action = ProfileTabAction::Import;
            }
        });
    });

    action
}
