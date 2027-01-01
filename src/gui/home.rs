//! The main page: what the other screen shows, and the three ways to change it.

use eframe::egui::{
    self, pos2, vec2, Color32, FontId, Frame, Margin, Rect, Response, RichText, Rounding, Sense,
    Stroke, Vec2, WidgetInfo, WidgetType,
};

use crate::config::AutomationPolicy;
use crate::core::capabilities::{CapabilityState, DisplayServerKind};
use crate::core::types::{EffectiveMode, RequestedMode};
use crate::gui::app::{FilePickTarget, Page, SettingsApp};
use crate::gui::i18n::Lang;
use crate::gui::permissions::{self, GnomeExtension};
use crate::gui::screens::{Role, Screen};
use crate::gui::stage::{stage, OtherScreen};
use crate::gui::theme::Palette;
use crate::gui::widgets::{focus_ring, heading, heading_font, note, plain_button, primary_button};

/// What a button beside a problem does.
#[derive(Clone, Copy)]
enum Fix {
    None,
    ChoosePicture,
    ChooseScreens,
    InstallGnomeExtension,
    SignOut,
    AllowPointer,
    Retry,
    SwitchScreenOn,
    ShareNow,
}

struct Hint {
    text: String,
    fix: Fix,
    button: &'static str,
}

impl SettingsApp {
    /// The mode the user is in. Automatic switching without any app is just the poster.
    fn current_mode(&self) -> Option<RequestedMode> {
        if let Some((mode, _)) = self.wanted_mode {
            return Some(mode);
        }
        let status = self.daemon_status.as_ref()?;
        Some(if status.auto && self.config.shares_by_itself() {
            RequestedMode::Auto
        } else if status.mode == EffectiveMode::Mirror {
            RequestedMode::Mirror
        } else {
            RequestedMode::Poster
        })
    }

    /// The second screen is plugged in, but switched off in the display settings of the system.
    fn poster_screen_is_off(&self) -> bool {
        self.daemon_status.as_ref().is_some_and(|status| {
            let mut screens = status
                .poster_outputs
                .iter()
                .filter(|o| o.connected)
                .peekable();
            screens.peek().is_some() && screens.all(|o| o.geometry.is_none())
        })
    }

    /// GNOME shows the poster only with the extension.
    pub(super) fn waits_for_extension(&self) -> bool {
        matches!(
            self.permissions.gnome,
            Some(GnomeExtension::Missing | GnomeExtension::AfterLogin)
        )
    }

    pub(super) fn other_screen(&self) -> OtherScreen<'_> {
        if self.poster_screen_is_off() {
            return OtherScreen::Off;
        }
        match self.daemon_status.as_ref().map(|s| s.mode) {
            None => OtherScreen::Off,
            Some(EffectiveMode::Mirror) => OtherScreen::Shared,
            Some(EffectiveMode::Poster) if self.waits_for_extension() => OtherScreen::Off,
            Some(EffectiveMode::Poster) => self.poster_picture(),
        }
    }

    pub(super) fn poster_picture(&self) -> OtherScreen<'_> {
        let c = self.config.poster.background_color;
        OtherScreen::Poster(
            self.preview_texture.as_ref(),
            Color32::from_rgb(c.r, c.g, c.b),
        )
    }

    pub(super) fn home_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.initial_update_choices(ui, ctx);
        let (p, lang) = (self.palette, self.lang);
        let screens = self.screen_list();
        let (title, explanation) = self.headline(screens.len());
        heading(ui, p, 26.0, title);
        ui.label(
            RichText::new(explanation)
                .size(15.0)
                .color(p.text_secondary),
        );
        ui.add_space(6.0);

        if self.daemon_status.is_none() && self.starting.is_none() {
            if primary_button(ui, p, lang.t("Perdeon'u çalıştır", "Turn on Perdeon")).clicked()
            {
                self.run_service(ctx, None);
            }
            ui.add_space(6.0);
        }
        for hint in self.hints(&screens) {
            if hint_row(ui, p, &hint) {
                self.apply_fix(hint.fix, ctx);
            }
        }

        let height = (ctx.screen_rect().height() * 0.38).clamp(190.0, 300.0);
        stage(ui, p, lang, &screens, self.other_screen(), height);
        if screens.len() > 1 {
            note(ui, p, lang.exposure_warning());
        }
        ui.add_space(8.0);
        self.mode_tiles(ui, ctx);
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            if plain_button(ui, lang.t("Posteri değiştir", "Change the poster")).clicked() {
                self.go_to(Page::Poster, ctx);
            }
            if self.config.poster.logo.is_none()
                && plain_button(ui, lang.t("Logo ekle", "Add a logo")).clicked()
            {
                self.go_to(Page::Poster, ctx);
                self.open_file_picker(FilePickTarget::Logo, ctx);
            }
            if plain_button(
                ui,
                lang.t("Otomatik geçişi ayarla", "Set up automatic switching"),
            )
            .clicked()
            {
                self.go_to(Page::Automatic, ctx);
            }
        });
        ui.add_space(8.0);
        note(ui, p, self.closing_note());
    }

    fn headline(&self, screens: usize) -> (&'static str, String) {
        let lang = self.lang;
        let Some(status) = &self.daemon_status else {
            return if self.starting.is_some() {
                (
                    lang.t("Perdeon açılıyor", "Perdeon is starting"),
                    lang.t("Bu birkaç saniye sürer.", "This takes a few seconds.")
                        .to_owned(),
                )
            } else {
                (
                    lang.t("Perdeon kapalı", "Perdeon is off"),
                    lang.t(
                        "Karşı ekranda poster gösterilmiyor. Çalıştırdığınızda posteriniz geri gelir.",
                        "The other screen shows no poster. Turn Perdeon on to bring it back.",
                    )
                    .to_owned(),
                )
            };
        };
        if screens == 1 {
            return (
                lang.t("İkinci ekran bağlı değil", "No second screen is connected"),
                lang.t(
                    "Bir monitör, televizyon veya projektör bağlayın. Perdeon onu kendiliğinden bulur ve posterinizi gösterir.",
                    "Connect a monitor, a TV or a projector. Perdeon finds it automatically and shows your poster on it.",
                )
                .to_owned(),
            );
        }
        if self.poster_screen_is_off() {
            return (
                lang.t("Karşı ekran kapalı", "The other screen is off"),
                lang.t(
                    "Ekran bağlı, ancak bilgisayarınızın görüntü ayarlarında kapatılmış.",
                    "The screen is connected, but switched off in the display settings of your computer.",
                )
                .to_owned(),
            );
        }
        if status.mode == EffectiveMode::Poster && self.waits_for_extension() {
            return (
                lang.t("Poster henüz görünmüyor", "The poster is not showing yet"),
                lang.t(
                    "Karşı ekran masaüstünüzün devamı. Oradaki pencereler ve bildirimler görünebilir.",
                    "The other screen extends your desktop. Windows and notifications on it may be visible.",
                )
                .to_owned(),
            );
        }
        let automatic = status.auto && self.config.shares_by_itself();
        match status.mode {
            EffectiveMode::Poster => (
                lang.t(
                    "Poster modu açık",
                    "Poster mode is on",
                ),
                if automatic {
                    let apps = self.app_sentence();
                    let asks = self.config.triggers.policy == AutomationPolicy::Confirm;
                    match (lang, asks) {
                        (Lang::Tr, false) => {
                            format!("{apps} açıldığında ekranınız kendiliğinden paylaşılır.")
                        }
                        (Lang::En, false) => {
                            format!("Your screen is shared automatically when {apps} opens.")
                        }
                        (Lang::Tr, true) => {
                            format!("{apps} açıldığında paylaşmadan önce size sorulur.")
                        }
                        (Lang::En, true) => {
                            format!("You are asked before sharing when {apps} opens.")
                        }
                    }
                } else {
                    lang.t(
                        "Paylaşmadan önce posterin doğru ekranda olduğunu kontrol edin.",
                        "Check that the poster is on the right screen before sharing.",
                    )
                    .to_owned()
                },
            ),
            EffectiveMode::Mirror => (
                lang.t("Ekranınız paylaşılıyor", "Your screen is being shared"),
                match status.active_triggers.first() {
                    Some(app) if automatic => {
                        let app = self.app_name(app);
                        match lang {
                            Lang::Tr => format!(
                                "{app} açık olduğu için karşı ekran sizin gördüğünüzü gösteriyor. Kapattığınızda poster geri gelir."
                            ),
                            Lang::En => format!(
                                "The other screen shows what you see because {app} is open. The poster returns when you close it."
                            ),
                        }
                    }
                    None if automatic => lang
                        .t(
                            "Uygulama kapandı. Poster birazdan geri geliyor.",
                            "The app was closed. The poster returns in a moment.",
                        )
                        .to_owned(),
                    _ => lang
                        .t(
                            "Karşı ekran sizin gördüğünüz her şeyi gösteriyor. Bitince “Poster göster”e basın.",
                            "The other screen shows everything you see. Choose “Show poster” when you are done.",
                        )
                        .to_owned(),
                },
            ),
        }
    }

    /// "PowerPoint veya Zoom", "PowerPoint, Zoom veya seçtiğiniz diğer 3 uygulama"
    fn app_sentence(&self) -> String {
        let lang = self.lang;
        let mut names: Vec<String> = Vec::new();
        for process in &self.config.triggers.processes {
            let name = self.app_name(process);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let or = lang.t("veya", "or");
        match names.as_slice() {
            [] => lang
                .t(
                    "Kurallarınıza uyan bir uygulama",
                    "an app that matches your rules",
                )
                .to_owned(),
            [one] => one.clone(),
            [one, two] => format!("{one} {or} {two}"),
            [one, two, rest @ ..] => match lang {
                Lang::Tr => format!("{one}, {two} veya seçtiğiniz diğer {} uygulama", rest.len()),
                Lang::En => format!("{one}, {two} or one of {} other apps", rest.len()),
            },
        }
    }

    fn hints(&self, screens: &[Screen]) -> Vec<Hint> {
        let lang = self.lang;
        let mut hints = Vec::new();
        let mut add = |text: &str, fix: Fix, button: &'static str| {
            hints.push(Hint {
                text: text.to_owned(),
                fix,
                button,
            });
        };
        let status = self.daemon_status.as_ref();
        if let Some(status) = status.filter(|s| s.pending_mirror_confirmation) {
            let question = match (status.active_triggers.first(), lang) {
                (Some(app), Lang::Tr) => {
                    format!("{} açıldı. Ekranınız paylaşılsın mı?", self.app_name(app))
                }
                (Some(app), Lang::En) => {
                    format!("{} has opened. Share your screen?", self.app_name(app))
                }
                (None, _) => lang
                    .t("Ekranınız paylaşılsın mı?", "Share your screen?")
                    .to_owned(),
            };
            add(
                &question,
                Fix::ShareNow,
                lang.t("Ekranımı paylaş", "Share my screen"),
            );
        }
        if permissions::must_move_to_applications() {
            add(
                lang.t(
                    "Perdeon şu anda indirilen dosyanın içinden çalışıyor. Kapatın, Uygulamalar klasörüne sürükleyin ve oradan açın.",
                    "Perdeon is running from inside the download. Quit it, drag it into the Applications folder and open it from there.",
                ),
                Fix::None,
                "",
            );
        }
        match self.permissions.gnome {
            Some(GnomeExtension::Missing) => add(
                lang.t(
                    "Masaüstünüz GNOME. Posterin görünmesi için küçük bir eklenti gerekiyor.",
                    "Your desktop is GNOME. It needs a small extension to show the poster.",
                ),
                Fix::InstallGnomeExtension,
                lang.t("Eklentiyi kur", "Install the extension"),
            ),
            Some(GnomeExtension::Outdated) => add(
                lang.t(
                    "Posteri gösteren GNOME eklentisinin yeni bir sürümü var.",
                    "There is a newer version of the GNOME extension that shows the poster.",
                ),
                Fix::InstallGnomeExtension,
                lang.t("Eklentiyi güncelle", "Update the extension"),
            ),
            Some(GnomeExtension::AfterLogin) => add(
                lang.t(
                    "Eklenti kuruldu. Posterin görünmesi için oturumu bir kez kapatıp açın.",
                    "The extension is installed. Sign out and in once to see the poster.",
                ),
                Fix::SignOut,
                lang.t("Oturumu kapat", "Sign out"),
            ),
            _ => {}
        }
        if self.strict_pointer_waits() && screens.len() > 1 {
            add(
                lang.t(
                    "Sıkı imleç koruması macOS izninizi bekliyor. O zamana kadar standart koruma çalışır.",
                    "The strict pointer guard waits for your permission in macOS. Until then the standard guard works.",
                ),
                Fix::AllowPointer,
                lang.t("İzin ver", "Allow"),
            );
        }
        if self.preview_error.is_some() {
            add(
                if self.config.poster.is_video() {
                    lang.t(
                        "Video önizlemesi açılamadı. Dosyayı ve video biçimini kontrol edin.",
                        "Cannot preview the video. Check the file and its format.",
                    )
                } else {
                    lang.t(
                    "Poster resminiz açılamıyor. Dosya taşınmış veya silinmiş olabilir.",
                    "Your poster picture cannot be opened. The file may have been moved or deleted.",
                )
                },
                Fix::ChoosePicture,
                lang.t("Dosya seç", "Choose a file"),
            );
        }
        let waits_for_extension = self.waits_for_extension();
        if let Some(status) = status {
            if status.review_primary && screens.len() > 1 {
                add(
                    lang.t(
                        "Ekran düzeni değişti ve sistem ana ekranı belirtmiyor. Paylaşmadan önce poster ekranını kontrol edin.",
                        "The layout changed and the system has no primary display. Check the poster screen before sharing.",
                    ),
                    Fix::ChooseScreens,
                    lang.t("Ekranları seç", "Choose screens"),
                );
            }
            if self.poster_screen_is_off() {
                add(
                    lang.t(
                        "Posterin görünmesi için ekranın açılması gerekiyor.",
                        "The screen has to be switched on to show the poster.",
                    ),
                    Fix::SwitchScreenOn,
                    lang.t("Ekranı aç", "Switch it on"),
                );
            } else if screens.len() > 1 && !status.missing_poster_outputs.is_empty() {
                add(
                    lang.t(
                        "Poster için seçtiğiniz ekran bağlı değil.",
                        "The screen you chose for the poster is not connected.",
                    ),
                    Fix::ChooseScreens,
                    lang.t("Ekranları seç", "Choose screens"),
                );
            } else if status.poster_error.is_some() && !waits_for_extension {
                add(
                    lang.t(
                        "Perdeon karşı ekranı tam olarak ayarlayamadı.",
                        "Perdeon could not set up the other screen completely.",
                    ),
                    Fix::Retry,
                    lang.t("Yeniden dene", "Try again"),
                );
            }
        }
        if self.topology.is_none() && self.topology_error.is_some() {
            add(
                lang.t(
                    "Bağlı ekranlar okunamadı.",
                    "The connected screens could not be read.",
                ),
                Fix::Retry,
                lang.t("Yeniden dene", "Try again"),
            );
        }
        hints
    }

    fn apply_fix(&mut self, fix: Fix, ctx: &egui::Context) {
        match fix {
            Fix::None => {}
            Fix::ChoosePicture => self.open_file_picker(FilePickTarget::Background, ctx),
            Fix::ChooseScreens => self.go_to(Page::Settings, ctx),
            Fix::InstallGnomeExtension => self.install_gnome_extension(ctx),
            Fix::SignOut => permissions::sign_out(),
            Fix::AllowPointer => self.ask_for_accessibility(ctx),
            Fix::Retry => {
                self.refresh_monitors();
                self.reload_service(ctx);
            }
            Fix::SwitchScreenOn => self.restart_service(ctx),
            Fix::ShareNow => self.confirm_sharing(ctx),
        }
    }

    /// Why the desktop cannot share the screen, or nothing if it can.
    pub(super) fn sharing_problem(&self) -> Option<&'static str> {
        (self.capabilities.mirroring.state == CapabilityState::Unsupported).then(|| {
            self.lang.t(
                "Kullandığınız masaüstü ekran paylaşımını desteklemiyor.",
                "The desktop you use does not support screen sharing.",
            )
        })
    }

    /// GNOME is left out: there the extension solves it.
    fn poster_problem(&self) -> Option<&'static str> {
        (self.capabilities.poster_surface.state == CapabilityState::Unsupported
            && self.capabilities.display_server != DisplayServerKind::WaylandMutter)
            .then(|| {
                self.lang.t(
                    "Kullandığınız masaüstü poster göstermeyi desteklemiyor.",
                    "The desktop you use does not support posters.",
                )
            })
    }

    fn mode_tiles(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let lang = self.lang;
        let sharing = self.sharing_problem();
        let poster = self.poster_problem();
        let tiles = [
            Tile {
                mode: RequestedMode::Poster,
                title: lang.t("Poster göster", "Show poster"),
                text: poster.unwrap_or(lang.t(
                    "Karşı ekrana poster koyar. Ekran kaydını engellemez.",
                    "Shows a poster on the other screen. It cannot block screen capture.",
                )),
                enabled: poster.is_none(),
            },
            Tile {
                mode: RequestedMode::Mirror,
                title: lang.t("Ekranımı paylaş", "Share my screen"),
                text: sharing.unwrap_or(lang.t(
                    "Karşı ekran, sizin ekranınızın aynısını gösterir.",
                    "The other screen shows the same as yours.",
                )),
                enabled: sharing.is_none(),
            },
            Tile {
                mode: RequestedMode::Auto,
                title: lang.t("Otomatik geçiş", "Switch automatically"),
                text: sharing.unwrap_or(lang.t(
                    "Seçtiğiniz bir uygulama açılınca paylaşır, kapanınca postere döner.",
                    "Shares while an app you choose is open, then returns to the poster.",
                )),
                enabled: sharing.is_none(),
            },
        ];
        match tile_row(ui, self.palette, &tiles, self.current_mode()) {
            Some(RequestedMode::Auto) => self.turn_on_automation(ctx),
            Some(mode) => self.choose_mode(mode, ctx),
            None => {}
        }
    }

    /// Automatic switching needs at least one app, so without one its page opens.
    pub(super) fn turn_on_automation(&mut self, ctx: &egui::Context) {
        if self.config.triggers.policy == AutomationPolicy::Disabled {
            self.config.triggers.policy = AutomationPolicy::Auto;
        }
        if self.config.shares_by_itself() {
            self.choose_mode(RequestedMode::Auto, ctx);
        } else {
            self.go_to(Page::Automatic, ctx);
            self.show_app_picker = true;
        }
    }

    fn closing_note(&self) -> &'static str {
        let lang = self.lang;
        if self.daemon_status.is_none() {
            return "";
        }
        if cfg!(target_os = "macos") {
            lang.t(
                "Bu pencereyi kapatabilirsiniz. Perdeon çalışmayı sürdürür ve menü çubuğundaki simgesinden yönetilir.",
                "You can close this window. Perdeon keeps running, and its menu bar icon controls it.",
            )
        } else if cfg!(windows) && self.config.ui.tray {
            // Windows 11 hides every new icon there until it is dragged out.
            lang.t(
                "Bu pencereyi kapatabilirsiniz. Perdeon çalışmayı sürdürür. Simgesi saatin yanındadır, görünmüyorsa oradaki küçük oka tıklayın.",
                "You can close this window. Perdeon keeps running. Its icon is next to the clock. If you do not see it, click the small arrow there.",
            )
        } else if self.config.ui.tray
            && self.capabilities.system_tray.state == CapabilityState::Supported
            // GNOME hides the icon unless an extension is installed.
            && self.capabilities.display_server != DisplayServerKind::WaylandMutter
        {
            lang.t(
                "Bu pencereyi kapatabilirsiniz. Perdeon çalışmayı sürdürür ve bildirim alanındaki simgesinden yönetilir.",
                "You can close this window. Perdeon keeps running, and its icon in the notification area controls it.",
            )
        } else {
            lang.t(
                "Bu pencereyi kapatabilirsiniz. Perdeon çalışmayı sürdürür. Değiştirmek için Perdeon'u yeniden açın.",
                "You can close this window. Perdeon keeps running. Open Perdeon again to change something.",
            )
        }
    }
}

fn hint_row(ui: &mut egui::Ui, p: Palette, hint: &Hint) -> bool {
    let mut clicked = false;
    Frame::none()
        .fill(p.surface)
        .stroke(Stroke::new(1.5_f32, p.status_warn))
        .rounding(Rounding::same(10.0))
        .inner_margin(Margin::symmetric(16.0, 12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&hint.text).size(14.0).color(p.text_primary));
                if !hint.button.is_empty() {
                    clicked = plain_button(ui, hint.button).clicked();
                }
            });
        });
    clicked
}

struct Tile {
    mode: RequestedMode,
    title: &'static str,
    text: &'static str,
    enabled: bool,
}

/// The three modes side by side, or below each other in a narrow window. They are equal choices, so
/// they look the same apart from the picture of what the two screens will show.
fn tile_row(
    ui: &mut egui::Ui,
    p: Palette,
    tiles: &[Tile; 3],
    current: Option<RequestedMode>,
) -> Option<RequestedMode> {
    const GAP: f32 = 12.0;
    const PAD: f32 = 14.0;
    const GLYPH: Vec2 = Vec2::new(66.0, 26.0);
    let available = ui.available_width();
    let stacked = available < 560.0;
    let width = if stacked {
        available
    } else {
        (available - 2.0 * GAP) / 3.0
    };
    let text_width = if stacked {
        // The tick stands at the right edge.
        width - 3.0 * PAD - GLYPH.x - 24.0
    } else {
        width - 2.0 * PAD
    };
    let laid_out: Vec<_> = tiles
        .iter()
        .map(|tile| {
            let color = if tile.enabled {
                p.text_primary
            } else {
                p.text_secondary
            };
            let title_font = FontId::new(16.0, heading_font());
            let text_font = FontId::proportional(13.0);
            let painter = ui.painter();
            (
                painter.layout(tile.title.to_owned(), title_font, color, text_width),
                painter.layout(
                    tile.text.to_owned(),
                    text_font,
                    p.text_secondary,
                    text_width,
                ),
            )
        })
        .collect();
    let text_height = laid_out
        .iter()
        .map(|(title, text)| title.size().y + 4.0 + text.size().y)
        .fold(0.0, f32::max);
    let height = if stacked {
        text_height + 2.0 * PAD
    } else {
        GLYPH.y + 12.0 + text_height + 2.0 * PAD
    };

    let mut picked = None;
    let mut draw = |ui: &mut egui::Ui| {
        for (tile, (title, text)) in tiles.iter().zip(&laid_out) {
            let selected = current == Some(tile.mode);
            let sense = if tile.enabled {
                Sense::click()
            } else {
                Sense::hover()
            };
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::RadioButton, tile.enabled, selected, tile.title)
            });
            tile_frame(ui, p, rect, &response, selected);
            let glyph = Rect::from_min_size(
                if stacked {
                    pos2(rect.left() + PAD, rect.center().y - GLYPH.y / 2.0)
                } else {
                    rect.min + vec2(PAD, PAD)
                },
                GLYPH,
            );
            mode_glyph(ui, p, glyph, tile.mode, tile.enabled);
            let text_at = if stacked {
                pos2(glyph.right() + PAD, rect.top() + PAD)
            } else {
                pos2(rect.left() + PAD, glyph.bottom() + 12.0)
            };
            let below_title = text_at + vec2(0.0, title.size().y + 4.0);
            ui.painter().galley(text_at, title.clone(), p.text_primary);
            ui.painter()
                .galley(below_title, text.clone(), p.text_secondary);
            if response.clicked() && !selected {
                picked = Some(tile.mode);
            }
        }
    };
    if stacked {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = GAP;
            draw(ui);
        });
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            draw(ui);
        });
    }
    picked
}

fn tile_frame(ui: &egui::Ui, p: Palette, rect: Rect, response: &Response, selected: bool) {
    let stroke = if selected {
        Stroke::new(2.5_f32, p.focus_ring)
    } else if response.hovered() && response.sense.click {
        Stroke::new(1.5_f32, p.text_secondary)
    } else {
        Stroke::new(1.0_f32, p.border)
    };
    ui.painter()
        .rect(rect, Rounding::same(10.0), p.surface, stroke);
    if selected {
        // A tick as well, so the choice does not depend on seeing the color.
        let center = pos2(rect.right() - 20.0, rect.top() + 20.0);
        ui.painter().circle_filled(center, 9.0, p.accent);
        ui.painter().add(egui::Shape::line(
            vec![
                center + vec2(-4.0, 0.0),
                center + vec2(-1.0, 3.5),
                center + vec2(4.5, -3.5),
            ],
            Stroke::new(2.0_f32, p.accent_text),
        ));
    }
    focus_ring(ui, response, p, 10.0);
}

/// Two small screens: the user's, and what the other one shows in this mode.
fn mode_glyph(ui: &egui::Ui, p: Palette, at: Rect, mode: RequestedMode, enabled: bool) {
    let painter = ui.painter();
    let line = if enabled { p.text_primary } else { p.border };
    let own = if enabled { p.accent } else { p.border };
    let size = vec2(30.0, 21.0);
    let mine = Rect::from_min_size(at.min, size);
    let other = Rect::from_min_size(pos2(at.right() - size.x, at.top()), size);
    for r in [mine, other] {
        painter.rect(
            r,
            Rounding::same(3.0),
            p.surface,
            Stroke::new(1.5_f32, line),
        );
        let foot = pos2(r.center().x, r.bottom() + 3.5);
        painter.line_segment(
            [foot - vec2(6.0, 0.0), foot + vec2(6.0, 0.0)],
            Stroke::new(2.0_f32, line),
        );
    }
    painter.rect_filled(mine.shrink(4.0), Rounding::same(1.0), own);
    let inner = other.shrink(4.0);
    let filled = |points: Vec<egui::Pos2>, color: Color32| {
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    };
    match mode {
        RequestedMode::Mirror => {
            painter.rect_filled(inner, Rounding::same(1.0), own);
        }
        // A hill, as on a framed picture.
        RequestedMode::Poster => filled(
            vec![
                inner.left_bottom(),
                pos2(inner.left() + inner.width() * 0.45, inner.top() + 2.0),
                inner.right_bottom(),
            ],
            line,
        ),
        // Half of the user's screen.
        RequestedMode::Auto => filled(
            vec![inner.right_top(), inner.right_bottom(), inner.left_bottom()],
            own,
        ),
    }
}

/// Whether a screen for the poster is there.
pub(super) fn has_poster_screen(screens: &[Screen]) -> bool {
    screens.iter().any(|s| s.role == Role::Poster)
}
