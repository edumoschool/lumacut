//! Derived assets: filmstrip thumbnails, waveform peaks and proxies.

use crate::ffmpeg;
use lumacut_core::{MediaAsset, MediaKind, RgbaImage};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

pub const THUMB_H: u32 = 54;
pub const PEAKS_PER_SEC: f64 = 60.0;

pub struct Filmstrip {
    /// Seconds between thumbnails.
    pub interval: f64,
    pub frames: Vec<RgbaImage>,
}

/// Keyframe-only thumbnails across the whole file (fast even on old CPUs).
pub fn filmstrip(m: &MediaAsset, max_count: usize) -> Option<Filmstrip> {
    if !m.has_video {
        return None;
    }
    let th = THUMB_H;
    let tw = ((th as f32 * m.aspect()) / 2.0).round() as u32 * 2;
    let tw = tw.clamp(16, 256);
    if m.kind == MediaKind::Image {
        let img = crate::video::decode_still(&m.path, 0.0, tw, th)?;
        return Some(Filmstrip { interval: f64::MAX, frames: vec![img] });
    }
    let interval = (m.duration / max_count.max(1) as f64).max(0.5);
    let mut cmd = ffmpeg::ffmpeg();
    cmd.args(["-nostdin", "-skip_frame", "nokey"]).arg("-i").arg(&m.path);
    let vf = format!("fps=1/{interval:.4}:round=down,scale={tw}:{th}:flags=fast_bilinear,format=rgba");
    cmd.args(["-an", "-sn", "-vf", &vf, "-fps_mode", "vfr", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    cmd.stdout(Stdio::piped());
    let out = cmd.output().ok()?;
    let n = (tw * th * 4) as usize;
    let mut frames: Vec<RgbaImage> =
        out.stdout.chunks_exact(n).map(|c| RgbaImage { w: tw, h: th, data: c.to_vec() }).collect();
    if frames.is_empty() {
        // Some files have very sparse keyframes: fall back to one still.
        frames.push(crate::video::decode_still(&m.path, (m.duration * 0.1).min(1.0), tw, th)?);
    }
    Some(Filmstrip { interval, frames })
}

/// Peak amplitude envelope (0..1) at [`PEAKS_PER_SEC`].
pub fn waveform(path: &str) -> Option<Vec<f32>> {
    const RATE: u32 = 6000;
    let bucket = (RATE as f64 / PEAKS_PER_SEC) as usize;
    let mut cmd = ffmpeg::ffmpeg();
    cmd.arg("-nostdin").arg("-i").arg(path);
    cmd.args(["-vn", "-sn", "-ac", "1", "-ar", &RATE.to_string(), "-f", "s16le", "pipe:1"]);
    cmd.stdout(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let mut peaks = Vec::new();
    let mut buf = vec![0u8; bucket * 2 * 256];
    let mut cur_max = 0i32;
    let mut count = 0usize;
    let mut carry: Option<u8> = None;
    loop {
        let n = match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let mut bytes: Vec<u8> = Vec::with_capacity(n + 1);
        if let Some(c) = carry.take() {
            bytes.push(c);
        }
        bytes.extend_from_slice(&buf[..n]);
        if bytes.len() % 2 == 1 {
            carry = bytes.pop();
        }
        for s in bytes.as_chunks::<2>().0 {
            let v = (i16::from_le_bytes([s[0], s[1]]) as i32).abs();
            cur_max = cur_max.max(v);
            count += 1;
            if count == bucket {
                peaks.push(cur_max as f32 / 32768.0);
                cur_max = 0;
                count = 0;
            }
        }
    }
    let _ = child.wait();
    if count > 0 {
        peaks.push(cur_max as f32 / 32768.0);
    }
    (!peaks.is_empty()).then_some(peaks)
}

/// Where the built-in sound effects are written (%LOCALAPPDATA%\Lumacut\sounds).
pub fn sfx_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Lumacut").join("sounds")
}

/// Write (once) and probe a built-in sound effect, ready to add to a project.
pub fn sfx_asset(kind: lumacut_core::SfxKind) -> anyhow::Result<MediaAsset> {
    Ok(lumacut_core::sfx::asset(kind, &sfx_dir())?)
}

pub fn proxy_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Lumacut").join("proxies")
}

pub fn proxy_path_for(m: &MediaAsset) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    m.path.hash(&mut h);
    let len = std::fs::metadata(&m.path).map(|md| md.len()).unwrap_or(0);
    len.hash(&mut h);
    proxy_dir().join(format!("{:016x}.mp4", h.finish()))
}

/// Transcode a 540p, short-GOP, ultrafast H.264 proxy for smooth scrubbing.
/// `progress` receives 0..1. Returns the proxy path.
pub fn make_proxy(m: &MediaAsset, cancel: &AtomicBool, mut progress: impl FnMut(f32)) -> anyhow::Result<PathBuf> {
    let out = proxy_path_for(m);
    if out.exists() {
        return Ok(out);
    }
    std::fs::create_dir_all(proxy_dir())?;
    let tmp = out.with_extension("part.mp4");
    let mut cmd = ffmpeg::ffmpeg();
    cmd.args(["-nostdin", "-y"]).arg("-i").arg(&m.path);
    cmd.args(["-vf", "scale=-2:'min(540,ih)':flags=fast_bilinear", "-c:v", "libx264", "-preset", "ultrafast"]);
    cmd.args(["-tune", "fastdecode", "-crf", "26", "-g", "12", "-pix_fmt", "yuv420p"]);
    cmd.args(["-c:a", "aac", "-b:a", "128k", "-progress", "pipe:1", "-nostats"]).arg(&tmp);
    cmd.stdout(Stdio::piped());
    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take().unwrap();
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!("cancelled");
        }
        if let Some(v) = line.strip_prefix("out_time_us=") {
            if let Ok(us) = v.trim().parse::<f64>() {
                progress((us / 1e6 / m.duration.max(0.001)).clamp(0.0, 1.0) as f32);
            }
        }
    }
    let status = child.wait()?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        anyhow::bail!("proxy encode failed");
    }
    std::fs::rename(&tmp, &out)?;
    progress(1.0);
    Ok(out)
}

pub fn file_exists(p: &str) -> bool {
    Path::new(p).exists()
}
