//! The picture of the user's screens on a desk, with what each of them shows right now.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Rect, Rounding, Sense, Stroke, TextureHandle, Vec2,
};

use crate::gui::i18n::Lang;
use crate::gui::screens::{Role, Screen};
use crate::gui::theme::Palette;
use crate::gui::widgets::heading_font;

/// What the poster screens show.
#[derive(Clone, Copy)]
pub enum OtherScreen<'a> {
    Poster(Option<&'a TextureHandle>, Color32),
    /// Stands for a poster while there is none.
    Example,
    /// The same picture as the user's screen.
    Shared,
    /// Perdeon is off, so the screen belongs to the desktop.
    Off,
}

const FRAME: f32 = 6.0;
const STAND: f32 = 16.0;
const LABELS: f32 = 44.0;
const GAP: f32 = 28.0;
/// Room for a readable name below a small screen.
const MIN_WIDTH: f32 = 96.0;

pub fn stage(
    ui: &mut egui::Ui,
    p: Palette,
    lang: Lang,
    screens: &[Screen],
    other: OtherScreen<'_>,
    height: f32,
) {
    // A single screen gets an empty place beside it, so that it is clear what is missing.
    let missing = screens.len() == 1;
    let places = screens.len() + usize::from(missing);
    let mut sizes: Vec<Vec2> = screens
        .iter()
        .map(|s| vec2(f32::from(s.width.max(1)), f32::from(s.height.max(1))))
        .collect();
    if missing {
        sizes.push(sizes[0]);
    }
    let around = LABELS + STAND + 28.0;
    let room = vec2(
        ui.available_width() - 32.0 - GAP * places.saturating_sub(1) as f32,
        height - around,
    );
    let tallest = sizes.iter().map(|s| s.y).fold(1.0, f32::max);
    let total = sizes.iter().map(|s| s.x).sum::<f32>().max(1.0);
    let scale = (room.y / tallest).min(room.x / total);
    // In a narrow window the width decides about the size, so less height is enough.
    let height = if screens.is_empty() {
        height
    } else {
        tallest * scale + around
    };

    let (area, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    response.widget_info(|| {
        let text = screens
            .iter()
            .map(|s| format!("{}: {}", s.label, role_name(lang, s.role)))
            .collect::<Vec<_>>()
            .join(", ");
        egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text)
    });
    let painter = ui.painter_at(area);
    painter.rect_filled(area, Rounding::same(10.0), p.surface_subtle);
    if screens.is_empty() {
        painter.text(
            area.center(),
            Align2::CENTER_CENTER,
            lang.t("Ekranlar aranıyor", "Looking for screens"),
            FontId::proportional(14.0),
            p.text_secondary,
        );
        return;
    }

    let sizes: Vec<Vec2> = sizes
        .iter()
        .map(|s| {
            vec2(
                (s.x * scale).max(MIN_WIDTH.min(room.x / places as f32)),
                s.y * scale,
            )
        })
        .collect();
    let used = sizes.iter().map(|s| s.x).sum::<f32>() + GAP * (places - 1) as f32;
    let desk = area.bottom() - LABELS - STAND - 12.0;
    let mut left = area.center().x - used / 2.0;
    for (at, size) in sizes.iter().enumerate() {
        let body = Rect::from_min_size(pos2(left, desk - size.y), *size);
        left += size.x + GAP;
        let Some(screen) = screens.get(at) else {
            empty_place(&painter, p, lang, body);
            continue;
        };
        monitor(ui, &painter, p, screen, other, body);
        let color = if screen.role == Role::Free {
            p.text_secondary
        } else {
            p.text_primary
        };
        let width = size.x + GAP - 8.0;
        let name = one_line(
            &painter,
            &screen.label,
            FontId::new(13.5, heading_font()),
            color,
            width,
        );
        let role = one_line(
            &painter,
            role_name(lang, screen.role),
            FontId::proportional(12.5),
            p.text_secondary,
            width,
        );
        let top = desk + STAND + 6.0;
        let center = body.center().x;
        let name_height = name.size().y;
        painter.galley(pos2(center - name.size().x / 2.0, top), name, color);
        painter.galley(
            pos2(center - role.size().x / 2.0, top + name_height + 2.0),
            role,
            p.text_secondary,
        );
    }
}

pub fn role_name(lang: Lang, role: Role) -> &'static str {
    match role {
        Role::Mine => lang.t("Sizin ekranınız", "Your screen"),
        Role::Poster => lang.t("Poster ekranı", "Poster screen"),
        Role::Free => lang.t("Perdeon dokunmuyor", "Not used by Perdeon"),
    }
}

fn one_line(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

fn monitor(
    ui: &egui::Ui,
    painter: &egui::Painter,
    p: Palette,
    screen: &Screen,
    other: OtherScreen<'_>,
    body: Rect,
) {
    let case = if p.dark {
        Color32::from_rgb(0x4A, 0x52, 0x63)
    } else {
        Color32::from_rgb(0x2E, 0x34, 0x40)
    };
    if screen.builtin {
        let base = Rect::from_min_size(
            pos2(body.left() - 10.0, body.bottom() + 2.0),
            vec2(body.width() + 20.0, 7.0),
        );
        painter.rect_filled(base, Rounding::same(3.0), case);
    } else {
        let center = body.center().x;
        let neck = Rect::from_center_size(
            pos2(center, body.bottom() + STAND / 2.0 - 2.0),
            vec2(14.0, STAND - 4.0),
        );
        painter.rect_filled(neck, Rounding::ZERO, case);
        let foot = Rect::from_center_size(
            pos2(center, body.bottom() + STAND - 3.0),
            vec2((body.width() * 0.34).clamp(36.0, 90.0), 5.0),
        );
        painter.rect_filled(foot, Rounding::same(2.0), case);
    }
    painter.rect_filled(body, Rounding::same(8.0), case);
    let glass = body.shrink(FRAME.min(body.width() / 12.0));
    match (screen.role, other) {
        (Role::Mine, _) | (Role::Poster, OtherScreen::Shared) => desktop(painter, p, glass, true),
        (Role::Poster, OtherScreen::Poster(Some(texture), _)) => {
            egui::Image::new(texture)
                .rounding(Rounding::same(3.0))
                .paint_at(ui, glass);
        }
        (Role::Poster, OtherScreen::Poster(None, color)) => {
            painter.rect_filled(glass, Rounding::same(3.0), color);
        }
        (Role::Poster, OtherScreen::Example) => example_poster(painter, glass),
        (Role::Free, _) | (Role::Poster, OtherScreen::Off) => desktop(painter, p, glass, false),
    }
}

/// Hills and a sun, as on a framed picture. The mode tile for the poster has the same hill.
fn example_poster(painter: &egui::Painter, glass: Rect) {
    let at = |x: f32, y: f32| glass.min + glass.size() * vec2(x, y);
    let hill = |points: [(f32, f32); 3], color: Color32| {
        let points = points.iter().map(|(x, y)| at(*x, *y)).collect();
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    };
    painter.rect_filled(
        glass,
        Rounding::same(3.0),
        Color32::from_rgb(0x1D, 0x2F, 0x38),
    );
    painter.circle_filled(
        at(0.74, 0.3),
        glass.height() * 0.11,
        Color32::from_rgb(0xF2, 0xC9, 0x6B),
    );
    hill(
        [(0.4, 1.0), (0.72, 0.52), (1.0, 1.0)],
        Color32::from_rgb(0x3F, 0x6B, 0x73),
    );
    hill(
        [(0.0, 1.0), (0.36, 0.38), (0.76, 1.0)],
        Color32::from_rgb(0x57, 0x8A, 0x8C),
    );
}

/// A desktop with a window on it. The user's screen has a window in the accent color, so a shared
/// screen is recognised by showing the same one.
fn desktop(painter: &egui::Painter, p: Palette, glass: Rect, own: bool) {
    let (wall, bar) = match (p.dark, own) {
        (false, true) => (Color32::from_rgb(0xD6, 0xE3, 0xFA), p.accent),
        (true, true) => (Color32::from_rgb(0x24, 0x34, 0x57), p.accent),
        (false, false) => (Color32::from_rgb(0xC9, 0xCE, 0xD8), Color32::TRANSPARENT),
        (true, false) => (Color32::from_rgb(0x2D, 0x32, 0x3D), Color32::TRANSPARENT),
    };
    painter.rect_filled(glass, Rounding::same(3.0), wall);
    if !own {
        return;
    }
    let window = Rect::from_center_size(glass.center(), glass.size() * vec2(0.6, 0.62));
    painter.rect_filled(window, Rounding::same(4.0), p.surface);
    let title = Rect::from_min_size(window.min, vec2(window.width(), window.height() * 0.2));
    painter.rect_filled(
        title,
        Rounding {
            nw: 4.0,
            ne: 4.0,
            sw: 0.0,
            se: 0.0,
        },
        bar,
    );
}

fn empty_place(painter: &egui::Painter, p: Palette, lang: Lang, body: Rect) {
    let corners = [
        body.left_top(),
        body.right_top(),
        body.right_bottom(),
        body.left_bottom(),
        body.left_top(),
    ];
    painter.extend(egui::Shape::dashed_line(
        &corners,
        Stroke::new(1.5_f32, p.text_secondary),
        6.0,
        5.0,
    ));
    let text = painter.layout(
        lang.t(
            "İkinci ekran buraya gelecek",
            "Your second screen goes here",
        )
        .to_owned(),
        FontId::proportional(13.0),
        p.text_secondary,
        body.width() - 20.0,
    );
    painter.galley(body.center() - text.size() / 2.0, text, p.text_secondary);
}

/// The poster on one large screen, with the proportions of the real one.
pub fn poster_alone(
    ui: &mut egui::Ui,
    p: Palette,
    lang: Lang,
    picture: OtherScreen<'_>,
    size: Vec2,
    height: f32,
) {
    let (area, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Label,
            true,
            lang.t("Poster önizlemesi", "Poster preview"),
        )
    });
    let painter = ui.painter_at(area);
    painter.rect_filled(area, Rounding::same(10.0), p.surface_subtle);
    let room = area.size() - vec2(32.0, STAND + 28.0);
    let scale = (room.x / size.x.max(1.0)).min(room.y / size.y.max(1.0));
    let body = Rect::from_min_size(
        pos2(area.center().x - size.x * scale / 2.0, area.top() + 14.0),
        size * scale,
    );
    let screen = Screen {
        id: String::new(),
        label: String::new(),
        width: 0,
        height: 0,
        builtin: false,
        role: Role::Poster,
    };
    monitor(ui, &painter, p, &screen, picture, body);
}
