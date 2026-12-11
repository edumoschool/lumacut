//! Audio decoding and timeline mixing (stereo, f32, project sample rate).

use crate::ffmpeg;
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError};
use lumacut_core::plan::{audio_segments, AudioSegment};
use lumacut_core::{Id, Project};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::process::{Child, Stdio};
use std::time::Duration;

pub const CHANNELS: usize = 2;
const CHUNK_FRAMES: usize = 2048;

/// `atempo` chain for any speed (each stage limited to 0.5..2 for quality).
pub fn atempo_chain(speed: f64) -> Vec<String> {
    let mut s = speed.clamp(0.05, 16.0);
    let mut out = Vec::new();
    while s > 2.0 {
        out.push("atempo=2.0".to_string());
        s /= 2.0;
    }
    while s < 0.5 {
        out.push("atempo=0.5".to_string());
        s /= 0.5;
    }
    if (s - 1.0).abs() > 1e-6 {
        out.push(format!("atempo={s:.6}"));
    }
    out
}

pub struct AudioReader {
    rx: Receiver<Vec<f32>>,
    pending: Vec<f32>,
    pending_pos: usize,
    /// Samples (frames) owed: we emitted silence for them while the reader
    /// was still starting, so drop that many once data arrives.
    skip_debt: usize,
    child: Option<Child>,
    eof: bool,
}

impl AudioReader {
    pub fn spawn(path: &str, src_start: f64, speed: f64, sample_rate: u32, denoise: bool) -> std::io::Result<Self> {
        let mut cmd = ffmpeg::ffmpeg();
        cmd.arg("-nostdin");
        if src_start > 0.0 {
            cmd.args(["-ss", &ffmpeg::ts(src_start)]);
        }
        cmd.arg("-i").arg(path);
        let mut filters = atempo_chain(speed);
        if denoise {
            filters.insert(0, "afftdn=nf=-25".to_string());
        }
        cmd.args(["-vn", "-sn", "-dn"]);
        if !filters.is_empty() {
            cmd.args(["-af", &filters.join(",")]);
        }
        cmd.args(["-ac", "2", "-ar", &sample_rate.to_string(), "-f", "f32le", "pipe:1"]);
        cmd.stdout(Stdio::piped());
        let mut child = cmd.spawn()?;
        let mut stdout = child.stdout.take().expect("piped");
        let (tx, rx) = bounded::<Vec<f32>>(32);
        std::thread::Builder::new().name("audio-reader".into()).spawn(move || {
            let mut bytes = vec![0u8; CHUNK_FRAMES * CHANNELS * 4];
            loop {
                let mut filled = 0;
                while filled < bytes.len() {
                    match stdout.read(&mut bytes[filled..]) {
                        Ok(0) => break,
                        Ok(n) => filled += n,
                        Err(_) => break,
                    }
                }
                let usable = filled / 4 * 4;
                if usable == 0 {
                    break;
                }
                let samples: Vec<f32> =
                    bytes[..usable].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                if tx.send(samples).is_err() || filled < bytes.len() {
                    break;
                }
            }
        })?;
        Ok(Self { rx, pending: Vec::new(), pending_pos: 0, skip_debt: 0, child: Some(child), eof: false })
    }

    /// Fill `out` (interleaved stereo). Missing data is zero-filled and
    /// recorded as debt so the stream stays aligned with the timeline.
    pub fn read(&mut self, out: &mut [f32], timeout: Duration) {
        let mut i = 0;
        while i < out.len() {
            if self.pending_pos >= self.pending.len() {
                if self.eof {
                    break;
                }
                match self.rx.recv_timeout(timeout) {
                    Ok(chunk) => {
                        self.pending = chunk;
                        self.pending_pos = 0;
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => {
                        self.eof = true;
                        break;
                    }
                }
                // Pay off debt.
                let avail = (self.pending.len() - self.pending_pos) / CHANNELS;
                let pay = avail.min(self.skip_debt);
                self.pending_pos += pay * CHANNELS;
                self.skip_debt -= pay;
                continue;
            }
            let n = (self.pending.len() - self.pending_pos).min(out.len() - i);
            out[i..i + n].copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + n]);
            self.pending_pos += n;
            i += n;
        }
        if i < out.len() {
            out[i..].fill(0.0);
            if !self.eof {
                self.skip_debt += (out.len() - i) / CHANNELS;
            }
        }
    }
}

impl Drop for AudioReader {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        }
    }
}

struct Active {
    seg: AudioSegment,
    reader: AudioReader,
    /// Timeline sample index of the next frame the reader will produce.
    next: i64,
}

/// Mixes all audible clips of a project. Used by playback (non-blocking-ish)
/// and export (blocking).
pub struct AudioMixer {
    pub sample_rate: u32,
    segments: Vec<AudioSegment>,
    active: HashMap<Id, Active>,
    pub timeout: Duration,
    /// Spawn readers this many samples before a clip starts.
    pub prewarm: i64,
    scratch: Vec<f32>,
    pub master_gain: f32,
    /// Peak of the last mixed block (for meters).
    pub last_peak: [f32; 2],
}

fn same_seg(a: &AudioSegment, b: &AudioSegment) -> bool {
    a.path == b.path
        && (a.start - b.start).abs() < 1e-9
        && (a.in_point - b.in_point).abs() < 1e-9
        && (a.speed - b.speed).abs() < 1e-9
        && a.denoise == b.denoise
}

impl AudioMixer {
    pub fn new(sample_rate: u32, timeout: Duration) -> Self {
        Self {
            sample_rate,
            segments: Vec::new(),
            active: HashMap::new(),
            timeout,
            prewarm: sample_rate as i64 / 2,
            scratch: Vec::new(),
            master_gain: 1.0,
            last_peak: [0.0; 2],
        }
    }

    pub fn set_project(&mut self, p: &Project) {
        self.segments = audio_segments(p);
        // Keep readers whose stream is unchanged (volume/fade edits are live).
        let segs = &self.segments;
        self.active.retain(|id, a| match segs.iter().find(|s| s.clip_id == *id) {
            Some(s) if same_seg(s, &a.seg) => {
                a.seg = s.clone();
                true
            }
            _ => false,
        });
    }

    pub fn reset(&mut self) {
        self.active.clear();
    }

    fn spawn_for(&self, seg: &AudioSegment, at_sample: i64) -> Option<Active> {
        let t = at_sample as f64 / self.sample_rate as f64;
        let src = seg.in_point + (t - seg.start).max(0.0) * seg.speed;
        let reader = AudioReader::spawn(&seg.path, src, seg.speed, self.sample_rate, seg.denoise).ok()?;
        Some(Active { seg: seg.clone(), reader, next: at_sample })
    }

    /// Mix `out.len() / 2` stereo frames starting at timeline sample `start`.
    pub fn mix(&mut self, start: i64, out: &mut [f32]) {
        out.fill(0.0);
        let frames = (out.len() / CHANNELS) as i64;
        let end = start + frames;
        let sr = self.sample_rate as f64;

        let segs = self.segments.clone();
        for seg in &segs {
            let s0 = (seg.start * sr).round() as i64;
            let s1 = (seg.end * sr).round() as i64;
            // Prewarm upcoming clips.
            if s0 >= end && s0 < end + self.prewarm && !self.active.contains_key(&seg.clip_id) {
                if let Some(a) = self.spawn_for(seg, s0) {
                    self.active.insert(seg.clip_id, a);
                }
                continue;
            }
            let a = start.max(s0);
            let b = end.min(s1);
            if a >= b {
                continue;
            }
            let need_new = match self.active.get(&seg.clip_id) {
                Some(act) => act.next != a,
                None => true,
            };
            if need_new {
                match self.spawn_for(seg, a) {
                    Some(act) => {
                        self.active.insert(seg.clip_id, act);
                    }
                    None => continue,
                }
            }
            let n = (b - a) as usize;
            self.scratch.resize(n * CHANNELS, 0.0);
            let act = self.active.get_mut(&seg.clip_id).unwrap();
            act.reader.read(&mut self.scratch[..n * CHANNELS], self.timeout);
            act.next = b;
            let off = ((a - start) as usize) * CHANNELS;
            for i in 0..n {
                let t = (a + i as i64) as f64 / sr;
                let g = act.seg.gain_at(t);
                out[off + i * 2] += self.scratch[i * 2] * g;
                out[off + i * 2 + 1] += self.scratch[i * 2 + 1] * g;
            }
        }
        // Drop readers whose segment has finished (prewarmed ones end later).
        let segs_ref = &self.segments;
        self.active
            .retain(|id, _| segs_ref.iter().any(|s| s.clip_id == *id && ((s.end * sr).round() as i64) > end));

        let mut peak = [0f32; 2];
        let g = self.master_gain;
        for (i, s) in out.iter_mut().enumerate() {
            let v = (*s * g).clamp(-1.0, 1.0);
            *s = v;
            let c = i % 2;
            peak[c] = peak[c].max(v.abs());
        }
        self.last_peak = peak;
    }
}

/// Minimal streaming WAV writer (32-bit float, stereo).
pub struct WavWriter {
    file: std::io::BufWriter<std::fs::File>,
    frames: u64,
    sample_rate: u32,
}

impl WavWriter {
    pub fn create(path: &std::path::Path, sample_rate: u32) -> std::io::Result<Self> {
        let mut w = Self { file: std::io::BufWriter::new(std::fs::File::create(path)?), frames: 0, sample_rate };
        w.header(0)?;
        Ok(w)
    }

    fn header(&mut self, data_bytes: u32) -> std::io::Result<()> {
        let f = &mut self.file;
        let ch = CHANNELS as u16;
        let byte_rate = self.sample_rate * ch as u32 * 4;
        f.write_all(b"RIFF")?;
        f.write_all(&(36 + data_bytes).to_le_bytes())?;
        f.write_all(b"WAVEfmt ")?;
        f.write_all(&16u32.to_le_bytes())?;
        f.write_all(&3u16.to_le_bytes())?; // IEEE float
        f.write_all(&ch.to_le_bytes())?;
        f.write_all(&self.sample_rate.to_le_bytes())?;
        f.write_all(&byte_rate.to_le_bytes())?;
        f.write_all(&(ch * 4).to_le_bytes())?;
        f.write_all(&32u16.to_le_bytes())?;
        f.write_all(b"data")?;
        f.write_all(&data_bytes.to_le_bytes())?;
        Ok(())
    }

    pub fn write(&mut self, samples: &[f32]) -> std::io::Result<()> {
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        self.file.write_all(&bytes)?;
        self.frames += (samples.len() / CHANNELS) as u64;
        Ok(())
    }

    pub fn finish(mut self) -> std::io::Result<()> {
        let data = (self.frames * CHANNELS as u64 * 4).min(u32::MAX as u64 - 64) as u32;
        self.file.flush()?;
        self.file.seek(SeekFrom::Start(0))?;
        self.header(data)?;
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atempo_ranges() {
        assert!(atempo_chain(1.0).is_empty());
        assert_eq!(atempo_chain(4.0), vec!["atempo=2.0", "atempo=2.000000"]);
        assert_eq!(atempo_chain(0.25).len(), 2);
    }
}
