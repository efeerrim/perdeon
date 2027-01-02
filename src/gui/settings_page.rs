//! The settings everybody may need, in plain words.

use eframe::egui::{self, RichText};

use crate::config::{PointerGuard, PointerPolicy, UiLanguage, UiTheme};
use crate::core::capabilities::{CapabilityState, DisplayServerKind};
use crate::gui::app::{BgEvent, SettingsApp};
use crate::gui::i18n::Lang;
use crate::gui::permissions::{self, GnomeExtension};
use crate::gui::screens::{assign, Role};
use crate::gui::setup::Setup;
use crate::gui::stage::{role_name, stage};
use crate::gui::theme::Palette;
use crate::gui::widgets::{
    card, choice, heading, note, plain_button, section_header, separator, switch_row,
};

impl SettingsApp {
    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        section_header(
            ui,
            p,
            lang.t("Ayarlar", "Settings"),
            lang.t(
                "Değişiklikler kendiliğinden kaydedilir.",
                "Changes are saved automatically.",
            ),
        );
        self.update_settings(ui, ctx);
        ui.add_space(12.0);
        card(ui, p, |ui| {
            heading(ui, p, 15.0, lang.t("Ekranlar", "Screens"));
            let screens = self.screen_list();
            stage(ui, p, lang, &screens, self.other_screen(), 200.0);
            self.screen_roles(ui);
        });
        ui.add_space(12.0);

        card(ui, p, |ui| {
            self.login_switch(ui, ctx);
            separator(ui, p);
            self.pointer_switch(ui);
            // The menu bar icon is always there on macOS.
            if !cfg!(target_os = "macos") {
                separator(ui, p);
                self.tray_switch(ui);
            }
            separator(ui, p);
            let title = lang.t(
                "Ekran değişince bildirim göster",
                "Notify me when the screen changes",
            );
            if switch_row(ui, p, self.config.ui.notify, true, title, "") {
                self.config.ui.notify = !self.config.ui.notify;
            }
        });
        ui.add_space(12.0);

        card(ui, p, |ui| {
            heading(
                ui,
                p,
                15.0,
                lang.t("Dil ve görünüm", "Language and appearance"),
            );
            let new_language = self.language_choice(ui);
            let new_theme = self.theme_choice(ui);
            if new_language || new_theme {
                self.apply_look(ctx);
            }
        });
        ui.add_space(12.0);

        card(ui, p, |ui| {
            heading(ui, p, 15.0, lang.t("İzinler", "Permissions"));
            self.permission_rows(ui, ctx);
        });
        ui.add_space(12.0);

        card(ui, p, |ui| {
            heading(ui, p, 15.0, "Perdeon");
            ui.horizontal_wrapped(|ui| {
                if plain_button(ui, lang.t("Kurulumu yeniden yap", "Run the setup again")).clicked()
                {
                    self.setup = Some(Setup::new(&self.capabilities));
                }
                if self.daemon_status.is_some()
                    && plain_button(ui, lang.t("Perdeon'u kapat", "Turn off Perdeon")).clicked()
                {
                    self.quit_service(ctx);
                }
            });
            note(ui, p, removal_note(lang));
            note(
                ui,
                p,
                lang.t(
                    "Video için FFmpeg kullanılır. Birlikte dağıtılan FFmpeg (LGPL 2.1+) ve SDL2 (zlib) kaynakları sürüm sayfasındaki media-source.tar.gz dosyasındadır.",
                    "Video uses FFmpeg. For bundled FFmpeg (LGPL 2.1+) and SDL2 (zlib), see media-source.tar.gz on the release page.",
                ),
            );
        });
    }

    /// One row per screen with what it is used for.
    pub(super) fn screen_roles(&mut self, ui: &mut egui::Ui) {
        let (p, lang) = (self.palette, self.lang);
        let screens = self.screen_list();
        if screens.len() < 2 {
            note(
                ui,
                p,
                lang.t(
                    "Şu anda tek ekran bağlı. İkinci bir ekran bağladığınızda burada görünür.",
                    "Only one screen is connected. A second one appears here as soon as you connect it.",
                ),
            );
            return;
        }
        let mut options = vec![
            (Role::Mine, role_name(lang, Role::Mine)),
            (Role::Poster, role_name(lang, Role::Poster)),
        ];
        if screens.len() > 2 {
            options.push((Role::Free, role_name(lang, Role::Free)));
        }
        let mut change = None;
        for screen in &screens {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&screen.label).size(15.0));
                note(ui, p, &format!("{} x {}", screen.width, screen.height));
            });
            ui.push_id(&screen.id, |ui| {
                if let Some(role) = choice(ui, p, screen.role, &options) {
                    change = Some((screen.id.clone(), role));
                }
            });
        }
        if let (Some((id, role)), Some(topology)) = (change, self.topology.clone()) {
            assign(&mut self.config, &topology, &screens, &id, role);
            self.mark_preview_dirty();
        }
    }

    fn login_switch(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        let blocked = permissions::must_move_to_applications();
        let on = self.starts_at_login.unwrap_or(false);
        let hint = if blocked {
            lang.t(
                "Önce Perdeon'u Uygulamalar klasörüne taşıyın.",
                "Move Perdeon into the Applications folder first.",
            )
        } else {
            ""
        };
        let title = lang.t(
            "Bilgisayar açılınca Perdeon da açılsın",
            "Start Perdeon with the computer",
        );
        let enabled = !blocked && self.starts_at_login.is_some();
        if switch_row(ui, p, on, enabled, title, hint) {
            self.set_starts_at_login(!on, ctx);
        }
    }

    fn pointer_switch(&mut self, ui: &mut egui::Ui) {
        let (p, lang) = (self.palette, self.lang);
        let possible = self.capabilities.pointer_confinement.state != CapabilityState::Unsupported;
        let policy = self.config.general.effective_pointer_policy();
        let on = possible && policy != PointerPolicy::Disabled;
        let hint = if !possible {
            lang.t(
                "Kullandığınız masaüstü, uygulamaların fareyi sınırlamasına izin vermiyor.",
                "The desktop you use does not let apps limit the pointer.",
            )
        } else if self.permissions.accessibility.is_some() && !self.pointer_is_held() {
            lang.t(
                "Poster görünürken imleç karşı ekrana geçerse hemen geri gelir.",
                "While the poster is showing, the pointer comes straight back if it wanders off.",
            )
        } else {
            lang.t(
                "Poster görünürken imleç karşı ekrana kaçmaz.",
                "The pointer does not wander off while the poster is showing.",
            )
        };
        let title = lang.t(
            "Fare imleci benim ekranımda kalsın",
            "Keep the pointer on my screen",
        );
        if switch_row(ui, p, on, possible, title, hint) {
            self.config.general.switch_pointer_jail(!on);
        }
    }

    /// Whether macOS lets Perdeon hold the pointer, and Perdeon is meant to.
    pub(super) fn pointer_is_held(&self) -> bool {
        self.config.general.pointer_guard.uses_permission()
            && self.permissions.accessibility == Some(true)
    }

    /// Whether the user chose the strict pointer guard, but has not given the permission for it.
    pub(super) fn strict_pointer_waits(&self) -> bool {
        self.config.general.pointer_jail
            && self.config.general.pointer_guard == PointerGuard::Strict
            && self.permissions.accessibility == Some(false)
    }

    fn tray_switch(&mut self, ui: &mut egui::Ui) {
        let (p, lang) = (self.palette, self.lang);
        let possible = self.capabilities.system_tray.state != CapabilityState::Unsupported;
        let hint = if !possible {
            lang.t(
                "Kullandığınız masaüstünde bildirim alanı yok.",
                "The desktop you use has no notification area.",
            )
        } else if self.capabilities.display_server == DisplayServerKind::WaylandMutter {
            lang.t(
                "GNOME bu simgeyi yalnızca AppIndicator eklentisi kuruluysa gösterir.",
                "GNOME shows this icon only if the AppIndicator extension is installed.",
            )
        } else {
            lang.t(
                "Bu pencereyi açmadan poster ve paylaşım arasında geçiş yaparsınız.",
                "Switch between the poster and sharing without opening this window.",
            )
        };
        let title = lang.t(
            "Bildirim alanında Perdeon simgesi göster",
            "Show a Perdeon icon in the notification area",
        );
        let on = possible && self.config.ui.tray;
        if switch_row(ui, p, on, possible, title, hint) {
            self.config.ui.tray = !self.config.ui.tray;
        }
    }

    pub(super) fn language_choice(&mut self, ui: &mut egui::Ui) -> bool {
        let picked = choice(
            ui,
            self.palette,
            self.config.ui.language,
            &[
                (
                    UiLanguage::Auto,
                    self.lang.t("Sistem dili", "System language"),
                ),
                (UiLanguage::Tr, "Türkçe"),
                (UiLanguage::En, "English"),
            ],
        );
        if let Some(language) = picked {
            self.config.ui.language = language;
        }
        picked.is_some()
    }

    fn theme_choice(&mut self, ui: &mut egui::Ui) -> bool {
        let lang = self.lang;
        let picked = choice(
            ui,
            self.palette,
            self.config.ui.theme,
            &[
                (
                    UiTheme::Auto,
                    lang.t("Sistem görünümü", "System appearance"),
                ),
                (UiTheme::Light, lang.t("Açık", "Light")),
                (UiTheme::Dark, lang.t("Koyu", "Dark")),
            ],
        );
        if let Some(theme) = picked {
            self.config.ui.theme = theme;
        }
        picked.is_some()
    }

    pub(super) fn ask_for_accessibility(&mut self, ctx: &egui::Context) {
        self.show_accessibility_settings(ctx, permissions::ask_for_accessibility);
    }

    fn open_accessibility_settings(&mut self, ctx: &egui::Context) {
        self.show_accessibility_settings(ctx, permissions::open_accessibility_settings);
    }

    fn show_accessibility_settings(
        &mut self,
        ctx: &egui::Context,
        show: fn() -> Result<(), String>,
    ) {
        let lang = self.lang;
        let by_hand = permissions::is_added_by_hand();
        let opened = if by_hand {
            lang.t(
                "Sistem Ayarları açıldı. Orada + düğmesine basıp Perdeon'u seçin.",
                "System Settings is open. Press + there and choose Perdeon.",
            )
        } else {
            lang.t(
                "Sistem Ayarları açıldı. Listede Perdeon'un yanındaki anahtarı açın.",
                "System Settings is open. Switch on Perdeon in the list.",
            )
        };
        let failed = if by_hand {
            lang.t(
                "Sistem Ayarları açılamadı. Elma menüsünden açın, “Gizlilik ve Güvenlik”, sonra “Sistem ve Uygulama Korumasını Geçersiz Kılma” bölümüne Perdeon'u ekleyin.",
                "System Settings could not be opened. Open it from the Apple menu and add Perdeon under “Privacy & Security”, “System & App Protection Override”.",
            )
        } else {
            lang.t(
                "Sistem Ayarları açılamadı. Elma menüsünden açın, “Gizlilik ve Güvenlik”, sonra “Erişilebilirlik” bölümünde Perdeon'u açın.",
                "System Settings could not be opened. Open it from the Apple menu and switch on Perdeon under “Privacy & Security”, “Accessibility”.",
            )
        };
        self.in_background(ctx, move || {
            let result = show();
            BgEvent::ActionResult {
                ok: result.is_ok(),
                message: if result.is_ok() { opened } else { failed }.to_owned(),
                detail: result.err(),
            }
        });
    }

    /// What the system still wants the user to allow, with the way to do it.
    pub(super) fn permission_rows(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.strict_pointer_permission(ui, ctx);
        self.gnome_permission(ui, ctx);
        let asked = self.pointer_is_held() || self.strict_pointer_waits();
        if !asked && self.permissions.gnome.is_none() {
            granted(
                ui,
                self.palette,
                self.lang.t(
                    "Perdeon bu bilgisayarda ek bir izne ihtiyaç duymuyor.",
                    "Perdeon needs no extra permission on this computer.",
                ),
            );
        }
    }

    /// The macOS permission, only for those who want the strict pointer guard.
    pub(super) fn strict_pointer_permission(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        if self.pointer_is_held() {
            granted(
                ui,
                p,
                lang.t(
                    "İzin verildi. Perdeon fare imlecini ekranınızda tutabilir.",
                    "Allowed. Perdeon can keep the pointer on your screen.",
                ),
            );
        } else if self.strict_pointer_waits() {
            let by_hand = permissions::is_added_by_hand();
            let title = if by_hand {
                lang.t("Fare imleci için izin", "Permission for the pointer")
            } else {
                lang.t("Erişilebilirlik izni", "Accessibility permission")
            };
            ui.label(RichText::new(title).size(15.0));
            note(
                    ui,
                    p,
                    lang.t(
                        "Yalnızca sıkı imleç koruması bu izni kullanır: imleç poster ekranına hiç geçemez. İzin vermezseniz standart koruma çalışır ve imleci hemen geri getirir.",
                        "Only the strict pointer guard uses this permission: the pointer cannot reach the poster screen at all. Without it the standard guard works and brings the pointer straight back.",
                    ),
                );
            let steps = if by_hand {
                lang.t(
                        "“İzin ver”e basın. Açılan sayfada + düğmesine basıp “Son İsteyenler” altından Perdeon'u seçin. Orada yoksa “Uygulama Seç…” ile Uygulamalar klasöründen seçin. Sonra “Sistem Korumalarını Geçersiz Kıl”ı seçip onaylayın. macOS bu izin için her uygulamada aynı ciddi uyarıyı gösterir. Perdeon izni kendiliğinden fark eder.",
                        "Choose “Allow”. On the page that opens, press + and pick Perdeon under “Recently Requested”. If it is not there, use “Choose App…” and pick it from the Applications folder. Then choose “Override System Protections” and confirm. macOS shows the same serious warning for every app that asks for this. Perdeon notices as soon as you do.",
                    )
            } else {
                lang.t(
                        "“İzin ver”e basın ve açılan Sistem Ayarları penceresinde Perdeon'un yanındaki anahtarı açın. Listede yoksa + düğmesiyle Uygulamalar klasöründen Perdeon'u ekleyin. Perdeon izni kendiliğinden fark eder.",
                        "Choose “Allow”, then switch on Perdeon in the System Settings window that opens. If it is not on the list, add it from the Applications folder with the + button. Perdeon notices as soon as you do.",
                    )
            };
            note(ui, p, steps);
            ui.horizontal_wrapped(|ui| {
                if plain_button(ui, lang.t("İzin ver", "Allow")).clicked() {
                    self.ask_for_accessibility(ctx);
                }
                let open = lang.t("Sistem Ayarları'nı aç", "Open System Settings");
                if plain_button(ui, open).clicked() {
                    self.open_accessibility_settings(ctx);
                }
            });
        }
    }

    fn gnome_permission(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        match self.permissions.gnome {
            Some(GnomeExtension::Active) => granted(
                ui,
                p,
                lang.t(
                    "GNOME eklentisi çalışıyor. Perdeon poster gösterebilir.",
                    "The GNOME extension is active. Perdeon can show the poster.",
                ),
            ),
            Some(GnomeExtension::AfterLogin) => note(
                ui,
                p,
                lang.t(
                    "GNOME eklentisi kuruldu. Oturumu bir kez kapatıp açtığınızda poster görünür.",
                    "The GNOME extension is installed. The poster appears after you sign out and in once.",
                ),
            ),
            Some(GnomeExtension::Outdated) => {
                note(
                    ui,
                    p,
                    lang.t(
                        "GNOME eklentisi çalışıyor. Perdeon ile daha yeni bir sürümü geldi.",
                        "The GNOME extension is active. A newer version came with Perdeon.",
                    ),
                );
                if plain_button(ui, lang.t("Eklentiyi güncelle", "Update the extension")).clicked()
                {
                    self.install_gnome_extension(ctx);
                }
            }
            Some(GnomeExtension::Missing) => {
                let title = lang.t("GNOME eklentisi", "GNOME extension");
                ui.label(RichText::new(title).size(15.0));
                note(
                    ui,
                    p,
                    lang.t(
                        "GNOME, uygulamaların kendi başına poster göstermesine izin vermez. Perdeon ile gelen küçük eklenti bunu sağlar. Yönetici parolası gerekmez.",
                        "GNOME does not let apps show a poster on their own. The small extension that comes with Perdeon makes it possible. No administrator password is needed.",
                    ),
                );
                if plain_button(ui, lang.t("Eklentiyi kur", "Install the extension")).clicked() {
                    self.install_gnome_extension(ctx);
                }
            }
            None => {}
        }
    }
}

fn granted(ui: &mut egui::Ui, p: Palette, text: &str) {
    ui.label(RichText::new(text).size(14.0).color(p.status_ok));
}

fn removal_note(lang: Lang) -> &'static str {
    if cfg!(target_os = "macos") {
        lang.t(
            "Kaldırmak için otomatik açılışı ve Perdeon'u kapatın, sonra uygulamayı Çöp Sepeti'ne taşıyın.",
            "To remove Perdeon, switch off its start with the computer, turn it off and move the app to the Trash.",
        )
    } else if cfg!(target_os = "windows") {
        lang.t(
            "Kaldırmak için Windows Ayarları'nda Uygulamalar bölümünü açın.",
            "To remove Perdeon, open Apps in the Windows settings.",
        )
    } else {
        lang.t(
            "Kaldırmak için otomatik açılışı ve Perdeon'u kapatın, sonra yazılım merkezinizden kaldırın.",
            "To remove Perdeon, switch off its start with the computer, turn it off and uninstall it in your software center.",
        )
    }
}
