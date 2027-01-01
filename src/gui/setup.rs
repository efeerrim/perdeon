//! The first steps after the installation.

use eframe::egui::{self, Align, Frame, Layout, Margin, RichText, Rounding, Sense, Vec2};

use crate::config::ProtectionMode;
use crate::core::capabilities::{CapabilityState, PlatformCapabilities};
use crate::gui::app::{is_first_start, Page, SettingsApp};
use crate::gui::home::has_poster_screen;
use crate::gui::permissions::{self, Permissions};
use crate::gui::stage::{stage, OtherScreen};
use crate::gui::widgets::{
    card, follow_focus, heading, note, plain_button, primary_button, scroll_page, switch_row,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Welcome,
    Screens,
    Poster,
    Automatic,
    Updates,
    Permissions,
    Finish,
}

#[derive(Debug, Clone)]
pub(super) struct Setup {
    step: Step,
    /// `None` where it cannot be offered.
    pub(super) start_at_login: Option<bool>,
    /// Decided once, so that a permission granted on the way does not remove the step under the user.
    asks_permissions: bool,
    prepared: bool,
}

impl Setup {
    pub(super) fn new(caps: &PlatformCapabilities) -> Self {
        Self {
            step: Step::Welcome,
            start_at_login: (!permissions::must_move_to_applications()).then_some(true),
            asks_permissions: Permissions::read(caps).needs_setup(),
            prepared: false,
        }
    }

    fn steps(&self) -> Vec<Step> {
        let mut steps = vec![
            Step::Welcome,
            Step::Screens,
            Step::Poster,
            Step::Automatic,
            Step::Updates,
        ];
        if self.asks_permissions {
            steps.push(Step::Permissions);
        }
        steps.push(Step::Finish);
        steps
    }
}

impl SettingsApp {
    /// Shows the current step. Returns the setup while it goes on.
    pub(super) fn setup_view(&mut self, mut setup: Setup, ctx: &egui::Context) -> Option<Setup> {
        let (p, lang) = (self.palette, self.lang);
        if !setup.prepared {
            setup.prepared = true;
            if is_first_start(&self.config_path) {
                self.fit_example_settings();
            }
        }
        let steps = setup.steps();
        let at = steps.iter().position(|s| *s == setup.step).unwrap_or(0);
        let mut done = false;

        egui::TopBottomPanel::bottom("setup_buttons")
            .frame(
                Frame::none()
                    .fill(p.surface)
                    .inner_margin(Margin::symmetric(28.0, 16.0)),
            )
            .show(ctx, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let next = match setup.step {
                        Step::Welcome => lang.t("Kuruluma başla", "Start the setup"),
                        Step::Finish => lang.t("Kurulumu bitir", "Finish the setup"),
                        _ => lang.t("Devam", "Continue"),
                    };
                    if primary_button(ui, p, next).clicked() {
                        if setup.step == Step::Updates {
                            self.save_update_choices(ctx);
                        }
                        match steps.get(at + 1) {
                            Some(step) => setup.step = *step,
                            None => done = self.finish_setup(&setup, ctx),
                        }
                    }
                    if at > 0 {
                        if plain_button(ui, lang.t("Geri", "Back")).clicked() {
                            setup.step = steps[at - 1];
                        }
                    } else if plain_button(ui, lang.t("Şimdi değil", "Not now")).clicked() {
                        self.leave_setup(ctx);
                        done = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        progress(ui, self, at + 1, steps.len());
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(p.canvas)
                    .inner_margin(Margin::symmetric(28.0, 0.0)),
            )
            .show(ctx, |ui| {
                scroll_page(ui)
                    .id_salt(("setup", at))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let width = ui.available_width().min(720.0);
                        let side = (ui.available_width() - width) / 2.0;
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(side);
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.add_space(28.0);
                                match setup.step {
                                    Step::Welcome => self.setup_welcome(ui, ctx),
                                    Step::Screens => self.setup_screens(ui),
                                    Step::Poster => self.setup_poster(ui, ctx),
                                    Step::Automatic => self.setup_automatic(ui, ctx),
                                    Step::Updates => {
                                        title(ui, self, lang.t("Güncellemeler", "Updates"),
                                            lang.t("Bu iki seçimi daha sonra Ayarlar'dan değiştirebilirsiniz.",
                                                "You can change both choices later in Settings."));
                                        card(ui, p, |ui| self.update_choices(ui, true));
                                    }
                                    Step::Permissions => self.setup_permissions(ui, ctx),
                                    Step::Finish => self.setup_finish(ui, &mut setup),
                                }
                                follow_focus(ui);
                                ui.add_space(72.0);
                            });
                        });
                    });
            });
        if done {
            self.page = Page::Home;
            self.show_app_picker = false;
            return None;
        }
        Some(setup)
    }

    fn fit_example_settings(&mut self) {
        // They name programs that most computers do not have.
        self.config.triggers.processes.clear();
        // A poster that lies behind the windows leaves the menu bar, the Dock, the taskbar and every
        // window in view.
        self.config.poster.protection_mode = ProtectionMode::Strict;
    }

    /// Keeps the settings as they were. A file is written so that the setup does not come up again.
    fn leave_setup(&mut self, ctx: &egui::Context) {
        self.config = self.saved_config.clone();
        if is_first_start(&self.config_path) {
            self.fit_example_settings();
            if let Err(err) = self.config.save(&self.config_path) {
                self.tell_error(
                    self.lang
                        .t("Ayarlar kaydedilemedi.", "The settings could not be saved."),
                    Some(err.to_string()),
                );
            }
        }
        self.apply_look(ctx);
        self.mark_preview_dirty();
    }

    fn setup_welcome(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        title(
            ui,
            self,
            lang.t("Perdeon'a hoş geldiniz", "Welcome to Perdeon"),
            lang.t(
                "Perdeon, karşınızdakilere bakan ekranda sizin seçtiğiniz bir poster gösterir. Kendi ekranınızı yalnızca siz istediğinizde görürler.",
                "Perdeon shows a poster of your choice on the screen that faces other people. They see your own screen only when you want them to.",
            ),
        );
        let screens = self.screen_list();
        let chosen = &self.config.poster;
        let poster = if chosen.background.is_empty() && chosen.logo.is_none() {
            OtherScreen::Example
        } else {
            self.poster_picture()
        };
        stage(ui, p, lang, &screens, poster, 260.0);
        ui.add_space(12.0);
        note(
            ui,
            p,
            lang.t(
                "Birkaç kısa adımda ekranlarınızı ve posterinizi ayarlayacağız. Hepsini sonradan değiştirebilirsiniz.",
                "A few short steps set up your screens and your poster. You can change everything later.",
            ),
        );
        ui.add_space(8.0);
        if self.language_choice(ui) {
            self.apply_look(ctx);
        }
    }

    fn setup_screens(&mut self, ui: &mut egui::Ui) {
        let (p, lang) = (self.palette, self.lang);
        let screens = self.screen_list();
        if !has_poster_screen(&screens) {
            title(
                ui,
                self,
                lang.t("İkinci ekranınızı bağlayın", "Connect your second screen"),
                lang.t(
                    "Şu anda tek ekran görüyoruz. Monitörünüzü, televizyonunuzu veya projektörünüzü bağlayıp açın; burada kendiliğinden belirir. Bilgisayarınız ekranı kopyalıyorsa görüntü ayarlarından “genişlet”i seçin.",
                    "We see only one screen right now. Connect your monitor, TV or projector and turn it on. It appears here automatically. If your computer duplicates the screen, choose “extend” in its display settings.",
                ),
            );
            stage(ui, p, lang, &screens, self.poster_picture(), 260.0);
            ui.add_space(12.0);
            note(
                ui,
                p,
                lang.t(
                    "İkinci ekran şimdi yanınızda değilse devam edebilirsiniz. Perdeon onu bağladığınızda tanır.",
                    "You can continue without it. Perdeon recognises the second screen when you connect it.",
                ),
            );
            return;
        }
        title(
            ui,
            self,
            lang.t("Hangi ekranı siz kullanıyorsunuz?", "Which screen do you use?"),
            lang.t(
                "Diğer ekranda posteriniz görünecek. Ekranlarınız masanızdaki sırayla gösteriliyor.",
                "The other screen will show your poster. Your screens are shown in the order they stand on your desk.",
            ),
        );
        stage(ui, p, lang, &screens, self.poster_picture(), 260.0);
        ui.add_space(12.0);
        card(ui, p, |ui| self.screen_roles(ui));
    }

    fn setup_poster(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang;
        title(
            ui,
            self,
            lang.t(
                "Karşı ekranda ne görünsün?",
                "What should the other screen show?",
            ),
            if !super::only_window::on_wayland() {
                lang.t(
                    "Hazır posterlerden birini seçin veya bu pencereye bir resim ya da video sürükleyin.",
                    "Choose a built-in poster or drag a picture or video onto this window.",
                )
            } else {
                lang.t(
                    "Hazır poster, resim, video veya düz renk seçin.",
                    "Choose a built-in poster, picture, video or plain color.",
                )
            },
        );
        self.poster_preview(ui, 240.0);
        ui.add_space(12.0);
        self.poster_controls(ui, ctx);
    }

    fn setup_automatic(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        title(
            ui,
            self,
            lang.t(
                "Ekranınız kendiliğinden paylaşılsın mı?",
                "Share your screen automatically?",
            ),
            lang.t(
                "Örneğin sunum programınız açılınca paylaşılıp kapanınca postere dönebilir. Uygulama eklemezseniz paylaşımı her zaman siz başlatırsınız.",
                "For example while your presentation app is open. The poster returns when you close it. If you add no app, you always start sharing yourself.",
            ),
        );
        if let Some(problem) = self.sharing_problem() {
            card(ui, p, |ui| {
                ui.label(problem);
            });
            return;
        }
        self.show_app_picker = true;
        card(ui, p, |ui| self.app_list(ui, ctx));
    }

    fn setup_permissions(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        title(
            ui,
            self,
            lang.t("Son bir izin", "One last permission"),
            lang.t(
                "Şimdi vermek istemezseniz devam edin. Sonradan Ayarlar sayfasından verebilirsiniz.",
                "Continue if you do not want to allow it now. You can do it later on the Settings page.",
            ),
        );
        card(ui, p, |ui| self.permission_rows(ui, ctx));
    }

    fn setup_finish(&mut self, ui: &mut egui::Ui, setup: &mut Setup) {
        let (p, lang) = (self.palette, self.lang);
        let screens = self.screen_list();
        let explanation = if self.waits_for_extension() {
            lang.t(
                "GNOME eklentisi kurulup oturum yeniden açıldığında karşı ekran böyle görünecek.",
                "This is how the other screen will look once the GNOME extension is installed and you have signed in again.",
            )
        } else if has_poster_screen(&screens) {
            lang.t(
                "Kurulumu bitirdiğinizde karşı ekran böyle görünecek.",
                "This is how the other screen will look when you finish.",
            )
        } else {
            lang.t(
                "İkinci ekranı bağladığınızda posteriniz kendiliğinden görünecek.",
                "Your poster appears automatically when you connect the second screen.",
            )
        };
        let text = lang.t("Her şey hazır", "Everything is ready");
        title(ui, self, text, explanation);
        stage(ui, p, lang, &screens, self.poster_picture(), 260.0);
        ui.add_space(12.0);
        card(ui, p, |ui| {
            let Some(on) = setup.start_at_login else {
                note(
                    ui,
                    p,
                    lang.t(
                        "Perdeon şu anda indirilen dosyanın içinden çalışıyor. Kalıcı olması için onu Uygulamalar klasörüne taşıyın.",
                        "Perdeon is running from inside the download. Move it into the Applications folder to keep it.",
                    ),
                );
                return;
            };
            if switch_row(
                ui,
                p,
                on,
                true,
                lang.t(
                    "Bilgisayar açılınca Perdeon da açılsın",
                    "Start Perdeon with the computer",
                ),
                lang.t(
                    "Posteriniz siz bir şey yapmadan yerini alır.",
                    "Your poster is there without a click.",
                ),
            ) {
                setup.start_at_login = Some(!on);
            }
        });
        ui.add_space(12.0);
        note(
            ui,
            p,
            lang.t(
                "Ekranınızı paylaşmak istediğinizde Perdeon'u açıp “Ekranımı paylaş”a basmanız yeter.",
                "To share your screen, open Perdeon and choose “Share my screen”.",
            ),
        );
    }

    /// Settings that follow from the answers.
    pub(super) fn settle_setup(&mut self) {
        if self.capabilities.system_tray.state != CapabilityState::Unsupported {
            self.config.ui.tray = true;
        }
    }
}

fn title(ui: &mut egui::Ui, app: &SettingsApp, text: &str, explanation: &str) {
    let p = app.palette;
    heading(ui, p, 26.0, text);
    ui.label(
        RichText::new(explanation)
            .size(15.0)
            .color(p.text_secondary),
    );
    ui.add_space(12.0);
}

/// How far the setup is, in words and as a bar.
fn progress(ui: &mut egui::Ui, app: &SettingsApp, step: usize, of: usize) {
    let p = app.palette;
    note(
        ui,
        p,
        &format!("{} {step} / {of}", app.lang.t("Adım", "Step")),
    );
    let width = (ui.available_width() - 8.0).min(160.0);
    if width < 40.0 {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 4.0), Sense::hover());
    let mut done = rect;
    done.set_width(width * step as f32 / of as f32);
    ui.painter()
        .rect_filled(rect, Rounding::same(2.0), p.border);
    ui.painter()
        .rect_filled(done, Rounding::same(2.0), p.accent);
}
