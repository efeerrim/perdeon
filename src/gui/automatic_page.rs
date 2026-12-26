//! Automatic switching: which apps share the screen while they are open.

use eframe::egui::{self, Align, Layout, RichText, Vec2};

use crate::config::AutomationPolicy;
use crate::core::types::RequestedMode;
use crate::gui::app::{Page, SettingsApp};
use crate::gui::apps::{same, App};
use crate::gui::i18n::Lang;
use crate::gui::widgets::{
    card, choice, heading, note, plain_button, section_header, separator, short_label, switch_row,
};

impl SettingsApp {
    pub(super) fn automatic_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        section_header(
            ui,
            p,
            lang.t("Otomatik geçiş", "Automatic switching"),
            lang.t(
                "Seçtiğiniz bir uygulama açıldığında ekranınız paylaşılır. Uygulamayı kapattığınızda poster geri gelir.",
                "Your screen is shared when an app you chose opens. The poster returns when you close the app.",
            ),
        );
        if let Some(problem) = self.sharing_problem() {
            card(ui, p, |ui| {
                ui.label(problem);
            });
            return;
        }

        card(ui, p, |ui| {
            let ready = self.config.watches_something();
            let on = self.config.shares_by_itself()
                && self.daemon_status.as_ref().map_or(true, |s| s.auto);
            let hint = match (ready, on) {
                (false, _) => lang.t(
                    "Açmak için önce aşağıdan en az bir uygulama ekleyin.",
                    "Add at least one app below to turn this on.",
                ),
                (true, false) => lang.t(
                    "Şu anda kapalı. Uygulamalarınız eklendi, başlatmak için bunu açın.",
                    "This is off. Your apps are added, turn it on to start.",
                ),
                (true, true) => "",
            };
            let title = lang.t("Otomatik geçiş açık olsun", "Switch automatically");
            if switch_row(ui, p, on, ready, title, hint) {
                if on {
                    self.config.triggers.policy = AutomationPolicy::Disabled;
                    self.choose_mode(RequestedMode::Poster, ctx);
                } else {
                    self.turn_on_automation(ctx);
                }
            }
        });
        ui.add_space(12.0);

        card(ui, p, |ui| {
            heading(
                ui,
                p,
                15.0,
                lang.t(
                    "Bu uygulamalar açılınca paylaş",
                    "Share while these apps are open",
                ),
            );
            self.app_list(ui, ctx);
        });
        ui.add_space(12.0);

        card(ui, p, |ui| {
            let ask = self.config.triggers.policy == AutomationPolicy::Confirm;
            if switch_row(
                ui,
                p,
                ask,
                self.config.triggers.policy != AutomationPolicy::Disabled,
                lang.t("Paylaşmadan önce bana sor", "Ask me before sharing"),
                lang.t(
                    "Uygulama açılınca ekranınız hemen paylaşılmaz; Perdeon ana ekranda onayınızı bekler.",
                    "When an app opens, your screen is not shared at once. Perdeon waits for your answer on its home page.",
                ),
            ) {
                self.config.triggers.policy = if ask {
                    AutomationPolicy::Auto
                } else {
                    AutomationPolicy::Confirm
                };
            }
            separator(ui, p);
            ui.label(
                RichText::new(lang.t(
                    "Uygulama kapandıktan sonra poster ne zaman dönsün?",
                    "When should the poster return after the app is closed?",
                ))
                .size(15.0),
            );
            let delays = [
                (0, lang.t("Hemen", "At once")),
                (2_000, lang.t("2 saniye sonra", "After 2 seconds")),
                (5_000, lang.t("5 saniye sonra", "After 5 seconds")),
                (15_000, lang.t("15 saniye sonra", "After 15 seconds")),
            ];
            let current = self.config.mirror.grace_ms;
            if let Some(delay) = choice(ui, p, current, &delays) {
                self.config.mirror.grace_ms = delay;
            }
            if !delays.iter().any(|(ms, _)| *ms == current) {
                let seconds = current as f64 / 1000.0;
                let text = match lang {
                    Lang::Tr => format!("Şu anda {seconds} saniye sonra dönüyor."),
                    Lang::En => format!("It returns after {seconds} seconds now."),
                };
                note(ui, p, &text);
            }
        });

        let rules = self.config.triggers.rules.len();
        if rules > 0 {
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                let text = match lang {
                    Lang::Tr => format!("Gelişmiş ayarlarda {rules} otomasyon kuralınız daha var."),
                    Lang::En => format!("The advanced settings hold {rules} more of your rules."),
                };
                note(ui, p, &text);
                if plain_button(ui, lang.t("Kuralları göster", "Show the rules")).clicked() {
                    self.go_to(Page::Triggers, ctx);
                }
            });
        }
    }

    /// The chosen apps and the picker, for this page and for the setup.
    pub(super) fn app_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        let chosen = self.config.triggers.processes.clone();
        for process in &chosen {
            let name = self.app_name(process);
            if app_row(ui, &name, process, lang.t("Kaldır", "Remove")) {
                self.config.triggers.processes.retain(|p| p != process);
            }
        }
        if chosen.is_empty() {
            note(
                ui,
                p,
                lang.t(
                    "Henüz uygulama eklemediniz.",
                    "You have not added an app yet.",
                ),
            );
        }
        ui.add_space(4.0);
        if !self.show_app_picker {
            if plain_button(ui, lang.t("Uygulama ekle", "Add an app")).clicked() {
                self.show_app_picker = true;
                self.load_apps(ctx);
            }
            return;
        }

        separator(ui, p);
        let Some(catalog) = self.apps.clone() else {
            note(ui, p, lang.t("Uygulamalar aranıyor", "Looking for apps"));
            return;
        };
        let is_new = |app: &&App| !chosen.iter().any(|c| same(c, &app.process));
        let mut add = None;
        for (title, list) in [
            (
                lang.t("Şu anda açık olanlar", "Open right now"),
                &catalog.running,
            ),
            (
                lang.t(
                    "Sunum ve bağlantı uygulamaları",
                    "Apps for presenting and connecting",
                ),
                &catalog.suggested,
            ),
        ] {
            let mut list = list.iter().filter(is_new).peekable();
            if list.peek().is_none() {
                continue;
            }
            note(ui, p, title);
            for app in list {
                if app_row(ui, &app.name, &app.process, lang.t("Ekle", "Add")) {
                    add = Some(app.process.clone());
                }
            }
            ui.add_space(4.0);
        }
        if let Some(process) = add {
            self.config.triggers.processes.push(process);
            if self.config.triggers.policy == AutomationPolicy::Disabled {
                self.config.triggers.policy = AutomationPolicy::Auto;
            }
        }
        note(
            ui,
            p,
            lang.t(
                "Aradığınız uygulama yoksa önce onu açın, sonra listeyi yenileyin.",
                "If your app is missing, open it first and then refresh the list.",
            ),
        );
        ui.horizontal_wrapped(|ui| {
            if plain_button(ui, lang.t("Listeyi yenile", "Refresh the list")).clicked() {
                self.load_apps(ctx);
            }
            if self.setup.is_none()
                && self.page == Page::Automatic
                && plain_button(ui, lang.t("Listeyi kapat", "Close the list")).clicked()
            {
                self.show_app_picker = false;
            }
        });
    }
}

/// An app with a button at the end of the row. Returns whether it was clicked.
fn app_row(ui: &mut egui::Ui, name: &str, process: &str, action: &str) -> bool {
    let mut clicked = false;
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 36.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            clicked = plain_button(ui, action)
                .on_hover_text(format!("{action}: {name}"))
                .clicked();
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                short_label(ui, RichText::new(name).size(15.0)).on_hover_text(process);
            });
        },
    );
    clicked
}
