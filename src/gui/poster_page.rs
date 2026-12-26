//! The poster: a picture or a color, and a logo on top.

use eframe::egui::{
    self, pos2, vec2, Color32, Rect, RichText, Rounding, Sense, Stroke, Vec2, WidgetInfo,
    WidgetType,
};

use crate::config::{parse_hex_color, FitMode, HexColor, LogoPosition, LogoWidth};
use crate::gui::app::{FilePickTarget, SettingsApp};
use crate::gui::stage;
use crate::gui::theme::Palette;
use crate::gui::widgets::{
    card, choice, heading, note, plain_button, section_header, short_label, text_field,
};

const fn rgb(r: u8, g: u8, b: u8) -> HexColor {
    HexColor { r, g, b, a: 0xFF }
}

const COLORS: &[(HexColor, &str, &str)] = &[
    (rgb(0x10, 0x10, 0x14), "Siyah", "Black"),
    (rgb(0x1D, 0x2F, 0x38), "Petrol mavisi", "Petrol"),
    (rgb(0x0F, 0x17, 0x2A), "Lacivert", "Navy"),
    (rgb(0x1C, 0x19, 0x17), "Koyu kahve", "Dark brown"),
    (rgb(0x1B, 0x43, 0x32), "Koyu yeşil", "Dark green"),
    (rgb(0xF5, 0xF6, 0xF8), "Açık gri", "Light grey"),
];

impl SettingsApp {
    pub(super) fn poster_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        section_header(
            ui,
            p,
            "Poster",
            lang.t(
                "Karşı ekranda durmasını istediğiniz görüntü. Değişiklikler kendiliğinden kaydedilir.",
                "What the other screen shows. Changes are saved automatically.",
            ),
        );
        let height = (ctx.screen_rect().height() * 0.4).clamp(180.0, 340.0);
        self.poster_preview(ui, height);
        ui.add_space(12.0);
        self.poster_controls(ui, ctx);
        ui.add_space(12.0);
        self.more_poster_options(ui, ctx);
    }

    pub(super) fn poster_preview(&mut self, ui: &mut egui::Ui, height: f32) {
        let (p, lang) = (self.palette, self.lang);
        let (w, h) = self.target_preview_dims();
        stage::poster_alone(
            ui,
            p,
            lang,
            self.poster_picture(),
            vec2(w as f32, h as f32),
            height,
        );
        if let Some(err) = &self.preview_error {
            ui.label(
                RichText::new(lang.t(
                    "Bu resim açılamadı. Dosya taşınmış, silinmiş veya bozuk olabilir.",
                    "This picture could not be opened. The file may have been moved, deleted or damaged.",
                ))
                .color(p.status_err),
            )
            .on_hover_text(err);
        }
        self.take_dropped_picture(ui.ctx());
    }

    /// A picture dragged from the file manager.
    fn take_dropped_picture(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        let is_picture = |path: &std::path::PathBuf| {
            path.extension().is_some_and(|ext| {
                ["png", "jpg", "jpeg"].contains(&ext.to_string_lossy().to_lowercase().as_str())
            })
        };
        if let Some(path) = dropped.filter(is_picture) {
            self.use_background(&path);
        }
    }

    /// Picture, color and logo, for this page and for the setup.
    pub(super) fn poster_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        card(ui, p, |ui| {
            heading(ui, p, 15.0, lang.t("Arka plan", "Background"));
            let has_picture = !self.config.poster.background.is_empty();
            match choice(
                ui,
                p,
                has_picture,
                &[
                    (
                        true,
                        if has_picture {
                            lang.t("Resim", "Picture")
                        } else {
                            lang.t("Resim seç", "Choose a picture")
                        },
                    ),
                    (false, lang.t("Düz renk", "Plain color")),
                ],
            ) {
                Some(true) if self.last_background.is_empty() => {
                    self.open_file_picker(FilePickTarget::Background, ctx);
                }
                Some(true) => {
                    self.config.poster.background = self.last_background.clone();
                    self.mark_preview_dirty();
                }
                Some(false) => {
                    self.config.poster.background.clear();
                    self.mark_preview_dirty();
                }
                None => {}
            }
            ui.add_space(4.0);
            if has_picture {
                ui.horizontal_wrapped(|ui| {
                    if plain_button(ui, lang.t("Başka resim seç", "Choose another picture"))
                        .clicked()
                    {
                        self.open_file_picker(FilePickTarget::Background, ctx);
                    }
                    file_name(ui, p, &self.config.poster.background);
                });
                if let Some(fit) = choice(
                    ui,
                    p,
                    self.config.poster.fit,
                    &[
                        (FitMode::Zoom, lang.t("Ekranı doldur", "Fill the screen")),
                        (
                            FitMode::Fit,
                            lang.t("Resmin tamamı görünsün", "Show the whole picture"),
                        ),
                    ],
                ) {
                    self.config.poster.fit = fit;
                    self.mark_preview_dirty();
                }
            }
            if !has_picture || self.config.poster.fit != FitMode::Zoom {
                self.color_choice(ui, p);
            }
        });
        ui.add_space(12.0);
        card(ui, p, |ui| {
            heading(ui, p, 15.0, "Logo");
            if let Some(logo) = self.config.poster.logo.clone() {
                self.logo_controls(ui, ctx, &logo);
            } else {
                note(
                    ui,
                    p,
                    lang.t(
                        "İsterseniz posterin üzerine logonuzu koyun. Arka planı saydam bir PNG en iyi sonucu verir.",
                        "Put your logo on top of the poster if you like. A PNG with a transparent background looks best.",
                    ),
                );
                if plain_button(ui, lang.t("Logo ekle", "Add a logo")).clicked() {
                    self.open_file_picker(FilePickTarget::Logo, ctx);
                }
            }
        });
    }

    fn color_choice(&mut self, ui: &mut egui::Ui, p: Palette) {
        let lang = self.lang;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (color, tr, en) in COLORS {
                let name = lang.t(tr, en);
                let selected = self.config.poster.background_color == *color;
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                response.widget_info(|| {
                    WidgetInfo::selected(WidgetType::RadioButton, true, selected, name)
                });
                ui.painter().rect(
                    rect.shrink(3.0),
                    Rounding::same(6.0),
                    Color32::from_rgb(color.r, color.g, color.b),
                    Stroke::new(1.0_f32, p.text_secondary),
                );
                if selected {
                    ui.painter().rect_stroke(
                        rect,
                        Rounding::same(8.0),
                        Stroke::new(2.0_f32, p.focus_ring),
                    );
                }
                // Apart from the ring of the chosen color, so that both can be seen.
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        rect.expand(3.5),
                        Rounding::same(11.0),
                        Stroke::new(2.0_f32, p.focus_ring),
                    );
                }
                if response.on_hover_text(name).clicked() {
                    self.set_color(*color);
                }
            }
            let c = self.config.poster.background_color;
            let mut own = [c.r, c.g, c.b];
            if ui
                .color_edit_button_srgb(&mut own)
                .on_hover_text(lang.t("Başka bir renk", "Another color"))
                .changed()
            {
                self.set_color(rgb(own[0], own[1], own[2]));
            }
            note(ui, p, lang.t("Başka bir renk", "Another color"));
        });
    }

    fn set_color(&mut self, color: HexColor) {
        self.config.poster.background_color = color;
        self.hex_input = color.to_string();
        self.mark_preview_dirty();
    }

    fn logo_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, logo: &str) {
        let (p, lang) = (self.palette, self.lang);
        ui.horizontal_wrapped(|ui| {
            if plain_button(ui, lang.t("Başka logo seç", "Choose another logo")).clicked() {
                self.open_file_picker(FilePickTarget::Logo, ctx);
            }
            if plain_button(ui, lang.t("Logoyu kaldır", "Remove the logo")).clicked() {
                self.config.poster.logo = None;
                self.mark_preview_dirty();
            }
            file_name(ui, p, logo);
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                note(ui, p, lang.t("Logonun yeri", "Position of the logo"));
                self.position_picker(ui, p);
            });
            ui.add_space(24.0);
            ui.vertical(|ui| {
                note(ui, p, lang.t("Logonun boyutu", "Size of the logo"));
                let screen_width = f64::from(self.target_preview_dims().0.max(1));
                let mut percent = match self.config.poster.logo_width {
                    LogoWidth::Percent(percent) => percent,
                    LogoWidth::Pixels(px) => f64::from(px) / screen_width * 100.0,
                };
                let slider = egui::Slider::new(&mut percent, 5.0..=85.0)
                    .max_decimals(0)
                    .suffix(" %");
                if ui.add(slider).changed() {
                    self.config.poster.logo_width = LogoWidth::Percent(percent.round());
                    self.logo_width_is_px = false;
                    self.logo_width_val = percent.round() as f32;
                    self.mark_preview_dirty();
                }
            });
        });
    }

    /// A small screen with nine places for the logo.
    fn position_picker(&mut self, ui: &mut egui::Ui, p: Palette) {
        let lang = self.lang;
        let places = [
            (LogoPosition::TopLeft, "Sol üst", "Top left"),
            (LogoPosition::TopCenter, "Üst orta", "Top center"),
            (LogoPosition::TopRight, "Sağ üst", "Top right"),
            (LogoPosition::CenterLeft, "Sol orta", "Center left"),
            (LogoPosition::Center, "Tam orta", "Center"),
            (LogoPosition::CenterRight, "Sağ orta", "Center right"),
            (LogoPosition::BottomLeft, "Sol alt", "Bottom left"),
            (LogoPosition::BottomCenter, "Alt orta", "Bottom center"),
            (LogoPosition::BottomRight, "Sağ alt", "Bottom right"),
        ];
        let cell = vec2(52.0, 32.0);
        let (area, _) = ui.allocate_exact_size(cell * 3.0, Sense::hover());
        ui.painter().rect(
            area,
            Rounding::same(6.0),
            p.surface_subtle,
            Stroke::new(1.0_f32, p.text_secondary),
        );
        for (at, (place, tr, en)) in places.into_iter().enumerate() {
            let name = lang.t(tr, en);
            let rect = Rect::from_min_size(
                pos2(
                    area.left() + cell.x * (at % 3) as f32,
                    area.top() + cell.y * (at / 3) as f32,
                ),
                cell,
            )
            .shrink(3.0);
            let selected = self.config.poster.logo_position == place;
            let response = ui.interact(rect, ui.id().with(("logo place", at)), Sense::click());
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::RadioButton, true, selected, name)
            });
            let painter = ui.painter();
            if selected {
                painter.rect_filled(rect, Rounding::same(4.0), p.accent);
            } else if response.hovered() {
                painter.rect_filled(rect, Rounding::same(4.0), p.border);
            } else {
                painter.circle_filled(rect.center(), 2.5, p.text_secondary);
            }
            if response.has_focus() {
                painter.rect_stroke(
                    rect.expand(2.5),
                    Rounding::same(6.5),
                    Stroke::new(2.0_f32, p.focus_ring),
                );
            }
            if response.on_hover_text(name).clicked() {
                self.config.poster.logo_position = place;
                self.mark_preview_dirty();
            }
        }
    }

    /// Exact values, out of the way of everybody who does not need them.
    fn more_poster_options(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (p, lang) = (self.palette, self.lang);
        egui::CollapsingHeader::new(
            RichText::new(lang.t("Diğer seçenekler", "More options")).size(14.0),
        )
        .show(ui, |ui| {
            note(ui, p, lang.t("Resim dosyası", "Picture file"));
            let edit = text_field(&mut self.config.poster.background).desired_width(f32::INFINITY);
            if ui.add(edit).changed() {
                self.mark_preview_dirty();
            }
            note(ui, p, lang.t("Logo dosyası (PNG)", "Logo file (PNG)"));
            let mut logo = self.config.poster.logo.clone().unwrap_or_default();
            if ui
                .add(text_field(&mut logo).desired_width(f32::INFINITY))
                .changed()
            {
                self.config.poster.logo = (!logo.trim().is_empty()).then_some(logo);
                self.mark_preview_dirty();
            }
            note(
                ui,
                p,
                lang.t("Resmin yerleşimi", "Placement of the picture"),
            );
            if let Some(fit) = choice(
                ui,
                p,
                self.config.poster.fit,
                &[
                    (FitMode::Zoom, lang.t("Ekranı doldur", "Fill the screen")),
                    (FitMode::Fit, lang.t("Tamamı görünsün", "Show all of it")),
                    (FitMode::Stretch, lang.t("Esnet", "Stretch")),
                    (FitMode::Center, lang.t("Gerçek boyut", "Actual size")),
                ],
            ) {
                self.config.poster.fit = fit;
                self.mark_preview_dirty();
            }
            note(ui, p, lang.t("Arka plan rengi", "Background color"));
            let hex = text_field(&mut self.hex_input)
                .desired_width(100.0)
                .hint_text("#101014");
            if ui.add(hex).changed() {
                if let Ok(color) = parse_hex_color(&self.hex_input) {
                    self.config.poster.background_color = color;
                    self.mark_preview_dirty();
                }
            }
            note(ui, p, lang.t("Logo genişliği", "Logo width"));
            ui.horizontal_wrapped(|ui| {
                if let Some(is_px) = choice(
                    ui,
                    p,
                    self.logo_width_is_px,
                    &[
                        (false, lang.t("Yüzde", "Percent")),
                        (true, lang.t("Piksel", "Pixels")),
                    ],
                ) {
                    self.logo_width_is_px = is_px;
                    self.logo_width_val = if is_px { 640.0 } else { 24.0 };
                    self.take_logo_width();
                }
                let (range, suffix) = if self.logo_width_is_px {
                    (64.0..=2400.0, " px")
                } else {
                    (5.0..=85.0, " %")
                };
                let slider = egui::Slider::new(&mut self.logo_width_val, range)
                    .max_decimals(if self.logo_width_is_px { 0 } else { 3 })
                    .suffix(suffix);
                if ui.add(slider).changed() {
                    self.take_logo_width();
                }
            });
            if plain_button(
                ui,
                lang.t(
                    "Posteri resim olarak kaydet",
                    "Save the poster as a picture",
                ),
            )
            .clicked()
            {
                self.open_file_picker(FilePickTarget::ExportPreview, ctx);
            }
        });
    }

    fn take_logo_width(&mut self) {
        self.config.poster.logo_width = if self.logo_width_is_px {
            LogoWidth::Pixels(self.logo_width_val.round() as u32)
        } else {
            LogoWidth::Percent(f64::from(self.logo_width_val))
        };
        self.mark_preview_dirty();
    }
}

fn file_name(ui: &mut egui::Ui, p: Palette, path: &str) {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    short_label(ui, RichText::new(name).size(13.0).color(p.text_secondary)).on_hover_text(path);
}
