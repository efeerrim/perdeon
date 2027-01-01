//! The whole catalogue travels in the binary. Preset IDs survive moves, exports and language changes.
use std::f32::consts::TAU;

use image::{DynamicImage, ImageResult, Rgba, RgbaImage};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Preset {
    Tide,
    Cove,
    Silk,
    Atrium,
    Oled,
    Aurora,
    Dusk,
}

impl Preset {
    pub const ALL: [Self; 7] = [
        Self::Tide,
        Self::Cove,
        Self::Silk,
        Self::Atrium,
        Self::Oled,
        Self::Aurora,
        Self::Dusk,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Tide => "perdeon:tide",
            Self::Cove => "perdeon:cove",
            Self::Silk => "perdeon:silk",
            Self::Atrium => "perdeon:atrium",
            Self::Oled => "perdeon:oled",
            Self::Aurora => "perdeon:aurora",
            Self::Dusk => "perdeon:dusk",
        }
    }

    pub fn lookup(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| id == p.id())
    }

    pub fn animated(self) -> bool {
        matches!(self, Self::Aurora | Self::Dusk)
    }

    pub fn still(self, thumb: bool) -> ImageResult<DynamicImage> {
        macro_rules! jpeg {
            ($name:literal) => {
                if thumb {
                    &include_bytes!(concat!("../assets/posters/", $name, "-small.jpg"))[..]
                } else {
                    &include_bytes!(concat!("../assets/posters/", $name, ".jpg"))[..]
                }
            };
        }
        let bytes = match self {
            Self::Tide => jpeg!("tide"),
            Self::Cove => jpeg!("cove"),
            Self::Silk => jpeg!("silk"),
            Self::Atrium => jpeg!("atrium"),
            Self::Oled => {
                return Ok(DynamicImage::ImageRgba8(RgbaImage::from_pixel(
                    1,
                    1,
                    Rgba([0, 0, 0, 255]),
                )))
            }
            Self::Aurora | Self::Dusk => {
                let (w, h) = if thumb { (192, 108) } else { (1920, 1080) };
                return Ok(DynamicImage::ImageRgba8(self.frame(w, h, 0.0)));
            }
        };
        image::load_from_memory(bytes)
    }

    /// One twelve-second cycle. Only integer harmonics of the phase occur at the seam.
    pub fn frame(self, width: u32, height: u32, seconds: f64) -> RgbaImage {
        let t = (seconds.rem_euclid(12.0) / 12.0) as f32 * TAU;
        let mut frame = RgbaImage::new(width, height);
        if width > 0 && height > 0 {
            match self {
                Self::Aurora => aurora(&mut frame, t),
                Self::Dusk => dusk(&mut frame, t),
                _ => frame.fill(0),
            }
        }
        frame
    }
}

type Rgb = [f32; 3];

fn mix(from: Rgb, to: Rgb, amount: f32) -> Rgb {
    let a = amount.clamp(0.0, 1.0);
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * a)
}

fn pixel(rgb: Rgb) -> [u8; 4] {
    [rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, 255]
}

// A curtain of light. Its height, colour and the fine vertical folds change only along x.
fn aurora(img: &mut RgbaImage, t: f32) {
    let (w, h) = img.dimensions();
    let rays: Vec<_> = (0..w)
        .map(|i| {
            let x = i as f32 / w as f32;
            let fold = x * 7.0 + 0.62 * (x * 5.0 - t).sin() + 0.18 * (x * 13.0 + t).sin();
            let lower =
                0.68 - 0.34 * x + 0.105 * (fold + 1.0).sin() + 0.035 * (fold * 2.7 + t).sin();
            let intensity = 0.69
                + 0.18 * (fold * 3.1 + t).sin()
                + 0.07 * (fold * 19.0 - t).cos()
                + 0.04 * (fold * 43.0 + t).sin()
                + 0.025 * (fold * 137.0 + t).sin();
            let color = mix(
                [49., 238., 190.],
                [110., 90., 254.],
                0.5 + 0.52 * (fold - 0.8 + t).cos(),
            );
            (lower, intensity, color)
        })
        .collect();
    for (row, line) in img.chunks_exact_mut(w as usize * 4).enumerate() {
        let y = row as f32 / h as f32;
        let sky = mix([4., 8., 27.], [19., 49., 74.], y);
        let sky = mix(sky, [2., 5., 17.], (y - 0.65) * 2.9);
        for (dst, &(lower, intensity, color)) in line.chunks_exact_mut(4).zip(&rays) {
            let d = lower - y;
            let falloff = if d < 0.0 { 1250.0 } else { 42.0 };
            let glow = intensity / (1.0 + falloff * d * d);
            let light = mix(sky, color, glow);
            let rim = 0.18 / (1.0 + 4200.0 * d * d);
            dst.copy_from_slice(&pixel(mix(light, [185., 255., 250.], rim)));
        }
    }
    // A repeatable night sky keeps the stars still when the lights pass.
    let mut seed = 1931u32;
    for _ in 0..(u64::from(w) * u64::from(h) / 2900) {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let x = seed % w;
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let y = seed % h;
        let star = img.get_pixel_mut(x, y);
        let brightness = ((seed >> 24) as u8).saturating_sub(100);
        for c in &mut star.0[..3] {
            *c = c.saturating_add(brightness);
        }
    }
}

// Screen-printed islands at dusk. The shorelines drift in parallax above the reflected sun.
fn dusk(img: &mut RgbaImage, t: f32) {
    let (w, h) = img.dimensions();
    let sun_y = 0.375 + 0.045 * t.sin();
    let aspect = w as f32 / h as f32;
    let columns: Vec<_> = (0..w)
        .map(|i| {
            let x = i as f32 / w as f32;
            let dx = (x - 0.64 - 0.012 * t.cos()) * aspect;
            let u = x + 0.015 * t.sin();
            let v = x + 0.027 * (t + 0.8).sin();
            let far =
                0.54 + 0.065 * (u * 11.0).cos() + 0.02 * (u * 22.0).cos() + 0.01 * (u * 60.0).sin();
            let near = 0.50 + 0.36 * v - 0.085 * (v * 8.0).cos()
                + 0.025 * (v * 25.0).sin()
                + 0.006 * (v * 72.0).cos();
            (dx, far, near)
        })
        .collect();
    for (row, line) in img.chunks_exact_mut(w as usize * 4).enumerate() {
        let y = row as f32 / h as f32;
        let dy = y - sun_y;
        if y < 0.60 {
            let sky = mix([78., 64., 123.], [248., 133., 110.], y * 2.5);
            let sky = mix(sky, [255., 196., 132.], (y - 0.34) * 3.9);
            for (dst, &(dx, far, near)) in line.chunks_exact_mut(4).zip(&columns) {
                let d = dx * dx + dy * dy;
                let sky = mix(sky, [255., 204., 136.], 1.0 / (1.0 + 25.0 * d));
                let sun = mix(sky, [255., 245., 201.], (0.0084 - d) * h as f32 * 4.8);
                let ridge = mix(sun, [172., 87., 111.], (y - far) * h as f32);
                dst.copy_from_slice(&pixel(mix(ridge, [59., 46., 87.], (y - near) * h as f32)));
            }
        } else {
            let z = (y - 0.60) * 2.5;
            let wave = (100.0 * z.sqrt() - t * 3.).sin() + 0.55 * (z * 213.0 - t * 2.).cos();
            let shift = z * 0.033 * (z * 305. + 2. * t).sin();
            let water = mix([225., 115., 104.], [32., 31., 71.], z + 0.034 * wave);
            let spread = 0.075 + 0.036 * wave + 0.048 * z;
            for (dst, &(dx, _, _)) in line.chunks_exact_mut(4).zip(&columns) {
                let glint =
                    ((spread - (dx + shift).abs()) * 150.0).clamp(0., 1.) * (0.6 + 0.35 * wave);
                let c = mix(water, [255., 221., 147.], glint * (1.0 - 0.92 * z));
                dst.copy_from_slice(&pixel(c));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalogue_is_self_contained() {
        for p in Preset::ALL {
            assert_eq!(Preset::lookup(p.id()), Some(p));
            assert!(p.still(true).is_ok());
            if p.animated() {
                let first = p.frame(181, 101, 0.);
                assert_eq!(first, p.frame(181, 101, 12.));
                assert_ne!(first, p.frame(181, 101, 3.));
                assert!(first.pixels().all(|px| px[3] == 255));
            } else {
                assert!(p.still(false).is_ok());
            }
        }
    }
}
