//! A single video session belongs to the active poster layout. Removing it also drops its
//! receiver, so a late frame can never reach the next poster, even one of the same size.
mod decoder;

use std::time::Duration;

use anyhow::{Context, Result};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::config::PosterConfig;
use crate::core::types::Rect;
use crate::poster::{ArtworkSignature, ComposedPoster, Logo};

// Keep short pauses responsive. A long pause only needs the frame on the curtain.
const RELEASE_AFTER_PAUSE: Duration = Duration::from_secs(3);

pub(crate) use decoder::local_name;
pub use decoder::{is_video_path, preview, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    Playback,
    Audio,
    StillOnly,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Controls {
    speed: u16,
    muted: bool,
    paused: bool,
    repeat: bool,
}

impl Controls {
    fn new(cfg: &PosterConfig) -> Self {
        Self {
            speed: cfg.video_speed.clamp(25, 200),
            muted: cfg.video_muted,
            paused: cfg.video_paused,
            repeat: cfg.video_loop,
        }
    }

    fn rate(self) -> f64 {
        f64::from(self.speed) / 100.0
    }
}

type Event = Result<ComposedPoster, Problem>;

struct Running(JoinHandle<()>);
impl Drop for Running {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Session {
    signature: ArtworkSignature,
    targets: Vec<(String, Rect)>,
    controls: watch::Sender<Controls>,
    events: mpsc::Receiver<Event>,
    _tasks: Vec<Running>,
}

#[derive(Default)]
pub(crate) struct Playback {
    session: Option<Session>,
    pub problem: Option<Problem>,
}

impl Playback {
    pub fn ended(&self) -> bool {
        self.problem != Some(Problem::Playback)
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.controls.receiver_count() == 0 && s.events.is_empty())
    }

    /// Stop the previous file immediately, even when reapplying the layout later fails.
    pub fn on_reload(&mut self, cfg: &PosterConfig) {
        if let Some(session) = &self.session {
            if !cfg.is_video()
                || session.signature != ArtworkSignature::capture(cfg)
                || self.ended()
            {
                self.stop();
            } else {
                let new = Controls::new(cfg);
                // Pause and mute must take effect even if a display disappears concurrently.
                session.controls.send_if_modified(|old| {
                    if *old == new {
                        return false;
                    }
                    *old = new;
                    true
                });
            }
        }
    }

    pub fn stop(&mut self) {
        self.session = None;
        self.problem = None;
    }

    pub fn sync(&mut self, cfg: &PosterConfig, targets: &[(String, Rect)], retry: bool) {
        if targets.is_empty() || !cfg.is_video() {
            return self.stop();
        }
        let signature = ArtworkSignature::capture(cfg);
        let controls = Controls::new(cfg);
        if let Some(session) = self.session.as_mut() {
            if session.signature == signature
                && session.targets == targets
                && !(retry && self.problem == Some(Problem::Playback))
            {
                if controls.muted && self.problem == Some(Problem::Audio) {
                    self.problem = None;
                }
                session.controls.send_if_modified(|old| {
                    let changed = *old != controls;
                    *old = controls;
                    changed
                });
                return;
            }
        }
        self.stop();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            self.problem = Some(Problem::Playback);
            return;
        };
        let (tx, events) = mpsc::channel(1);
        let (controls, rx) = watch::channel(controls);
        let mut tasks = Vec::new();
        let mut sizes = Vec::new();
        for (_, rect) in targets {
            let size = (u32::from(rect.width), u32::from(rect.height));
            if sizes.contains(&size) {
                continue;
            }
            let audible = sizes.is_empty();
            sizes.push(size);
            let (cfg, sig, rx, tx) = (cfg.clone(), signature.clone(), rx.clone(), tx.clone());
            tasks.push(Running(runtime.spawn(async move {
                if let Err(e) = run(&cfg, &sig, size, audible, rx, &tx).await {
                    tracing::warn!(error = %e, "Video stopped. Keeping the opaque curtain");
                    if decoder::check_size(size.0, size.1).is_ok() {
                        let [r, g, b, _] = cfg.background_color.rgba();
                        let frame = RgbaImage::from_pixel(size.0, size.1, Rgba([r, g, b, 255]));
                        let _ = tx.send(Ok(ComposedPoster::from_frame(frame, sig))).await;
                    }
                    let _ = tx.send(Err(Problem::Playback)).await;
                }
            })));
        }
        self.session = Some(Session {
            signature,
            targets: targets.to_vec(),
            controls,
            events,
            _tasks: tasks,
        });
    }

    pub async fn next(&mut self) -> Event {
        if let Some(session) = self.session.as_mut() {
            if let Some(event) = session.events.recv().await {
                return event;
            }
        }
        std::future::pending().await
    }
}

async fn run(
    cfg: &PosterConfig,
    sig: &ArtworkSignature,
    (w, h): (u32, u32),
    audible: bool,
    mut changes: watch::Receiver<Controls>,
    tx: &mpsc::Sender<Event>,
) -> Result<()> {
    decoder::check_size(w, h)?;
    let config = cfg.clone();
    let logo = tokio::task::spawn_blocking(move || Logo::load(&config, w, h)).await??;
    let preset = cfg.preset();
    let mut source = None;
    let mut first = None;
    let mut decoder = None;
    if preset.is_none() {
        let config = cfg.clone();
        let path = tokio::task::spawn_blocking(move || decoder::local_file(&config)).await??;
        let info = decoder::probe(&path).await?;
        let (reader, frame) = decoder::Decoder::open(&path, cfg, w, h, false).await?;
        source = Some((path, info));
        first = Some(frame);
        decoder = Some(reader);
    }
    let mut looping_input = cfg.video_loop;
    let duration = source
        .as_ref()
        .map_or(Some(12.0), |(_, info)| info.duration);
    let mut controls = *changes.borrow_and_update();
    let mut position = 0.0;
    let mut audio = None;
    let mut deadline = Instant::now();
    loop {
        if let Some((path, _)) = &source {
            if decoder.is_none() || (controls.repeat && !looping_input) {
                // A long pause releases the decoder. A finite decoder can also
                // run out before a newly enabled loop reaches the next cycle.
                let mut next = cfg.clone();
                next.video_loop = controls.repeat;
                let (stream, frame) =
                    decoder::Decoder::open_at(path, &next, w, h, false, position).await?;
                first = Some(frame);
                decoder = Some(stream);
                looping_input = controls.repeat;
                deadline = Instant::now();
            }
        }
        let mut picture = if let Some(preset) = preset {
            tokio::task::spawn_blocking(move || preset.frame(w, h, position)).await?
        } else if let Some(still) = first.take() {
            still
        } else {
            let stream = decoder.as_mut().context("Missing decoder")?;
            match stream.next().await? {
                Some(frame) => frame,
                None if !controls.repeat => return Ok(()),
                None => anyhow::bail!("Video loop ended unexpectedly"),
            }
        };
        if let Some(layer) = logo.as_ref() {
            layer.paint(&mut picture);
        }
        let frame = ComposedPoster::from_frame(picture, sig.clone());
        if tx.send(Ok(frame)).await.is_err() {
            return Ok(());
        }
        let fps = if preset.is_some() {
            if u64::from(w) * u64::from(h) > 2_500_000 {
                12.0
            } else {
                20.0
            }
        } else {
            f64::from(decoder::FPS)
        };
        let mut elapsed = Duration::ZERO;
        loop {
            if controls.paused {
                audio = None;
                if decoder.is_some() && duration.is_some() {
                    tokio::select! {
                        changed = changes.changed() => changed?,
                        _ = tokio::time::sleep(RELEASE_AFTER_PAUSE) => {
                            decoder = None;
                            continue;
                        }
                    }
                } else {
                    changes.changed().await?;
                }
                controls = *changes.borrow_and_update();
                deadline = Instant::now();
                continue;
            }
            if audible && !controls.muted && audio.is_none() {
                if let Some((path, info)) = &source {
                    if info.audio {
                        let (path, report) = (path.clone(), tx.clone());
                        let mut cancel = changes.clone();
                        let (clock, elapsed) = watch::channel(Duration::ZERO);
                        let output = Running(tokio::spawn(async move {
                            let result = tokio::select! {
                                biased;
                                _ = cancel.changed() => return,
                                result = decoder::audio(&path, controls, position, elapsed) => result,
                            };
                            if let Err(e) = result {
                                tracing::warn!(error = %e, "Video audio unavailable");
                                let _ = report.send(Err(Problem::Audio)).await;
                            }
                        }));
                        audio = Some((output, clock));
                    }
                }
            }
            let frame_time = if preset.is_some() {
                1.0 / fps
            } else {
                1.0 / (fps * controls.rate())
            };
            let interval = Duration::from_secs_f64(frame_time);
            tokio::select! {
                changed = changes.changed() => {
                    changed?;
                    controls = *changes.borrow_and_update();
                    audio = None;
                    deadline = Instant::now();
                }
                _ = tokio::time::sleep_until(deadline + interval) => {
                    let now = Instant::now();
                    deadline = (deadline + interval).max(now.checked_sub(interval).unwrap_or(now));
                    elapsed += interval;
                    if let Some((_, clock)) = &audio {
                        clock.send_modify(|time| *time += interval);
                    }
                    break;
                }
            }
        }
        position += elapsed.as_secs_f64() * controls.rate();
        if let Some(length) = duration {
            if position + 1e-8 >= length {
                if !controls.repeat {
                    return Ok(());
                }
                position %= length;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets() -> Vec<(String, Rect)> {
        vec![
            ("Left".into(), Rect::new(0, 0, 96, 54)),
            ("Right".into(), Rect::new(96, 0, 96, 54)),
        ]
    }

    #[tokio::test]
    async fn pause_resume_and_teardown_do_not_duplicate_or_replay_frames() {
        use tokio::time::timeout;
        let mut cfg = PosterConfig::default();
        cfg.select_background("perdeon:aurora".into());
        cfg.video_paused = true;
        let mut playback = Playback::default();
        playback.sync(&cfg, &targets(), false);
        assert_eq!(playback.session.as_ref().unwrap()._tasks.len(), 1);
        let first = timeout(Duration::from_secs(2), playback.next())
            .await
            .unwrap()
            .unwrap();
        assert!(timeout(Duration::from_millis(120), playback.next())
            .await
            .is_err());
        cfg.video_paused = false;
        playback.on_reload(&cfg);
        let second = timeout(Duration::from_secs(2), playback.next())
            .await
            .unwrap()
            .unwrap();
        assert_ne!(first.rgba(), second.rgba());
        cfg.select_background("perdeon:oled".into());
        playback.on_reload(&cfg);
        assert!(playback.session.is_none());
        assert!(timeout(Duration::from_millis(80), playback.next())
            .await
            .is_err());
    }

    #[tokio::test]
    async fn missing_source_keeps_an_opaque_curtain_and_reports_the_error() {
        let mut cfg = PosterConfig::default();
        let dir = tempfile::tempdir().unwrap();
        cfg.select_background(dir.path().join("gone.mp4").to_string_lossy().into());
        let mut playback = Playback::default();
        playback.sync(&cfg, &targets(), false);
        let frame = tokio::time::timeout(Duration::from_secs(4), playback.next())
            .await
            .unwrap()
            .unwrap();
        assert!(frame.rgba().chunks_exact(4).all(|p| p[3] == 255));
        assert!(matches!(playback.next().await, Err(Problem::Playback)));
    }

    #[tokio::test]
    #[ignore = "requires FFmpeg and ffprobe on PATH"]
    async fn real_file_loops_across_eof_then_finishes_at_double_speed() {
        use tokio::time::timeout;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("offline video.mkv");
        let status = crate::service::quiet_command("ffmpeg")
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=64x36:r=24:d=1",
                "-threads",
                "1",
                "-c:v",
                "ffv1",
            ])
            .arg(&file)
            .status()
            .unwrap();
        assert!(status.success());
        let mut cfg = PosterConfig::default();
        cfg.select_background(file.to_string_lossy().into());
        assert!(cfg.video_muted && cfg.video_loop);
        let (preview, meta) = preview(&cfg, 97, 55).unwrap();
        assert_eq!((meta.width, meta.height), (64, 36));
        assert_eq!(preview.dimensions(), (97, 55));
        cfg.video_speed = 200;
        let mut playback = Playback::default();
        playback.sync(&cfg, &targets(), false);
        let mut frames = Vec::new();
        let mut start = Instant::now();
        for i in 0..27 {
            let frame = timeout(Duration::from_secs(5), playback.next())
                .await
                .unwrap()
                .unwrap();
            if i == 0 {
                start = Instant::now();
            }
            frames.push(frame.into_rgba());
        }
        assert_eq!(frames[0], frames[24]);
        assert_ne!(frames[0], frames[12]);
        assert!(start.elapsed() < Duration::from_secs(1), "double speed");
        cfg.video_paused = true;
        playback.on_reload(&cfg);
        assert!(timeout(
            RELEASE_AFTER_PAUSE + Duration::from_millis(150),
            playback.next()
        )
        .await
        .is_err());
        cfg.video_paused = false;
        playback.on_reload(&cfg);
        // After the decoder is dropped, resume at frame 3 and cross the loop again.
        for expected in &frames[3..=24] {
            let frame = timeout(Duration::from_secs(3), playback.next())
                .await
                .unwrap()
                .unwrap();
            assert!(frame.rgba() == expected);
        }
        cfg.video_loop = false;
        playback.on_reload(&cfg);
        timeout(Duration::from_secs(2), async {
            while !playback.ended() {
                let _ = timeout(Duration::from_millis(50), playback.next()).await;
            }
        })
        .await
        .unwrap();
        playback.on_reload(&cfg);
        playback.sync(&cfg, &targets(), true);
        assert_eq!(
            timeout(Duration::from_secs(5), playback.next())
                .await
                .unwrap()
                .unwrap()
                .rgba(),
            frames[0]
        );
    }

    #[test]
    fn only_known_containers_go_to_the_decoder() {
        for ext in ["MP4", "Mov", "m4v", "WebM", "MKV"] {
            assert!(is_video_path(std::path::Path::new(&format!("a.{ext}"))));
        }
        for ext in ["m3u8", "txt", "mpd", "jpg", "gif"] {
            assert!(!is_video_path(std::path::Path::new(&format!("a.{ext}"))));
        }
        assert!(decoder::check_size(65535, 65535).is_err());
    }
}
