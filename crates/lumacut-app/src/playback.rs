//! Preview render thread. While playing it renders whatever frame the master
//! clock points at (dropping frames when the machine can't keep up); while
//! paused it renders on demand (scrubbing, edits).

use crate::audio_out::Clock;
use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};
use egui::Context;
use lumacut_core::plan::visible_range;
use lumacut_core::render::decode_size;
use lumacut_core::text::FontRegistry;
use lumacut_core::{Compositor, LayerQuad, Project, RgbaImage, TrackKind};
use lumacut_media::{DecodeOptions, MediaFrameSource};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct PreviewFrame {
    pub image: RgbaImage,
    pub quads: Vec<LayerQuad>,
    pub render_ms: f32,
    pub seq: u64,
}

enum Cmd {
    Project(Arc<Project>),
    Render(f64),
    Play(f64),
    Pause,
    Height(u32),
    Decode { hwaccel: bool, proxies: bool },
}

pub struct PlaybackEngine {
    tx: Sender<Cmd>,
    pub latest: Arc<Mutex<Option<PreviewFrame>>>,
    /// Set by the engine when playback reaches the end.
    pub reached_end: Arc<AtomicBool>,
    pub dropped: Arc<AtomicU64>,
}

impl PlaybackEngine {
    pub fn new(ctx: Context, clock: Arc<Clock>, fonts: FontRegistry, height: u32) -> Self {
        let (tx, rx) = unbounded();
        let latest = Arc::new(Mutex::new(None));
        let reached_end = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicU64::new(0));
        let (l, e, d) = (latest.clone(), reached_end.clone(), dropped.clone());
        std::thread::Builder::new()
            .name("preview".into())
            .spawn(move || run(rx, ctx, l, clock, e, d, fonts, height))
            .expect("preview thread");
        Self { tx, latest, reached_end, dropped }
    }

    pub fn set_project(&self, p: Arc<Project>) {
        let _ = self.tx.send(Cmd::Project(p));
    }
    pub fn render(&self, t: f64) {
        let _ = self.tx.send(Cmd::Render(t));
    }
    pub fn play(&self, t: f64) {
        self.reached_end.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Play(t));
    }
    pub fn pause(&self) {
        let _ = self.tx.send(Cmd::Pause);
    }
    pub fn set_height(&self, h: u32) {
        let _ = self.tx.send(Cmd::Height(h));
    }
    pub fn set_decode(&self, hwaccel: bool, proxies: bool) {
        let _ = self.tx.send(Cmd::Decode { hwaccel, proxies });
    }
}

fn preview_size(p: &Project, height: u32) -> (u32, u32) {
    let h = height.min(p.settings.height).max(90);
    let w = ((h as f32 * p.settings.aspect()) / 2.0).round() as u32 * 2;
    (w.max(2), (h / 2 * 2).max(2))
}

#[allow(clippy::too_many_arguments)]
fn run(
    rx: Receiver<Cmd>,
    ctx: Context,
    latest: Arc<Mutex<Option<PreviewFrame>>>,
    clock: Arc<Clock>,
    reached_end: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    fonts: FontRegistry,
    mut height: u32,
) {
    let mut project: Option<Arc<Project>> = None;
    let mut comp = Compositor::new(fonts);
    let mut source = MediaFrameSource::new(DecodeOptions::preview(30.0));
    let mut playing = false;
    let mut pending: Option<f64> = None;
    let mut last_frame_idx: i64 = i64::MIN;
    let mut seq = 0u64;
    let mut last_t = 0.0;

    loop {
        // Drain commands.
        let timeout = if playing { Duration::from_millis(2) } else { Duration::from_millis(250) };
        let first = if playing || pending.is_some() {
            rx.try_recv().map_err(|_| RecvTimeoutError::Timeout)
        } else {
            rx.recv_timeout(timeout)
        };
        let mut cmds = Vec::new();
        match first {
            Ok(c) => cmds.push(c),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        cmds.extend(rx.try_iter());
        for c in cmds {
            match c {
                Cmd::Project(p) => {
                    if project.as_ref().map(|o| o.settings.fps != p.settings.fps).unwrap_or(true) {
                        source.opts.fps = p.settings.fps;
                        source.clear_caches();
                    }
                    project = Some(p);
                    comp.text.clear();
                    if !playing {
                        pending = Some(last_t);
                    }
                }
                Cmd::Render(t) => pending = Some(t),
                Cmd::Play(_t) => {
                    playing = true;
                    last_frame_idx = i64::MIN;
                    pending = None;
                    source.opts.frame_timeout = Duration::from_millis(120);
                }
                Cmd::Pause => {
                    playing = false;
                    source.opts.frame_timeout = Duration::from_millis(400);
                    pending = Some(clock.now());
                }
                Cmd::Height(h) => {
                    height = h;
                    source.clear_caches();
                    pending = Some(last_t);
                }
                Cmd::Decode { hwaccel, proxies } => {
                    source.opts.hwaccel = hwaccel;
                    source.opts.use_proxy = proxies;
                    source.clear_caches();
                    pending = Some(last_t);
                }
            }
        }
        let Some(p) = project.clone() else { continue };
        let fps = p.settings.fps.max(1.0);
        let duration = p.duration();

        let t = if playing {
            let t = clock.now();
            if t >= duration {
                playing = false;
                reached_end.store(true, Ordering::Relaxed);
                ctx.request_repaint();
                duration
            } else {
                let idx = (t * fps).floor() as i64;
                if idx == last_frame_idx {
                    // Wait until the next frame is due.
                    let next = (idx + 1) as f64 / fps;
                    let wait = ((next - t) * 1000.0).clamp(1.0, 15.0);
                    std::thread::sleep(Duration::from_millis(wait as u64));
                    continue;
                }
                if last_frame_idx != i64::MIN && idx > last_frame_idx + 1 {
                    dropped.fetch_add((idx - last_frame_idx - 1) as u64, Ordering::Relaxed);
                }
                last_frame_idx = idx;
                idx as f64 / fps
            }
        } else if let Some(t) = pending.take() {
            t
        } else {
            continue;
        };

        let (w, h) = preview_size(&p, height);
        let t0 = Instant::now();
        let (image, quads) = comp.render_with_quads(&p, t, w, h, &mut source);
        source.end_frame();
        if playing {
            prewarm(&p, t, w, h, &mut source);
        }
        seq += 1;
        last_t = t;
        *latest.lock() = Some(PreviewFrame { image, quads, render_ms: t0.elapsed().as_secs_f32() * 1000.0, seq });
        ctx.request_repaint();
    }
}

/// Spawn decoders for clips that start within the next second.
fn prewarm(p: &Project, t: f64, w: u32, h: u32, source: &mut MediaFrameSource) {
    for track in p.tracks.iter().filter(|tr| tr.kind == TrackKind::Video && !tr.hidden) {
        for c in &track.clips {
            let (vs, _) = visible_range(c);
            if vs > t && vs < t + 1.0 {
                if let Some(m) = c.media_id().and_then(|id| p.media(id)) {
                    if m.has_video {
                        let (dw, dh) = decode_size(m, w, h);
                        let src = c.source_time(vs).clamp(0.0, m.duration);
                        source.prewarm(m, c.id, src, c.speed, dw, dh);
                    }
                }
            }
        }
    }
}
