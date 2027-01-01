use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use image::imageops::{self, FilterType};
use image::{DynamicImage, Rgba, RgbaImage};
use thiserror::Error;
use tracing::{debug, warn};

use crate::config::{FitMode, HexColor, LogoPosition, PosterConfig};

#[derive(Debug, Error)]
pub enum PosterError {
    #[error("{0}")]
    Video(String),
    #[error("Invalid preset image: {0}")]
    Preset(image::ImageError),
    #[error("Arka plan görseli yüklenemedi ({path}): {source}")]
    LoadBackground {
        path: PathBuf,
        #[source]
        source: image::ImageError,
    },

    #[error("Logo görseli yüklenemedi ({path}): {source}")]
    LoadLogo {
        path: PathBuf,
        #[source]
        source: image::ImageError,
    },

    #[error("Önizleme görseli kaydedilemedi ({path}): {source}")]
    SavePreview {
        path: PathBuf,
        #[source]
        source: image::ImageError,
    },

    #[error("Geçersiz hedef poster boyutu: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
}

/// Arka plan/logo dosyalarının değişip değişmediğini tespit etmek için kullanılan hafif imza.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkSignature {
    pub preset: Option<crate::presets::Preset>,
    pub background_path: Option<PathBuf>,
    pub background_mtime: Option<SystemTime>,
    pub background_len: Option<u64>,
    pub logo_path: Option<PathBuf>,
    pub logo_mtime: Option<SystemTime>,
    pub logo_len: Option<u64>,
    pub fit: FitMode,
    pub logo_position: LogoPosition,
    pub logo_width_label: String,
    pub background_color: HexColor,
}

impl ArtworkSignature {
    pub fn capture(cfg: &PosterConfig) -> Self {
        let bg_path = cfg.background_path();
        let (bg_mtime, bg_len) = bg_path
            .as_deref()
            .filter(|path| !cfg.is_video() || crate::video::local_name(path))
            .map(file_stamp)
            .unwrap_or((None, None));
        let logo_path = cfg.logo_path();
        let (logo_mtime, logo_len) = logo_path.as_deref().map(file_stamp).unwrap_or((None, None));

        Self {
            preset: cfg.preset(),
            background_path: bg_path,
            background_mtime: bg_mtime,
            background_len: bg_len,
            logo_path,
            logo_mtime,
            logo_len,
            fit: cfg.fit,
            logo_position: cfg.logo_position,
            logo_width_label: cfg.logo_width.to_string(),
            background_color: cfg.background_color,
        }
    }
}

/// Opens a picture. Anything but a regular file is refused first, because opening a pipe blocks.
fn open_picture(path: &Path) -> io::Result<File> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    File::open(path)
}

/// Waits for as long as the file does not answer.
fn load_picture(path: &Path) -> Result<DynamicImage, image::ImageError> {
    open_picture(path)?;
    image::open(path)
}

type Stamp = (Option<SystemTime>, Option<u64>);

/// What is known about a picture file.
#[derive(Debug, Clone, Default)]
struct Picture {
    /// Empty while the file cannot be opened, so it counts as changed as soon as it can be drawn.
    stamp: Stamp,
    error: Option<(io::ErrorKind, String)>,
    /// Start of a look that has not come back.
    looking_since: Option<Instant>,
}

static PICTURES: Mutex<BTreeMap<PathBuf, Picture>> = Mutex::new(BTreeMap::new());
static LOOKED: Condvar = Condvar::new();

fn pictures() -> MutexGuard<'static, BTreeMap<PathBuf, Picture>> {
    PICTURES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Looks at a picture on a thread of its own: on a file server that has gone, a look can take
/// minutes or never come back. Waits until the look is `limit` old and then answers with what was
/// known before. A file gets no second look while one is under way, so at most one thread hangs.
fn look_at_picture(path: &Path, limit: Duration) -> Picture {
    look_with(path, limit, |path| open_picture(path)?.metadata())
}

fn look_with(
    path: &Path,
    limit: Duration,
    look: impl FnOnce(&Path) -> io::Result<fs::Metadata> + Send + 'static,
) -> Picture {
    let mut known = pictures();
    let picture = known.entry(path.to_path_buf()).or_default();
    let since = picture.looking_since.unwrap_or_else(Instant::now);
    if picture.looking_since.is_none() {
        let file = path.to_path_buf();
        let looking = thread::Builder::new().spawn(move || {
            let picture = match look(&file) {
                Ok(meta) => Picture {
                    stamp: (meta.modified().ok(), Some(meta.len())),
                    ..Picture::default()
                },
                Err(err) => Picture {
                    error: Some((err.kind(), err.to_string())),
                    ..Picture::default()
                },
            };
            pictures().insert(file, picture);
            LOOKED.notify_all();
        });
        match looking {
            Ok(_) => picture.looking_since = Some(since),
            Err(err) => picture.error = Some((err.kind(), err.to_string())),
        }
    }
    let rest = limit.saturating_sub(since.elapsed());
    let (known, _) = LOOKED
        .wait_timeout_while(known, rest, |known| known[path].looking_since.is_some())
        .unwrap_or_else(PoisonError::into_inner);
    known[path].clone()
}

/// Whether the daemon has to draw again. Asked every two seconds on the thread that also answers
/// clients, so a file that does not answer at once counts as unchanged.
fn file_stamp(path: &Path) -> Stamp {
    look_at_picture(path, Duration::from_millis(200)).stamp
}

/// How long a check waits. The clients give the daemon five seconds for an answer.
const LOOK_LIMIT: Duration = Duration::from_secs(2);

/// Checks that pictures can be read. One on a server that does not answer cannot, like a missing one.
pub(crate) fn check_pictures<const N: usize>(paths: [Option<&Path>; N]) -> [io::Result<()>; N] {
    // All looks start at once, so that slow files do not add up.
    for path in paths.into_iter().flatten() {
        look_at_picture(path, Duration::ZERO);
    }
    paths.map(|path| path.map_or(Ok(()), check_picture))
}

/// Checks that a picture can be read, see [`check_pictures`].
pub(crate) fn check_picture(path: &Path) -> io::Result<()> {
    let picture = look_at_picture(path, LOOK_LIMIT);
    match picture.error {
        _ if picture.looking_since.is_some() => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("no answer within {} s", LOOK_LIMIT.as_secs()),
        )),
        Some((kind, message)) => Err(io::Error::new(kind, message)),
        None => Ok(()),
    }
}

/// Oluşturulmuş poster tamponu ve kaynak dosya imzası.
#[derive(Debug)]
pub struct ComposedPoster {
    pub width: u32,
    pub height: u32,
    pub signature: ArtworkSignature,
    pub frame: Option<u64>,
    rgba: Vec<u8>,
}

impl ComposedPoster {
    pub(crate) fn from_frame(frame: RgbaImage, signature: ArtworkSignature) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            width: frame.width(),
            height: frame.height(),
            signature,
            frame: Some(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
            rgba: frame.into_raw(),
        }
    }

    pub fn from_signature_only(width: u32, height: u32, signature: ArtworkSignature) -> Self {
        Self {
            width,
            height,
            signature,
            frame: None,
            rgba: Vec::new(),
        }
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// X11 Pixmap'e aktarıldıktan sonra CPU RAM'ini geri verir (imza korunur).
    pub fn release_rgba_buffer(&mut self) {
        self.rgba = Vec::new();
    }
}

/// Yapılandırmadaki arka plan ve (varsa) saydam PNG logoyu hedef çözünürlükte
/// Lanczos3 filtresiyle birleştirir.
pub fn compose_poster(
    target_width: u32,
    target_height: u32,
    cfg: &PosterConfig,
    signature: ArtworkSignature,
) -> Result<ComposedPoster, PosterError> {
    if target_width == 0 || target_height == 0 {
        return Err(PosterError::InvalidDimensions {
            width: target_width,
            height: target_height,
        });
    }

    if cfg.is_video() || cfg.preset() == Some(crate::presets::Preset::Oled) {
        let mut frame = match cfg.preset() {
            Some(crate::presets::Preset::Oled) => {
                RgbaImage::from_pixel(target_width, target_height, Rgba([0, 0, 0, 255]))
            }
            Some(preset) => preset.frame(target_width, target_height, 0.0),
            None => {
                crate::video::preview(cfg, target_width, target_height)
                    .map_err(PosterError::Video)?
                    .0
            }
        };
        if let Some(logo) = Logo::load(cfg, target_width, target_height)? {
            logo.paint(&mut frame);
        }
        let mut poster = ComposedPoster::from_frame(frame, signature);
        poster.frame = None;
        return Ok(poster);
    }
    let bg_img = match (cfg.preset(), cfg.background_path()) {
        (Some(preset), _) => Some(preset.still(false).map_err(PosterError::Preset)?),
        (_, Some(path)) => Some(
            load_picture(&path).map_err(|source| PosterError::LoadBackground { path, source })?,
        ),
        (_, None) => None,
    };

    // Without its logo the poster is still worth showing. The signature changes when the file
    // appears, and that draws it again. If the signature knows the file already, it would not
    // change, so then there is no poster without it.
    let logo_path = cfg.logo_path().filter(|path| {
        let checked = if signature.logo_len.is_none() {
            check_picture(path)
        } else {
            Ok(())
        };
        if let Err(err) = &checked {
            warn!(logo = %path.display(), error = %err, "Logo okunamıyor; poster logosuz çiziliyor");
        }
        checked.is_ok()
    });
    let logo_img = match logo_path {
        Some(path) => {
            Some(load_picture(&path).map_err(|source| PosterError::LoadLogo { path, source })?)
        }
        None => None,
    };

    let canvas = compose_images(
        bg_img.as_ref(),
        logo_img.as_ref(),
        target_width,
        target_height,
        cfg,
    );

    debug!(
        width = target_width,
        height = target_height,
        fit = ?cfg.fit,
        has_logo = logo_img.is_some(),
        "Poster çalışma zamanında oluşturuldu (Lanczos3)"
    );

    Ok(ComposedPoster {
        width: target_width,
        height: target_height,
        signature,
        frame: None,
        rgba: canvas.into_raw(),
    })
}

/// Bellek içi `DynamicImage` girdileriyle saf poster birleştirme (birim testleri ve önizleme için).
pub fn compose_images(
    background: Option<&DynamicImage>,
    logo: Option<&DynamicImage>,
    target_width: u32,
    target_height: u32,
    cfg: &PosterConfig,
) -> RgbaImage {
    let bg_pixel = Rgba(cfg.background_color.rgba());
    let mut canvas = RgbaImage::from_pixel(target_width, target_height, bg_pixel);

    if let Some(bg_src) = background {
        let bg_rgba = bg_src.to_rgba8();
        let (src_w, src_h) = bg_rgba.dimensions();

        if src_w > 0 && src_h > 0 {
            match cfg.fit {
                FitMode::Zoom => {
                    // Cover: en-boy oranını koruyarak hedefi tamamen kapla ve ortadan kırp.
                    let scale = (f64::from(target_width) / f64::from(src_w))
                        .max(f64::from(target_height) / f64::from(src_h));
                    let scaled_w = (f64::from(src_w) * scale)
                        .ceil()
                        .max(f64::from(target_width)) as u32;
                    let scaled_h = (f64::from(src_h) * scale)
                        .ceil()
                        .max(f64::from(target_height)) as u32;
                    let resized =
                        imageops::resize(&bg_rgba, scaled_w, scaled_h, FilterType::Lanczos3);
                    let crop_x = (scaled_w.saturating_sub(target_width)) / 2;
                    let crop_y = (scaled_h.saturating_sub(target_height)) / 2;
                    let cropped =
                        imageops::crop_imm(&resized, crop_x, crop_y, target_width, target_height)
                            .to_image();
                    imageops::overlay(&mut canvas, &cropped, 0, 0);
                }
                FitMode::Fit => {
                    // Contain: en-boy oranını koruyarak içine sığdır, boşluklarda background_color kalsın.
                    let scale = (f64::from(target_width) / f64::from(src_w))
                        .min(f64::from(target_height) / f64::from(src_h));
                    let scaled_w =
                        ((f64::from(src_w) * scale).round() as u32).clamp(1, target_width);
                    let scaled_h =
                        ((f64::from(src_h) * scale).round() as u32).clamp(1, target_height);
                    let resized =
                        imageops::resize(&bg_rgba, scaled_w, scaled_h, FilterType::Lanczos3);
                    let offset_x = i64::from(target_width.saturating_sub(scaled_w) / 2);
                    let offset_y = i64::from(target_height.saturating_sub(scaled_h) / 2);
                    imageops::overlay(&mut canvas, &resized, offset_x, offset_y);
                }
                FitMode::Stretch => {
                    let resized = imageops::resize(
                        &bg_rgba,
                        target_width,
                        target_height,
                        FilterType::Lanczos3,
                    );
                    imageops::overlay(&mut canvas, &resized, 0, 0);
                }
                FitMode::Center => {
                    // 1:1 ölçekte ortala; taşarsa kırp.
                    let offset_x = (i64::from(target_width) - i64::from(src_w)) / 2;
                    let offset_y = (i64::from(target_height) - i64::from(src_h)) / 2;
                    imageops::overlay(&mut canvas, &bg_rgba, offset_x, offset_y);
                }
            }
        }
    }

    if let Some(logo) =
        logo.and_then(|src| Logo::scale(src.to_rgba8(), cfg, target_width, target_height))
    {
        logo.paint(&mut canvas);
    }
    canvas
}

/// Scaling a transparent logo can cost more than decoding a frame. Do it once per surface size.
pub(crate) struct Logo {
    picture: RgbaImage,
    x: i64,
    y: i64,
}

impl Logo {
    pub(crate) fn load(
        cfg: &PosterConfig,
        width: u32,
        height: u32,
    ) -> Result<Option<Self>, PosterError> {
        let Some(path) = cfg.logo_path() else {
            return Ok(None);
        };
        let logo = load_picture(&path).map_err(|source| PosterError::LoadLogo { path, source })?;
        Ok(Self::scale(logo.into_rgba8(), cfg, width, height))
    }

    pub(crate) fn paint(&self, frame: &mut RgbaImage) {
        imageops::overlay(frame, &self.picture, self.x, self.y);
    }

    fn scale(
        logo_rgba: RgbaImage,
        cfg: &PosterConfig,
        target_width: u32,
        target_height: u32,
    ) -> Option<Self> {
        let (lw, lh) = logo_rgba.dimensions();
        if lw > 0 && lh > 0 && target_width > 0 && target_height > 0 {
            let desired_w = cfg.logo_width.resolve(target_width).clamp(1, target_width);
            let mut scaled_w = desired_w;
            let mut scaled_h =
                ((f64::from(lh) * (f64::from(desired_w) / f64::from(lw))).round() as u32).max(1);

            // Çok dikey logolar hedef yüksekliği aşmasın.
            if scaled_h > target_height {
                let factor = f64::from(target_height) / f64::from(scaled_h);
                scaled_h = target_height;
                scaled_w = ((f64::from(scaled_w) * factor).round() as u32).clamp(1, target_width);
            }

            let resized_logo = if scaled_w == lw && scaled_h == lh {
                logo_rgba
            } else {
                imageops::resize(&logo_rgba, scaled_w, scaled_h, FilterType::Lanczos3)
            };

            let (lx, ly) = compute_logo_origin(
                target_width,
                target_height,
                scaled_w,
                scaled_h,
                cfg.logo_position,
            );
            return Some(Self {
                picture: resized_logo,
                x: lx,
                y: ly,
            });
        }
        None
    }
}

/// Logo yerleşim koordinatını hesaplar; kenar/köşe konumlarında %5 estetik boşluk bırakır.
pub fn compute_logo_origin(
    canvas_w: u32,
    canvas_h: u32,
    logo_w: u32,
    logo_h: u32,
    position: LogoPosition,
) -> (i64, i64) {
    let margin = ((f64::from(canvas_w.min(canvas_h)) * 0.05).round() as i64).max(16);
    let cw = i64::from(canvas_w);
    let ch = i64::from(canvas_h);
    let lw = i64::from(logo_w);
    let lh = i64::from(logo_h);

    let center_x = (cw - lw) / 2;
    let center_y = (ch - lh) / 2;
    let left_x = margin.min(center_x.max(0));
    let right_x = (cw - lw - margin).max(center_x.min(cw - lw));
    let top_y = margin.min(center_y.max(0));
    let bottom_y = (ch - lh - margin).max(center_y.min(ch - lh));

    match position {
        LogoPosition::Center => (center_x, center_y),
        LogoPosition::TopLeft => (left_x, top_y),
        LogoPosition::TopCenter => (center_x, top_y),
        LogoPosition::TopRight => (right_x, top_y),
        LogoPosition::CenterLeft => (left_x, center_y),
        LogoPosition::CenterRight => (right_x, center_y),
        LogoPosition::BottomLeft => (left_x, bottom_y),
        LogoPosition::BottomCenter => (center_x, bottom_y),
        LogoPosition::BottomRight => (right_x, bottom_y),
    }
}

/// `perdeon preview` için posteri diske kaydeder.
pub fn render_preview_to_file(
    cfg: &PosterConfig,
    width: u32,
    height: u32,
    output_path: &Path,
) -> Result<(), PosterError> {
    let sig = ArtworkSignature::capture(cfg);
    let composed = compose_poster(width, height, cfg, sig)?;
    let img = RgbaImage::from_raw(composed.width, composed.height, composed.rgba)
        .ok_or(PosterError::InvalidDimensions { width, height })?;
    if let Some(parent) = output_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = fs::create_dir_all(parent);
    }
    img.save(output_path)
        .map_err(|source| PosterError::SavePreview {
            path: output_path.to_path_buf(),
            source,
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use tempfile::TempDir;

    #[test]
    fn a_file_that_does_not_answer_holds_nobody_up() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("poster.png");
        fs::write(&path, "abc").unwrap();
        let known = look_at_picture(&path, Duration::from_secs(10));
        assert_eq!((known.stamp.1, known.looking_since), (Some(3), None));

        // The server goes. Every look from now on waits for `answer`.
        static LOOKS: AtomicUsize = AtomicUsize::new(0);
        let (answer, server) = mpsc::channel::<()>();
        let mut server = Some(server);
        let mut hang = || {
            let server = server.take();
            move |path: &Path| {
                LOOKS.fetch_add(1, Ordering::SeqCst);
                server.unwrap().recv().unwrap();
                fs::metadata(path)
            }
        };
        let started = Instant::now();
        let first = look_with(&path, Duration::from_millis(100), hang());
        let later: Vec<_> = (0..20)
            .map(|_| look_with(&path, Duration::from_millis(100), hang()))
            .collect();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(first.looking_since.is_some());
        // Still what was known before, so the daemon keeps the poster it has.
        assert!(later.iter().all(|picture| picture.stamp == known.stamp));
        assert_eq!(LOOKS.load(Ordering::SeqCst), 1, "looks piled up");
        assert_eq!(
            check_picture(&path).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );

        // It comes back with another picture.
        fs::write(&path, "abcdef").unwrap();
        answer.send(()).unwrap();
        let new = look_at_picture(&path, Duration::from_secs(10));
        assert_eq!((new.stamp.1, new.looking_since), (Some(6), None));
        assert!(check_picture(&path).is_ok());
    }
}
