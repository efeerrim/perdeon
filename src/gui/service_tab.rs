//! The background service, its diagnostics, and the ways to control Perdeon from other programs.

use std::path::Path;

use eframe::egui::{self, RichText};

use crate::core::control::DiagnosticsReport;
use crate::gui::i18n::Lang;
use crate::gui::theme::Palette;
use crate::gui::widgets::{
    card, heading, note, open_folder_in_file_manager, plain_button, section_header,
};
use crate::modes::StatusReport;

pub enum ServiceTabAction {
    None,
    Start,
    #[cfg(target_os = "linux")]
    SystemdAction(&'static str),
    QuitDaemon,
    ExportPreview,
    RefreshDiagnostics,
}

#[allow(clippy::too_many_arguments)]
pub fn render_service_tab(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    p: Palette,
    lang: Lang,
    config_path: &Path,
    daemon_status: Option<&StatusReport>,
    daemon_error: Option<&str>,
    diagnostics: Option<&DiagnosticsReport>,
) -> ServiceTabAction {
    let mut action = ServiceTabAction::None;

    section_header(
        ui,
        p,
        lang.t("Servis ve tanılama", "Service and diagnostics"),
        lang.t(
            "Arka plan servisinin durumu, sorun giderme bilgileri ve diğer programlardan yönetim.",
            "State of the background service, details for troubleshooting, and control from other programs.",
        ),
    );

    card(ui, p, |ui| {
        heading(
            ui,
            p,
            15.0,
            lang.t("Arka plan servisi", "Background service"),
        );
        match daemon_status {
            Some(status) => service_facts(ui, p, lang, status),
            None => {
                ui.label(
                    RichText::new(lang.t("Servis çalışmıyor.", "The service is not running."))
                        .color(p.status_warn),
                );
                if let Some(err) = daemon_error {
                    note(ui, p, err);
                }
            }
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if daemon_status.is_none() {
                if plain_button(ui, lang.t("Servisi başlat", "Start the service")).clicked() {
                    action = ServiceTabAction::Start;
                }
            } else {
                #[cfg(target_os = "linux")]
                {
                    let restart = lang.t("Yeniden başlat (systemd)", "Restart (systemd)");
                    if plain_button(ui, restart).clicked() {
                        action = ServiceTabAction::SystemdAction("restart");
                    }
                    let stop = lang.t("Durdur (systemd)", "Stop (systemd)");
                    if plain_button(ui, stop).clicked() {
                        action = ServiceTabAction::SystemdAction("stop");
                    }
                }
                if plain_button(ui, lang.t("Servisi kapat", "Quit the service")).clicked() {
                    action = ServiceTabAction::QuitDaemon;
                }
            }
        });
    });
    ui.add_space(12.0);

    card(ui, p, |ui| {
        heading(ui, p, 15.0, lang.t("Tanılama", "Diagnostics"));
        match diagnostics {
            Some(report) => diagnostics_facts(ui, p, lang, report),
            None => note(
                ui,
                p,
                lang.t(
                    "Ortamı ve ayar dosyasını denetler. Hiçbir şeyi değiştirmez.",
                    "Checks the environment and the settings file. It changes nothing.",
                ),
            ),
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if plain_button(ui, lang.t("Denetimi çalıştır", "Run the checks")).clicked() {
                action = ServiceTabAction::RefreshDiagnostics;
            }
            if let Some(report) = diagnostics {
                if plain_button(
                    ui,
                    lang.t("Raporu kopyala (JSON)", "Copy the report (JSON)"),
                )
                .clicked()
                {
                    if let Ok(json) = serde_json::to_string_pretty(report) {
                        ctx.copy_text(json);
                    }
                }
            }
            let folder = lang.t("Ayar klasörünü aç", "Open the settings folder");
            if plain_button(ui, folder).clicked() {
                if let Some(dir) = config_path.parent() {
                    open_folder_in_file_manager(dir);
                }
            }
            let save = lang.t("Posteri PNG olarak kaydet", "Save the poster as a PNG");
            if plain_button(ui, save).clicked() {
                action = ServiceTabAction::ExportPreview;
            }
        });
    });
    ui.add_space(12.0);

    card(ui, p, |ui| {
        heading(
            ui,
            p,
            15.0,
            lang.t(
                "Komut satırı ve yapay zekâ asistanları",
                "Command line and AI assistants",
            ),
        );
        note(
            ui,
            p,
            lang.t(
                "Bu penceredeki her şey komut satırından da yapılabilir. MCP destekleyen bir asistan Perdeon'u aynı yolla yönetir.",
                "Everything in this window can also be done from the command line. An assistant that supports MCP controls Perdeon the same way.",
            ),
        );
        let program = crate::service::program_file().unwrap_or_else(|_| "perdeon".into());
        copy_row(
            ui,
            ctx,
            p,
            lang,
            "perdeon --help",
            &format!("\"{}\" --help", program.display()),
        );
        let server = serde_json::json!({
            "mcpServers": { "perdeon": { "command": program, "args": ["mcp"] } }
        });
        copy_row(
            ui,
            ctx,
            p,
            lang,
            "perdeon mcp",
            &serde_json::to_string_pretty(&server).unwrap_or_default(),
        );
    });

    action
}

fn service_facts(ui: &mut egui::Ui, p: Palette, lang: Lang, status: &StatusReport) {
    let mode = format!(
        "{} ({})",
        status.mode,
        if status.auto {
            lang.t("otomatik", "automatic")
        } else {
            lang.t("elle seçildi", "chosen by hand")
        }
    );
    let triggers = if status.active_triggers.is_empty() {
        lang.t("yok", "none").to_owned()
    } else {
        status.active_triggers.join(", ")
    };
    let pointer = format!(
        "{} ({}, {:?}, {})",
        if status.jail.active {
            lang.t("etkin", "active")
        } else {
            lang.t("beklemede", "idle")
        },
        status.jail.backend,
        status.jail.policy,
        status.jail.barriers
    );
    facts(
        ui,
        p,
        "service facts",
        &[
            (lang.t("Sürüm", "Version"), status.version.to_string()),
            (lang.t("Mod", "Mode"), mode),
            (
                lang.t("Koruma", "Protection"),
                format!("{:?}", status.protection_mode),
            ),
            (lang.t("Etkin uygulamalar", "Active apps"), triggers),
            (lang.t("İmleç sınırlama", "Pointer confinement"), pointer),
        ],
    );
}

fn diagnostics_facts(ui: &mut egui::Ui, p: Palette, lang: Lang, report: &DiagnosticsReport) {
    let settings = if report.config_exists {
        report.config_path.to_string()
    } else {
        format!(
            "{} ({})",
            report.config_path,
            lang.t("henüz yok", "not there yet")
        )
    };
    facts(
        ui,
        p,
        "diagnostics facts",
        &[
            (lang.t("Ayar dosyası", "Settings file"), settings),
            ("IPC", report.ipc_endpoint.to_string()),
        ],
    );
    for check in &report.checks {
        let (word, color) = if check.ok {
            (lang.t("Sorun yok", "Fine"), p.status_ok)
        } else {
            (lang.t("Dikkat", "Attention"), p.status_warn)
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(word).color(color).size(13.0));
            ui.label(RichText::new(format!("{}: {}", check.name, check.detail)).size(13.0));
        });
    }
}

fn facts(ui: &mut egui::Ui, p: Palette, id: &str, rows: &[(&str, String)]) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            for (name, value) in rows {
                note(ui, p, name);
                ui.add(egui::Label::new(RichText::new(value).size(13.0)).wrap());
                ui.end_row();
            }
        });
}

fn copy_row(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    p: Palette,
    lang: Lang,
    shown: &str,
    copied: &str,
) {
    ui.horizontal_wrapped(|ui| {
        if plain_button(ui, lang.t("Kopyala", "Copy"))
            .on_hover_text(copied)
            .clicked()
        {
            ctx.copy_text(copied.to_owned());
        }
        ui.label(RichText::new(shown).monospace().color(p.text_primary));
    });
}
