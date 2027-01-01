//! FFmpeg runs outside the daemon. Only a fixed-size raw pixel pipe reaches a curtain.
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use image::RgbaImage;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::watch;
use tokio::time::timeout;

use super::Controls;
use crate::config::{FitMode, PosterConfig};
use crate::triggers::HelperPid;

const IO_LIMIT: Duration = Duration::from_secs(8);
pub const FPS: u32 = 24;
const MAX_PIXELS: u64 = 4096 * 2160;

pub fn is_video_path(path: &Path) -> bool {
    demuxer(path).is_some()
}

fn demuxer(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "mov" | "m4v" => Some("mov"),
        "mkv" | "webm" => Some("matroska"),
        _ => None,
    }
}

pub(super) fn check_size(width: u32, height: u32) -> Result<()> {
    ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MAX_PIXELS,
        "Video output exceeds the 4K frame budget"
    );
    Ok(())
}

pub(crate) fn local_name(path: &Path) -> bool {
    let name = path.to_string_lossy();
    !name.contains("://") && !name.starts_with("//") && !name.starts_with(r"\\")
}

pub(super) fn local_file(cfg: &PosterConfig) -> Result<PathBuf> {
    let path = cfg.background_path().context("No video selected")?;
    ensure!(local_name(&path), "Only local video files are supported");
    crate::poster::check_picture(&path)?;
    // An absolute path cannot be a command line option, pipe, device name or FFmpeg URL.
    let path = path.canonicalize()?;
    #[cfg(windows)]
    ensure!(
        !path
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with(r"\\?\unc\"),
        "Network shares are not supported"
    );
    ensure!(demuxer(&path).is_some(), "Unsupported video format");
    Ok(path)
}

fn tool(name: &str) -> Result<Command> {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let current = std::env::current_exe()?;
    let dir = current.parent().context("Missing application directory")?;
    #[cfg(target_os = "macos")]
    let bundled = dir.parent().context("Missing app bundle")?.join("Helpers");
    #[cfg(not(target_os = "macos"))]
    let bundled = dir.join("media");
    // Never search PATH, a working directory or a user-selected file's neighbours.
    // Linux packages depend on the distribution's media tools in /usr/bin.
    let path = if bundled.is_dir() {
        bundled.join(&exe)
    } else if cfg!(target_os = "linux") {
        PathBuf::from("/usr/bin").join(&exe)
    } else if cfg!(target_os = "macos") && !dir.ends_with("Contents/MacOS") {
        ["/opt/homebrew/bin", "/usr/local/bin"]
            .iter()
            .map(|d| Path::new(d).join(&exe))
            .find(|p| p.is_file())
            .context("Missing development video tools")?
    } else {
        bail!("Missing bundled video tools")
    };
    ensure!(path.is_file(), "Missing video component {exe}");
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.kill_on_drop(true)
        .env_remove("FFREPORT")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .args(["-hide_banner", "-loglevel", "error"]);
    Ok(cmd)
}

fn input<'a>(cmd: &'a mut Command, path: &Path) -> Result<&'a mut Command> {
    // Refuse nested playlists, network protocols and external data references in QuickTime.
    let format = demuxer(path).context("Unsupported container")?;
    cmd.args([
        "-protocol_whitelist",
        "file",
        "-max_pixels",
        "35389440",
        "-f",
        format,
    ]);
    if format == "mov" {
        cmd.args(["-enable_drefs", "0"]);
    }
    Ok(cmd.arg("-i").arg(path))
}

#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub width: u32,
    pub height: u32,
    pub duration: Option<f64>,
    pub audio: bool,
}

#[derive(Deserialize)]
struct Report {
    streams: Vec<Stream>,
    format: Format,
}
#[derive(Deserialize)]
struct Stream {
    codec_type: String,
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default)]
    side_data_list: Vec<SideData>,
}
#[derive(Deserialize)]
struct SideData {
    rotation: Option<i32>,
}
#[derive(Deserialize)]
struct Format {
    duration: Option<String>,
}

pub(super) async fn probe(path: &Path) -> Result<Source> {
    let mut cmd = tool("ffprobe")?;
    cmd.args([
        "-of",
        "json",
        "-show_entries",
        "stream=codec_type,width,height:stream_side_data=rotation:format=duration",
    ]);
    let mut child = input(&mut cmd, path)?.spawn()?;
    let _probe = HelperPid::register(child.id().context("Missing ffprobe PID")?)?;
    let mut output = Vec::new();
    timeout(IO_LIMIT, async {
        child
            .stdout
            .take()
            .context("Missing ffprobe pipe")?
            .take(64 * 1024)
            .read_to_end(&mut output)
            .await?;
        ensure!(child.wait().await?.success(), "Cannot read this video");
        Ok::<(), anyhow::Error>(())
    })
    .await??;
    let report: Report = serde_json::from_slice(&output)?;
    let v = report
        .streams
        .iter()
        .find(|s| s.codec_type == "video")
        .context("No video track")?;
    let (mut width, mut height) = (v.width.context("No width")?, v.height.context("No height")?);
    ensure!(
        (1..=8192).contains(&width)
            && (1..=8192).contains(&height)
            && u64::from(width) * u64::from(height) <= 8192 * 4320,
        "Invalid video dimensions"
    );
    if v.side_data_list
        .iter()
        .filter_map(|s| s.rotation)
        .any(|r| r.rem_euclid(180) == 90)
    {
        std::mem::swap(&mut width, &mut height);
    }
    Ok(Source {
        width,
        height,
        duration: report
            .format
            .duration
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d > 0.0),
        audio: report.streams.iter().any(|s| s.codec_type == "audio"),
    })
}

fn filter(cfg: &PosterConfig, width: u32, height: u32) -> String {
    let [r, g, b, _] = cfg.background_color.rgba();
    let pad = format!("pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=0x{r:02x}{g:02x}{b:02x}");
    let scale = format!("scale={width}:{height}:flags=bilinear");
    // Crop before scaling. A very tall or narrow input must not create a giant
    // intermediate bitmap just to fill the target.
    let crop = format!(
        "crop='max(1,min(iw,ih*{width}/{height}))':'max(1,min(ih,iw*{height}/{width}))':exact=1"
    );
    let fit = match cfg.fit {
        FitMode::Zoom => format!("{crop},{scale},format=rgba"),
        FitMode::Fit => format!("{scale}:force_original_aspect_ratio=decrease,format=rgba,{pad}"),
        FitMode::Stretch => format!("{scale},format=rgba"),
        FitMode::Center => format!("format=rgba,crop='min(iw,{width})':'min(ih,{height})',{pad}"),
    };
    format!("fps={FPS}:round=up,{fit},setsar=1")
}

pub(super) struct Decoder {
    child: Child,
    _pid: HelperPid,
    pipe: ChildStdout,
    width: u32,
    height: u32,
}

impl Decoder {
    pub(super) async fn open(
        path: &Path,
        cfg: &PosterConfig,
        width: u32,
        height: u32,
        preview: bool,
    ) -> Result<(Self, RgbaImage)> {
        Self::open_at(path, cfg, width, height, preview, 0.).await
    }

    pub(super) async fn open_at(
        path: &Path,
        cfg: &PosterConfig,
        width: u32,
        height: u32,
        preview: bool,
        position: f64,
    ) -> Result<(Self, RgbaImage)> {
        check_size(width, height)?;
        for hardware in [true, false] {
            let mut cmd = tool("ffmpeg")?;
            cmd.args(["-nostdin", "-threads", "2", "-filter_threads", "2"]);
            if hardware {
                cmd.args(["-hwaccel", "auto"]);
            }
            if !preview && cfg.video_loop {
                cmd.args(["-stream_loop", "-1"]);
            }
            if position > 0. {
                cmd.args(["-ss", &format!("{position:.3}")]);
            }
            input(&mut cmd, path)?.args([
                "-map",
                "0:v:0",
                "-an",
                "-sn",
                "-dn",
                "-vf",
                &filter(cfg, width, height),
                "-threads",
                "1",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
            ]);
            if preview {
                cmd.args(["-frames:v", "1"]);
            } else if hardware {
                // One queued RGBA frame is already 32 MiB at UHD. Older FFmpeg
                // builds can still use the compatibility pass without this option.
                cmd.args(["-thread_queue_size", "1"]);
            }
            let mut child = cmd.arg("pipe:1").spawn()?;
            let pipe = child.stdout.take().context("Missing FFmpeg video pipe")?;
            let mut session = Self {
                _pid: HelperPid::register(child.id().context("Missing decoder PID")?)?,
                child,
                pipe,
                width,
                height,
            };
            match session.next().await {
                Ok(Some(frame)) => return Ok((session, frame)),
                Ok(None) if hardware => continue,
                Ok(None) => bail!("This video has no frames"),
                Err(_) if hardware => continue,
                Err(err) => return Err(err.context("Cannot decode this video")),
            }
        }
        bail!("Cannot decode this video")
    }

    pub(super) async fn next(&mut self) -> Result<Option<RgbaImage>> {
        let mut frame = RgbaImage::new(self.width, self.height);
        // A killed or stalled decoder is an error even in single-play mode.
        // Only a successful exit at an exact frame boundary is a clean EOF.
        timeout(IO_LIMIT, async {
            let n = self.pipe.read(frame.as_mut()).await?;
            if n == 0 {
                ensure!(self.child.wait().await?.success(), "Video decoder stopped");
                return Ok(None);
            }
            self.pipe.read_exact(&mut frame.as_mut()[n..]).await?;
            Ok(Some(frame))
        })
        .await?
    }
}

/// A separate pipe is opened only for the one audible output. Neither child can keep playing
/// alone after a crash. Both need the parent to forward the samples.
pub(super) async fn audio(
    path: &Path,
    controls: Controls,
    offset: f64,
    mut clock: watch::Receiver<Duration>,
) -> Result<()> {
    let mut cmd = tool("ffmpeg")?;
    cmd.args(["-nostdin", "-threads", "1"]);
    if controls.repeat {
        cmd.args(["-stream_loop", "-1"]);
    }
    if offset > 0.0 {
        cmd.args(["-ss", &format!("{offset:.3}")]);
    }
    let rate = controls.rate();
    let tempo = if rate < 0.5 {
        format!("atempo=0.5,atempo={}", rate * 2.0)
    } else {
        format!("atempo={rate}")
    };
    let mut source = input(&mut cmd, path)?
        .args([
            "-vn",
            "-sn",
            "-dn",
            "-map",
            "0:a:0",
            "-map_metadata",
            "-1",
            "-af",
            &tempo,
            "-ac",
            "2",
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
            "-f",
            "wav",
            "pipe:1",
        ])
        .spawn()?;
    let _decoder = HelperPid::register(source.id().context("Missing audio PID")?)?;
    let mut player = tool("ffplay")?
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .args([
            "-nodisp",
            "-autoexit",
            "-probesize",
            "32",
            "-analyzeduration",
            "1",
            "-f",
            "wav",
            "-i",
            "pipe:0",
        ])
        .spawn()?;
    let _player = HelperPid::register(player.id().context("Missing player PID")?)?;
    let mut from = source.stdout.take().context("Missing audio pipe")?;
    let mut to = player.stdin.take().context("Missing player pipe")?;
    // ffplay otherwise reads several seconds ahead. Pace the single audible sink
    // from displayed frames, including backpressure and speed changes. Allow a
    // small buffer for the WAV header and the device, even on a stalled display.
    let mut buffer = [0; 8192];
    let mut sent = 0u128;
    loop {
        let allowed = (clock.borrow_and_update().as_millis() + 200) * 192; // 48 kHz, stereo s16
        if sent >= allowed {
            clock.changed().await?;
            continue;
        }
        let count = (allowed - sent).min(buffer.len() as u128) as usize;
        let read = from.read(&mut buffer[..count]).await?;
        if read == 0 {
            break;
        }
        to.write_all(&buffer[..read]).await?;
        sent += read as u128;
    }
    drop(to);
    ensure!(
        source.wait().await?.success() && player.wait().await?.success(),
        "Audio output failed"
    );
    Ok(())
}

/// Used from the blocking image composer, including the command-line preview inside a runtime.
pub fn preview(cfg: &PosterConfig, width: u32, height: u32) -> Result<(RgbaImage, Source), String> {
    let read = || -> Result<_> {
        let path = local_file(cfg)?;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let source = probe(&path).await?;
                let (_, frame) = Decoder::open(&path, cfg, width, height, true).await?;
                Ok((frame, source))
            })
    };
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .spawn_scoped(scope, read)
            .map_err(|e| e.to_string())?
            .join()
            .map_err(|_| "Preview failed".to_owned())?
            .map_err(|e| format!("{e:#}"))
    })
}
