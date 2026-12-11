//! Media inspection via ffprobe.

use crate::ffmpeg;
use anyhow::{anyhow, Context, Result};
use lumacut_core::{Id, MediaAsset, MediaKind};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;

#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub kind: MediaKind,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
    pub has_video: bool,
}

fn parse_rate(s: &str) -> Option<f64> {
    let mut it = s.split('/');
    let n: f64 = it.next()?.parse().ok()?;
    let d: f64 = it.next().map(|d| d.parse().unwrap_or(1.0)).unwrap_or(1.0);
    (d > 0.0 && n > 0.0).then_some(n / d)
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

const IMAGE_CODECS: &[&str] = &["png", "mjpeg", "bmp", "webp", "tiff", "jpegls", "jpeg2000", "qoi", "jpegxl"];

pub fn probe(path: &Path) -> Result<MediaInfo> {
    let out = ffmpeg::ffprobe()
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .stdout(Stdio::piped())
        .output()
        .context("failed to run ffprobe")?;
    if !out.status.success() {
        return Err(anyhow!("ffprobe could not read {}", path.display()));
    }
    let v: Value = serde_json::from_slice(&out.stdout)?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let format = &v["format"];
    let format_name = format["format_name"].as_str().unwrap_or("");

    let video = streams.iter().find(|s| {
        s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64().unwrap_or(0) == 0
    });
    let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");
    let mut duration = num(&format["duration"]).unwrap_or(0.0);

    let (mut width, mut height, mut fps, mut kind) = (0u32, 0u32, 30.0, MediaKind::Audio);
    if let Some(s) = video {
        width = s["width"].as_u64().unwrap_or(0) as u32;
        height = s["height"].as_u64().unwrap_or(0) as u32;
        // Rotated phone footage: FFmpeg auto-rotates on decode, so swap dims.
        let mut rot = s["tags"]["rotate"].as_str().and_then(|r| r.parse::<i64>().ok()).unwrap_or(0);
        if let Some(sd) = s["side_data_list"].as_array() {
            for d in sd {
                if let Some(r) = num(&d["rotation"]) {
                    rot = r as i64;
                }
            }
        }
        if rot.rem_euclid(180) == 90 {
            std::mem::swap(&mut width, &mut height);
        }
        // Non-square pixels.
        if let Some(sar) = s["sample_aspect_ratio"].as_str() {
            if let Some(r) = parse_rate(&sar.replace(':', "/")) {
                if (r - 1.0).abs() > 0.01 && r > 0.0 {
                    width = ((width as f64 * r).round() as u32).max(1);
                }
            }
        }
        fps = s["avg_frame_rate"]
            .as_str()
            .and_then(parse_rate)
            .or_else(|| s["r_frame_rate"].as_str().and_then(parse_rate))
            .filter(|f| *f > 0.5 && *f < 400.0)
            .unwrap_or(30.0);
        let codec = s["codec_name"].as_str().unwrap_or("");
        let frames = s["nb_frames"].as_str().and_then(|n| n.parse::<u64>().ok());
        let is_image = (format_name.contains("image2") || format_name.ends_with("_pipe") || IMAGE_CODECS.contains(&codec))
            && codec != "gif"
            && (frames.unwrap_or(1) <= 1)
            && !has_audio;
        kind = if is_image { MediaKind::Image } else { MediaKind::Video };
        if duration <= 0.0 {
            duration = num(&s["duration"]).unwrap_or(0.0);
        }
    }
    if kind == MediaKind::Image {
        duration = 5.0;
    }
    if video.is_none() && !has_audio {
        return Err(anyhow!("no audio or video streams in {}", path.display()));
    }
    if duration <= 0.0 {
        return Err(anyhow!("could not determine duration of {}", path.display()));
    }
    Ok(MediaInfo { kind, duration, width, height, fps, has_audio, has_video: video.is_some() })
}

/// Probe a file and build a [`MediaAsset`] for it.
pub fn asset_from_path(id: Id, path: &Path) -> Result<MediaAsset> {
    let info = probe(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "media".into());
    Ok(MediaAsset {
        id,
        path: path.to_string_lossy().to_string(),
        name,
        kind: info.kind,
        duration: info.duration,
        width: info.width,
        height: info.height,
        fps: info.fps,
        has_audio: info.has_audio,
        has_video: info.has_video,
        proxy_path: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates() {
        assert!((parse_rate("30000/1001").unwrap() - 29.97).abs() < 0.01);
        assert_eq!(parse_rate("0/0"), None);
    }
}
