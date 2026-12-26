//! Synthetic, high-contrast test poster that visibly says PERDEON TEST. No external assets.

use std::path::Path;

use anyhow::{Context, Result};
use image::{Rgb, RgbImage};

pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;

pub const BACKGROUND: Rgb<u8> = Rgb([16, 24, 64]);
pub const FRAME: Rgb<u8> = Rgb([255, 255, 255]);
const TEXT: Rgb<u8> = Rgb([255, 221, 0]);
const BARS: [Rgb<u8>; 6] = [
    Rgb([255, 130, 0]),
    Rgb([255, 221, 0]),
    Rgb([0, 200, 220]),
    Rgb([0, 180, 80]),
    Rgb([210, 40, 160]),
    Rgb([220, 40, 40]),
];

/// 5x7 glyph rows, most significant of the five bits on the left.
fn glyph(c: char) -> [u8; 7] {
    match c {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        _ => [0; 7],
    }
}

fn fill(img: &mut RgbImage, x: u32, y: u32, w: u32, h: u32, color: Rgb<u8>) {
    for py in y..(y + h).min(img.height()) {
        for px in x..(x + w).min(img.width()) {
            img.put_pixel(px, py, color);
        }
    }
}

fn centered_text(img: &mut RgbImage, text: &str, y: u32, scale: u32) {
    let columns = u32::try_from(text.chars().count()).unwrap_or(0) * 6 - 1;
    let mut x = (img.width().saturating_sub(columns * scale)) / 2;
    for c in text.chars() {
        for (row, bits) in (0u32..).zip(glyph(c)) {
            for col in (0..5u32).filter(|col| bits & (0x10 >> col) != 0) {
                fill(img, x + col * scale, y + row * scale, scale, scale, TEXT);
            }
        }
        x += 6 * scale;
    }
}

pub fn draw() -> RgbImage {
    let mut img = RgbImage::from_pixel(WIDTH, HEIGHT, BACKGROUND);
    let bar = WIDTH / 6;
    for (i, color) in (0u32..).zip(BARS) {
        fill(&mut img, i * bar, 0, bar, 150, color);
        fill(&mut img, i * bar, HEIGHT - 150, bar, 150, color);
    }
    // The frame touches every edge: a missing side means the picture was cropped or shifted.
    for (x, y, w, h) in [
        (0, 0, WIDTH, 12),
        (0, HEIGHT - 12, WIDTH, 12),
        (0, 0, 12, HEIGHT),
        (WIDTH - 12, 0, 12, HEIGHT),
    ] {
        fill(&mut img, x, y, w, h, FRAME);
    }
    centered_text(&mut img, "PERDEON TEST", 370, 24);
    centered_text(&mut img, "BU BIR TEST EKRANI", 660, 10);
    img
}

pub fn write(path: &Path) -> Result<()> {
    draw().save(path).context("write test poster")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_has_frame_background_and_text() {
        let img = draw();
        assert_eq!((img.width(), img.height()), (WIDTH, HEIGHT));
        assert_eq!(*img.get_pixel(0, 0), FRAME);
        assert_eq!(*img.get_pixel(WIDTH - 1, HEIGHT - 1), FRAME);
        assert_eq!(*img.get_pixel(60, HEIGHT / 2), BACKGROUND);
        let yellow = img
            .enumerate_pixels()
            .filter(|(_, y, p)| (300..800).contains(y) && **p == TEXT);
        assert!(yellow.count() > 50_000, "text must be large enough to read");
    }

    #[test]
    fn every_letter_on_the_card_has_a_glyph() {
        for c in "PERDEON TEST BU BIR TEST EKRANI"
            .chars()
            .filter(|c| *c != ' ')
        {
            assert_ne!(glyph(c), [0; 7], "missing glyph {c}");
        }
    }
}
