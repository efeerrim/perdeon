use image::{DynamicImage, Rgba, RgbaImage};
use perdeon::config::{
    FitMode, HexColor, LogoPosition, LogoWidth, PosterConfig, ProtectionMode, WindowMode,
};
use perdeon::poster::{compose_images, compose_poster, render_preview_to_file, ArtworkSignature};
use tempfile::TempDir;

fn base_poster_cfg(
    fit: FitMode,
    logo_position: LogoPosition,
    logo_width: LogoWidth,
) -> PosterConfig {
    PosterConfig {
        background: "unused.png".into(),
        logo: None,
        logo_width,
        logo_position,
        fit,
        background_color: HexColor {
            r: 0x10,
            g: 0x20,
            b: 0x30,
            a: 0xff,
        },
        window_mode: WindowMode::EwmhBelow,
        protection_mode: ProtectionMode::Standard,
        evacuate_windows: None,
        ..Default::default()
    }
}

#[test]
fn compose_fit_letterboxes_with_background_color_and_overlays_transparent_logo() {
    // Wide 200x50 red background
    let bg = DynamicImage::ImageRgba8(RgbaImage::from_pixel(200, 50, Rgba([200, 30, 30, 255])));

    // 40x40 logo: opaque green in center, fully transparent around edges
    let mut logo_img = RgbaImage::from_pixel(40, 40, Rgba([0, 0, 0, 0]));
    for y in 10..30 {
        for x in 10..30 {
            logo_img.put_pixel(x, y, Rgba([20, 220, 40, 255]));
        }
    }
    let logo = DynamicImage::ImageRgba8(logo_img);

    let cfg = base_poster_cfg(FitMode::Fit, LogoPosition::Center, LogoWidth::Percent(25.0));
    let out = compose_images(Some(&bg), Some(&logo), 400, 300, &cfg);
    assert_eq!(out.dimensions(), (400, 300));

    // Top-left corner is letterbox -> background_color (#102030)
    assert_eq!(out.get_pixel(5, 5).0, [0x10, 0x20, 0x30, 0xff]);
    // Inside fitted strip (outside logo) -> red background
    assert_eq!(out.get_pixel(10, 150).0, [200, 30, 30, 255]);
    // Dead center -> green logo
    let center = out.get_pixel(200, 150).0;
    assert!(
        center[1] > 180 && center[0] < 60,
        "expected green logo at center, got {center:?}"
    );
}

#[test]
fn compose_zoom_fills_entire_canvas_without_letterbox() {
    let bg = DynamicImage::ImageRgba8(RgbaImage::from_pixel(100, 200, Rgba([40, 90, 210, 255])));
    let cfg = base_poster_cfg(
        FitMode::Zoom,
        LogoPosition::BottomRight,
        LogoWidth::Pixels(64),
    );
    let out = compose_images(Some(&bg), None, 320, 180, &cfg);
    assert_eq!(out.dimensions(), (320, 180));
    // Corners must be covered by the blue background, not letterbox color
    assert_eq!(out.get_pixel(0, 0).0, [40, 90, 210, 255]);
    assert_eq!(out.get_pixel(319, 179).0, [40, 90, 210, 255]);
}

#[test]
fn compose_solid_background_curtain_without_image_file() {
    let cfg = base_poster_cfg(
        FitMode::Zoom,
        LogoPosition::Center,
        LogoWidth::Percent(24.0),
    );
    let out = compose_images(None, None, 320, 180, &cfg);
    assert_eq!(out.dimensions(), (320, 180));
    assert_eq!(out.get_pixel(0, 0).0, [0x10, 0x20, 0x30, 0xff]);
    assert_eq!(out.get_pixel(160, 90).0, [0x10, 0x20, 0x30, 0xff]);
}

#[test]
fn preview_renders_4k_png_cleanly_to_disk() {
    let dir = TempDir::new().unwrap();
    let bg_path = dir.path().join("bg.png");
    let logo_path = dir.path().join("logo.png");
    let out_path = dir.path().join("preview-4k.png");

    RgbaImage::from_pixel(320, 180, Rgba([24, 34, 48, 255]))
        .save(&bg_path)
        .unwrap();
    RgbaImage::from_pixel(120, 60, Rgba([245, 200, 60, 255]))
        .save(&logo_path)
        .unwrap();

    let cfg = PosterConfig {
        background: bg_path.display().to_string(),
        logo: Some(logo_path.display().to_string()),
        logo_width: LogoWidth::Percent(24.0),
        logo_position: LogoPosition::Center,
        fit: FitMode::Zoom,
        background_color: HexColor {
            r: 0x10,
            g: 0x10,
            b: 0x14,
            a: 0xff,
        },
        window_mode: WindowMode::EwmhBelow,
        protection_mode: ProtectionMode::Standard,
        evacuate_windows: None,
        ..Default::default()
    };

    render_preview_to_file(&cfg, 3840, 2160, &out_path).unwrap();
    let loaded = image::open(&out_path).unwrap().to_rgba8();
    assert_eq!(loaded.dimensions(), (3840, 2160));
    // Center pixel should be the amber logo
    let c = loaded.get_pixel(1920, 1080).0;
    assert!(
        c[0] > 220 && c[1] > 180,
        "expected amber logo at 4K center, got {c:?}"
    );
    // Corner pixel should be the dark slate background
    let corner = loaded.get_pixel(10, 10).0;
    assert_eq!(corner, [24, 34, 48, 255]);
}

/// ZPixmap is the X11 wire format; the Win32 DIB equivalent is covered in `platform_bridges_tests`.
#[cfg(target_os = "linux")]
#[test]
fn zpixmap_pixel_packing_supports_bgrx_and_msb_and_16bit() {
    use perdeon::x11::window::{rgba_to_x11_zpixmap, X11PixelFormat};

    let rgba = [0x11, 0x22, 0x33, 0xff];

    // Standard LSB 32bpp BGRX
    let bgrx = X11PixelFormat {
        depth: 24,
        bits_per_pixel: 32,
        lsb_first: true,
        red_mask: 0x00FF_0000,
        green_mask: 0x0000_FF00,
        blue_mask: 0x0000_00FF,
    };
    assert_eq!(
        rgba_to_x11_zpixmap(&rgba, &bgrx),
        vec![0x33, 0x22, 0x11, 0xFF]
    );

    // Big-endian 32bpp XRGB
    let msb = X11PixelFormat {
        depth: 24,
        bits_per_pixel: 32,
        lsb_first: false,
        red_mask: 0x00FF_0000,
        green_mask: 0x0000_FF00,
        blue_mask: 0x0000_00FF,
    };
    assert_eq!(
        rgba_to_x11_zpixmap(&rgba, &msb),
        vec![0x00, 0x11, 0x22, 0x33]
    );

    // 16-bit RGB565
    let rgb565 = X11PixelFormat {
        depth: 16,
        bits_per_pixel: 16,
        lsb_first: true,
        red_mask: 0xF800,
        green_mask: 0x07E0,
        blue_mask: 0x001F,
    };
    let white = [0xFF, 0xFF, 0xFF, 0xFF];
    assert_eq!(rgba_to_x11_zpixmap(&white, &rgb565), vec![0xFF, 0xFF]);
}

#[test]
fn a_missing_logo_does_not_cost_the_background_and_is_drawn_when_it_appears() {
    let dir = TempDir::new().unwrap();
    let background = dir.path().join("background.png");
    let logo = dir.path().join("logo.png");
    let picture = |color| RgbaImage::from_pixel(64, 36, Rgba(color));
    picture([200, 30, 30, 255]).save(&background).unwrap();
    let mut cfg = base_poster_cfg(
        FitMode::Zoom,
        LogoPosition::Center,
        LogoWidth::Percent(50.0),
    );
    cfg.background = background.display().to_string();
    cfg.logo = Some(logo.display().to_string());
    let center = |cfg: &PosterConfig| {
        let poster = compose_poster(64, 36, cfg, ArtworkSignature::capture(cfg)).unwrap();
        let at = (18 * 64 + 32) * 4;
        poster.rgba()[at..at + 3].to_vec()
    };

    let without = ArtworkSignature::capture(&cfg);
    assert_eq!(center(&cfg), [200, 30, 30]);
    picture([20, 220, 40, 255]).save(&logo).unwrap();
    let with = ArtworkSignature::capture(&cfg);
    assert_ne!(
        without, with,
        "the running daemon draws again when this changes"
    );
    assert_eq!(center(&cfg), [20, 220, 40]);
    // The file goes while the poster is being drawn. Drawn without it, the poster would stay so once
    // the file is back, because the signature is the same then.
    std::fs::remove_file(&logo).unwrap();
    assert!(compose_poster(400, 300, &cfg, with).is_err());
    assert!(compose_poster(400, 300, &cfg, without.clone()).is_ok());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        picture([20, 220, 40, 255]).save(&logo).unwrap();
        let with = ArtworkSignature::capture(&cfg);
        let set_mode = |mode| {
            std::fs::set_permissions(&logo, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        set_mode(0o000);
        // Root can read it all the same.
        if std::fs::File::open(&logo).is_err() {
            assert_eq!(ArtworkSignature::capture(&cfg), without);
            assert_eq!(center(&cfg), [200, 30, 30]);
        }
        set_mode(0o644);
        assert_eq!(ArtworkSignature::capture(&cfg), with);
    }
}

/// Opening a pipe waits for a writer, and a daemon waiting for that could not be stopped.
#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_a_picture_is_refused_at_once() {
    let dir = TempDir::new().unwrap();
    let pipe = dir.path().join("pipe.png");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let mut cfg = base_poster_cfg(
        FitMode::Zoom,
        LogoPosition::Center,
        LogoWidth::Percent(50.0),
    );
    cfg.background = pipe.display().to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let signature = ArtworkSignature::capture(&cfg);
        let _ = tx.send(compose_poster(64, 36, &cfg, signature).is_err());
    });
    assert_eq!(
        rx.recv_timeout(std::time::Duration::from_secs(10)),
        Ok(true)
    );
}
