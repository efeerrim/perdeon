//! Reusable UI primitives following DESIGN.md tokens and WCAG AA contrast rules.

use std::path::Path;

use eframe::egui::{
    self, Color32, FontFamily, FontId, Frame, Margin, Response, RichText, Rounding, Sense, Stroke,
    Vec2, WidgetInfo, WidgetType,
};

use crate::core::capabilities::CapabilityState;
use crate::gui::i18n::Lang;
use crate::gui::theme::Palette;

/// Family with the semibold face. egui has no bold style of its own.
pub fn heading_font() -> FontFamily {
    FontFamily::Name("heading".into())
}

pub fn heading(ui: &mut egui::Ui, p: Palette, size: f32, text: &str) {
    ui.label(
        RichText::new(text)
            .font(FontId::new(size, heading_font()))
            .color(p.text_primary),
    );
}

/// Explanation in the quiet text color.
pub fn note(ui: &mut egui::Ui, p: Palette, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(p.text_secondary));
}

/// One line that ends with "…" where the room ends.
pub fn short_label(ui: &mut egui::Ui, text: RichText) -> Response {
    ui.add(egui::Label::new(text).truncate())
}

/// A page that scrolls. Dragging the page itself is for touch screens only:
/// the toolkit makes such a page a stop of the Tab key, one without a focus ring.
pub fn scroll_page(ui: &egui::Ui) -> egui::ScrollArea {
    egui::ScrollArea::vertical().drag_to_scroll(ui.input(|i| i.has_touch_screen()))
}

/// Brings the control that the Tab key has just reached into view. Call it at the end of a page.
pub fn follow_focus(ui: &egui::Ui) {
    let memory = egui::Id::new("last focus of the page");
    let focused = ui.memory(|m| m.focused());
    let before = ui
        .data(|d| d.get_temp::<Option<egui::Id>>(memory))
        .flatten();
    if focused == before {
        return;
    }
    ui.data_mut(|d| d.insert_temp(memory, focused));
    let Some(control) = focused.and_then(|id| ui.ctx().read_response(id)) else {
        return;
    };
    // The list of pages at the side has the focus too, but it does not scroll.
    let of_this_page = control.layer_id == ui.layer_id()
        && ui.clip_rect().x_range().contains(control.rect.center().x);
    if of_this_page {
        ui.scroll_to_rect(control.rect.expand(16.0), None);
    }
}

pub fn focus_ring(ui: &egui::Ui, response: &Response, p: Palette, rounding: f32) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            Rounding::same(rounding + 2.0),
            Stroke::new(2.0_f32, p.focus_ring),
        );
    }
}

/// The one action a screen is about.
pub fn primary_button(ui: &mut egui::Ui, p: Palette, label: &str) -> Response {
    let response = ui.add(
        egui::Button::new(
            RichText::new(label)
                .font(FontId::new(15.0, heading_font()))
                .color(p.accent_text),
        )
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(6.0))
        .min_size(Vec2::new(120.0, 40.0)),
    );
    if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            Rounding::same(6.0),
            Stroke::new(2.0_f32, p.accent_hover),
        );
    }
    focus_ring(ui, &response, p, 6.0);
    response
}

pub fn plain_button(ui: &mut egui::Ui, label: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(label).size(14.0)).min_size(Vec2::new(0.0, 36.0)))
}

/// A row with a switch at its end. The whole row reacts to a click.
pub fn switch_row(
    ui: &mut egui::Ui,
    p: Palette,
    on: bool,
    enabled: bool,
    title: &str,
    hint: &str,
) -> bool {
    const SWITCH: Vec2 = Vec2::new(42.0, 24.0);
    let width = ui.available_width();
    let text_width = (width - SWITCH.x - 24.0).max(80.0);
    let text_color = if enabled {
        p.text_primary
    } else {
        p.text_secondary
    };
    let title_text = ui.painter().layout(
        title.to_owned(),
        FontId::proportional(15.0),
        text_color,
        text_width,
    );
    let hint_text = ui.painter().layout(
        hint.to_owned(),
        FontId::proportional(13.0),
        p.text_secondary,
        text_width,
    );
    let hint_height = if hint.is_empty() {
        0.0
    } else {
        hint_text.size().y + 3.0
    };
    let height = (title_text.size().y + hint_height + 16.0).max(44.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, title));

    let painter = ui.painter();
    let text_height = title_text.size().y + hint_height;
    let text_top = egui::pos2(rect.left(), rect.center().y - text_height / 2.0);
    let title_height = title_text.size().y;
    painter.galley(text_top, title_text, text_color);
    if !hint.is_empty() {
        painter.galley(
            text_top + Vec2::new(0.0, title_height + 3.0),
            hint_text,
            p.text_secondary,
        );
    }

    let track = egui::Rect::from_center_size(
        egui::pos2(rect.right() - SWITCH.x / 2.0 - 2.0, rect.center().y),
        SWITCH,
    );
    let fill = match (on, enabled) {
        (true, true) => p.accent,
        (true, false) => p.border,
        (false, _) => p.surface_subtle,
    };
    painter.rect(
        track,
        Rounding::same(SWITCH.y / 2.0),
        fill,
        Stroke::new(
            if response.hovered() && enabled {
                1.5_f32
            } else {
                1.0
            },
            if on && enabled {
                p.accent
            } else {
                p.text_secondary
            },
        ),
    );
    let knob = egui::pos2(
        if on {
            track.right() - SWITCH.y / 2.0
        } else {
            track.left() + SWITCH.y / 2.0
        },
        track.center().y,
    );
    let knob_fill = if on { p.accent_text } else { p.text_secondary };
    painter.circle_filled(knob, if on { 8.5 } else { 7.0 }, knob_fill);
    if response.has_focus() {
        painter.rect_stroke(
            track.expand(3.0),
            Rounding::same(SWITCH.y / 2.0 + 3.0),
            Stroke::new(2.0_f32, p.focus_ring),
        );
    }
    response.clicked()
}

/// Buttons of which one is chosen. Returns the new choice.
pub fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    p: Palette,
    current: T,
    options: &[(T, &str)],
) -> Option<T> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (value, label) in options {
            let selected = *value == current;
            let response = seg_button(ui, label, selected, p);
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::RadioButton, true, selected, *label)
            });
            if response.clicked() && !selected {
                picked = Some(*value);
            }
        }
    });
    picked
}

pub fn separator(ui: &mut egui::Ui, p: Palette) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::ZERO, p.border);
    ui.add_space(4.0);
}

pub fn section_header(ui: &mut egui::Ui, p: Palette, title: &str, subtitle: &str) {
    heading(ui, p, 22.0, title);
    note(ui, p, subtitle);
    ui.add_space(14.0);
}

pub fn card(ui: &mut egui::Ui, p: Palette, body: impl FnOnce(&mut egui::Ui)) {
    Frame::none()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(10.0))
        .inner_margin(Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

pub fn status_chip(ui: &mut egui::Ui, dot_color: Color32, p: Palette, label: &str) {
    let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(dot.center(), 4.0, dot_color);
    ui.label(RichText::new(label).size(13.0).color(p.text_primary));
}

pub fn text_field(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text).margin(Margin::symmetric(8.0, 7.0))
}

pub fn capability_badge(ui: &mut egui::Ui, state: CapabilityState, p: Palette, lang: Lang) {
    let (dot, text) = match state {
        CapabilityState::Supported => (p.status_ok, lang.t("Destekleniyor", "Supported")),
        CapabilityState::Degraded => (p.status_warn, lang.t("Kısmi", "Degraded")),
        CapabilityState::PermissionRequired => {
            (p.status_warn, lang.t("İzin Gerekli", "Permission Required"))
        }
        CapabilityState::Unsupported => (p.status_err, lang.t("Desteklenmiyor", "Unsupported")),
    };
    status_chip(ui, dot, p, text);
}

pub fn seg_button(ui: &mut egui::Ui, label: &str, selected: bool, p: Palette) -> egui::Response {
    let fill = if selected { p.accent } else { p.surface_subtle };
    let fg = if selected {
        p.accent_text
    } else {
        p.text_primary
    };
    // Always a line, so that the size does not depend on the selection.
    let stroke = Stroke::new(1.0_f32, if selected { p.accent } else { p.border });
    let response = ui.add(
        egui::Button::new(RichText::new(label).color(fg).size(13.0))
            .fill(fill)
            .stroke(stroke)
            .rounding(Rounding::same(6.0))
            .min_size(Vec2::new(0.0, 32.0)),
    );
    focus_ring(ui, &response, p, 6.0);
    response
}

pub fn collapse_home(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home_path = Path::new(&home);
        if let Ok(rel) = path.strip_prefix(home_path) {
            return format!("~/{}", rel.display());
        }
    }
    path.display().to_string()
}

pub fn open_folder_in_file_manager(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(dir).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
}
