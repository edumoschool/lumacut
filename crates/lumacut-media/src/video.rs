//! Streaming video decoding through FFmpeg pipes.
//!
//! A [`VideoReader`] runs `ffmpeg -ss <start> -i file -vf setpts,fps,scale`
//! and outputs raw RGBA. Because of the `setpts=(PTS-STARTPTS)/speed,fps=F`
//! chain, output frame *k* is exactly timeline frame *k* after the start —
//! so sequential playback never seeks. A background thread prefetches a few
//! frames so decoding overlaps compositing.

use crate::ffmpeg;
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError};
use lumacut_core::{FrameSource, Id, MediaAsset, MediaKind, RgbaImage};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub struct DecodeOptions {
    /// Timeline frame rate frames are produced at.
    pub fps: f64,
    pub hwaccel: bool,
    /// Prefer proxy files when available (preview only).
    pub use_proxy: bool,
    /// How long to wait for a frame before showing the previous one.
    pub frame_timeout: Duration,
    /// Frames buffered ahead by the prefetch thread.
    pub prefetch: usize,
}

impl DecodeOptions {
    pub fn preview(fps: f64) -> Self {
        Self { fps, hwaccel: false, use_proxy: true, frame_timeout: Duration::from_millis(250), prefetch: 6 }
    }
    pub fn export(fps: f64) -> Self {
        Self { fps, hwaccel: false, use_proxy: false, frame_timeout: Duration::from_secs(60), prefetch: 8 }
    }
}

pub struct VideoReader {
    path: String,
    speed: f64,
    w: u32,
    h: u32,
    start: f64,
    step: f64,
    next_idx: i64,
    cur: Option<(i64, Arc<RgbaImage>)>,
    rx: Receiver<Vec<u8>>,
    child: Option<Child>,
    eof: bool,
}

pub enum ReadResult {
    Frame(Option<Arc<RgbaImage>>),
    NeedRestart,
}

impl VideoReader {
    pub fn spawn(path: &str, start: f64, speed: f64, w: u32, h: u32, opts: &DecodeOptions) -> std::io::Result<Self> {
        let fps = opts.fps.max(1.0);
        let speed = speed.clamp(0.05, 16.0);
        let mut cmd = ffmpeg::ffmpeg();
        cmd.arg("-nostdin");
        if opts.hwaccel {
            cmd.args(["-hwaccel", "auto"]);
        }
        if start > 0.0 {
            cmd.args(["-ss", &ffmpeg::ts(start)]);
        }
        let vf = format!(
            "setpts=(PTS-STARTPTS)/{speed:.6},fps={fps:.6}:round=near,scale={w}:{h}:flags=bilinear,format=rgba"
        );
        cmd.arg("-i").arg(path);
        cmd.args(["-an", "-sn", "-dn", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
        cmd.stdout(Stdio::piped());
        let mut child = cmd.spawn()?;
        let mut stdout = child.stdout.take().expect("piped stdout");
        let (tx, rx) = bounded::<Vec<u8>>(opts.prefetch.max(1));
        let frame_bytes = (w * h * 4) as usize;
        std::thread::Builder::new()
            .name("video-reader".into())
            .spawn(move || loop {
                let mut buf = vec![0u8; frame_bytes];
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                if tx.send(buf).is_err() {
                    break;
                }
            })?;
        Ok(Self {
            path: path.to_string(),
            speed,
            w,
            h,
            start,
            step: speed / fps,
            next_idx: 0,
            cur: None,
            rx,
            child: Some(child),
            eof: false,
        })
    }

    pub fn matches(&self, path: &str, speed: f64, w: u32, h: u32) -> bool {
        self.path == path && (self.speed - speed.clamp(0.05, 16.0)).abs() < 1e-6 && self.w == w && self.h == h
    }

    /// Frame at source time `t`. Reads forward as needed; asks for a restart
    /// on backward or far-forward jumps.
    pub fn frame_at(&mut self, t: f64, timeout: Duration, max_ahead_frames: i64) -> ReadResult {
        let k = ((t - self.start) / self.step).round() as i64;
        if k < 0 {
            return match (&self.cur, k >= -1) {
                (Some((_, f)), true) => ReadResult::Frame(Some(f.clone())),
                _ => ReadResult::NeedRestart,
            };
        }
        if let Some((ci, f)) = &self.cur {
            if k == *ci {
                return ReadResult::Frame(Some(f.clone()));
            }
            if k < *ci {
                return ReadResult::NeedRestart;
            }
        }
        if k - self.next_idx > max_ahead_frames {
            return ReadResult::NeedRestart;
        }
        while self.next_idx <= k && !self.eof {
            match self.rx.recv_timeout(timeout) {
                Ok(buf) => {
                    self.cur = Some((self.next_idx, Arc::new(RgbaImage { w: self.w, h: self.h, data: buf })));
                    self.next_idx += 1;
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    self.eof = true;
                }
            }
        }
        ReadResult::Frame(self.cur.as_ref().map(|(_, f)| f.clone()))
    }
}

impl Drop for VideoReader {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            // Reap in the background so dropping never blocks the UI.
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        }
    }
}

/// Decode a single still (image file or video frame) at `w`x`h`.
pub fn decode_still(path: &str, at: f64, w: u32, h: u32) -> Option<RgbaImage> {
    let mut cmd = ffmpeg::ffmpeg();
    cmd.arg("-nostdin");
    if at > 0.0 {
        cmd.args(["-ss", &ffmpeg::ts(at)]);
    }
    let vf = format!("scale={w}:{h}:flags=bicubic,format=rgba");
    cmd.arg("-i").arg(path);
    cmd.args(["-frames:v", "1", "-an", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    cmd.stdout(Stdio::piped());
    let out = cmd.output().ok()?;
    let n = (w * h * 4) as usize;
    (out.stdout.len() >= n).then(|| RgbaImage { w, h, data: out.stdout[..n].to_vec() })
}

struct ReaderSlot {
    reader: VideoReader,
    last_used: u64,
}

/// [`FrameSource`] backed by per-clip FFmpeg readers.
pub struct MediaFrameSource {
    pub opts: DecodeOptions,
    readers: HashMap<Id, ReaderSlot>,
    images: HashMap<(Id, u32, u32), Arc<RgbaImage>>,
    /// Small LRU of decoded frames for scrubbing back and forth.
    stills: VecDeque<((Id, i64, u32, u32), Arc<RgbaImage>)>,
    pub still_cache_size: usize,
    generation: u64,
    pub errors: Vec<String>,
}

impl MediaFrameSource {
    pub fn new(opts: DecodeOptions) -> Self {
        Self {
            opts,
            readers: HashMap::new(),
            images: HashMap::new(),
            stills: VecDeque::new(),
            still_cache_size: 48,
            generation: 0,
            errors: Vec::new(),
        }
    }

    fn path_for<'a>(&self, m: &'a MediaAsset) -> &'a str {
        match (&m.proxy_path, self.opts.use_proxy) {
            (Some(p), true) if std::path::Path::new(p).exists() => p,
            _ => &m.path,
        }
    }

    /// Call once per rendered frame: drops readers unused for a while.
    pub fn end_frame(&mut self) {
        let g = self.generation;
        self.readers.retain(|_, s| g.saturating_sub(s.last_used) <= 2);
        self.generation += 1;
    }

    /// Start a reader ahead of time so a cut doesn't stall playback.
    pub fn prewarm(&mut self, m: &MediaAsset, clip_id: Id, src_time: f64, speed: f64, w: u32, h: u32) {
        if m.kind != MediaKind::Video {
            return;
        }
        if let Some(slot) = self.readers.get_mut(&clip_id) {
            slot.last_used = self.generation;
            return;
        }
        let path = self.path_for(m).to_string();
        if let Ok(r) = VideoReader::spawn(&path, src_time, speed, w, h, &self.opts) {
            self.readers.insert(clip_id, ReaderSlot { reader: r, last_used: self.generation });
        }
    }

    pub fn reset(&mut self) {
        self.readers.clear();
    }

    pub fn clear_caches(&mut self) {
        self.readers.clear();
        self.images.clear();
        self.stills.clear();
    }

    fn cache_still(&mut self, key: (Id, i64, u32, u32), img: &Arc<RgbaImage>) {
        if self.still_cache_size == 0 {
            return;
        }
        if self.stills.iter().any(|(k, _)| *k == key) {
            return;
        }
        self.stills.push_back((key, img.clone()));
        while self.stills.len() > self.still_cache_size {
            self.stills.pop_front();
        }
    }
}

impl FrameSource for MediaFrameSource {
    fn frame(&mut self, m: &MediaAsset, clip_id: Id, src_time: f64, speed: f64, w: u32, h: u32) -> Option<Arc<RgbaImage>> {
        if m.kind == MediaKind::Image {
            let key = (m.id, w, h);
            if let Some(img) = self.images.get(&key) {
                return Some(img.clone());
            }
            let img = Arc::new(decode_still(&m.path, 0.0, w, h)?);
            self.images.insert(key, img.clone());
            return Some(img);
        }
        let fidx = (src_time * self.opts.fps).round() as i64;
        let skey = (m.id, fidx, w, h);
        let path = self.path_for(m).to_string();
        let gen = self.generation;
        let timeout = self.opts.frame_timeout;
        let max_ahead = (self.opts.fps * 3.0) as i64;

        // Reuse an existing reader when it's on the right stream.
        if let Some(slot) = self.readers.get_mut(&clip_id) {
            if slot.reader.matches(&path, speed, w, h) {
                slot.last_used = gen;
                if let ReadResult::Frame(f) = slot.reader.frame_at(src_time, timeout, max_ahead) {
                    if let Some(f) = &f {
                        self.cache_still(skey, f);
                    }
                    return f;
                }
            }
        }
        // Scrubbing back to a frame we've seen?
        if let Some((_, img)) = self.stills.iter().find(|(k, _)| *k == skey) {
            return Some(img.clone());
        }
        // (Re)start.
        self.readers.remove(&clip_id);
        let mut reader = match VideoReader::spawn(&path, src_time, speed, w, h, &self.opts) {
            Ok(r) => r,
            Err(e) => {
                self.errors.push(format!("{}: {e}", m.name));
                return None;
            }
        };
        // First frame includes process start-up + seek: allow extra time.
        let first_timeout = timeout.max(Duration::from_millis(1500));
        let f = match reader.frame_at(src_time, first_timeout, max_ahead) {
            ReadResult::Frame(f) => f,
            ReadResult::NeedRestart => None,
        };
        if let Some(f) = &f {
            self.cache_still(skey, f);
        }
        self.readers.insert(clip_id, ReaderSlot { reader, last_used: gen });
        f
    }
}
