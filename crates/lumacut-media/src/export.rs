//! Export: mix audio to a temp WAV, composite every frame with the shared
//! compositor and stream raw RGBA into an FFmpeg encoder. Compositing and
//! encoding are pipelined through a writer thread.

use crate::audio::{AudioMixer, WavWriter, CHANNELS};
use crate::ffmpeg;
use crate::video::{DecodeOptions, MediaFrameSource};
use crossbeam_channel::bounded;
use lumacut_core::text::FontRegistry;
use lumacut_core::{Compositor, Project};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ExportFormat {
    Mp4H264,
    Mp4H265,
    WebmVp9,
    MovH264,
    Gif,
    Mp3,
    Wav,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 7] = [
        ExportFormat::Mp4H264,
        ExportFormat::Mp4H265,
        ExportFormat::WebmVp9,
        ExportFormat::MovH264,
        ExportFormat::Gif,
        ExportFormat::Mp3,
        ExportFormat::Wav,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ExportFormat::Mp4H264 => "MP4 (H.264) — most compatible",
            ExportFormat::Mp4H265 => "MP4 (H.265/HEVC) — smaller files",
            ExportFormat::WebmVp9 => "WebM (VP9)",
            ExportFormat::MovH264 => "MOV (H.264)",
            ExportFormat::Gif => "GIF (animated)",
            ExportFormat::Mp3 => "MP3 (audio only)",
            ExportFormat::Wav => "WAV (audio only)",
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Mp4H264 | ExportFormat::Mp4H265 => "mp4",
            ExportFormat::WebmVp9 => "webm",
            ExportFormat::MovH264 => "mov",
            ExportFormat::Gif => "gif",
            ExportFormat::Mp3 => "mp3",
            ExportFormat::Wav => "wav",
        }
    }
    pub fn has_video(self) -> bool {
        !matches!(self, ExportFormat::Mp3 | ExportFormat::Wav)
    }
    pub fn has_audio(self) -> bool {
        !matches!(self, ExportFormat::Gif)
    }
    pub fn uses_h264(self) -> bool {
        matches!(self, ExportFormat::Mp4H264 | ExportFormat::MovH264)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Quality {
    Low,
    Medium,
    High,
    Best,
}

impl Quality {
    pub const ALL: [Quality; 4] = [Quality::Low, Quality::Medium, Quality::High, Quality::Best];
    pub fn label(self) -> &'static str {
        match self {
            Quality::Low => "Low (small file)",
            Quality::Medium => "Medium",
            Quality::High => "High (recommended)",
            Quality::Best => "Best (large file)",
        }
    }
    /// x264-style CRF.
    fn crf(self) -> u32 {
        match self {
            Quality::Low => 28,
            Quality::Medium => 24,
            Quality::High => 20,
            Quality::Best => 17,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Speed {
    Fastest,
    Fast,
    Balanced,
    Small,
}

impl Speed {
    pub const ALL: [Speed; 4] = [Speed::Fastest, Speed::Fast, Speed::Balanced, Speed::Small];
    pub fn label(self) -> &'static str {
        match self {
            Speed::Fastest => "Fastest encode",
            Speed::Fast => "Fast (recommended for older PCs)",
            Speed::Balanced => "Balanced",
            Speed::Small => "Smallest file (slow)",
        }
    }
    fn x264(self) -> &'static str {
        match self {
            Speed::Fastest => "ultrafast",
            Speed::Fast => "veryfast",
            Speed::Balanced => "medium",
            Speed::Small => "slow",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportSettings {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub format: ExportFormat,
    pub quality: Quality,
    pub speed: Speed,
    /// H.264 encoder name (libx264, h264_qsv, h264_nvenc, h264_amf, h264_mf).
    pub h264_encoder: String,
    pub audio_bitrate_k: u32,
    pub hwaccel_decode: bool,
    /// Optional (start, end) range in seconds.
    pub range: Option<(f64, f64)>,
}

#[derive(Default)]
pub struct ExportStatus {
    /// Progress in 1/10000ths.
    progress: AtomicU32,
    pub cancel: AtomicBool,
    pub stage: Mutex<String>,
    pub fps: Mutex<f32>,
    pub eta_secs: Mutex<f32>,
    pub result: Mutex<Option<Result<PathBuf, String>>>,
}

impl ExportStatus {
    pub fn progress(&self) -> f32 {
        self.progress.load(Ordering::Relaxed) as f32 / 10000.0
    }
    fn set_progress(&self, p: f32) {
        self.progress.store((p.clamp(0.0, 1.0) * 10000.0) as u32, Ordering::Relaxed);
    }
    pub fn is_done(&self) -> bool {
        self.result.lock().is_some()
    }
}

fn even(v: u32) -> u32 {
    (v / 2 * 2).max(2)
}

fn video_codec_args(s: &ExportSettings) -> Vec<String> {
    let q = s.quality.crf();
    let mut a: Vec<String> = Vec::new();
    let push = |a: &mut Vec<String>, xs: &[&str]| a.extend(xs.iter().map(|x| x.to_string()));
    match s.format {
        ExportFormat::Mp4H264 | ExportFormat::MovH264 => match s.h264_encoder.as_str() {
            "h264_nvenc" => {
                push(&mut a, &["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-cq"]);
                a.push(q.to_string());
                push(&mut a, &["-b:v", "0", "-pix_fmt", "yuv420p"]);
            }
            "h264_qsv" => {
                push(&mut a, &["-c:v", "h264_qsv", "-preset", "medium", "-global_quality"]);
                a.push(q.to_string());
                push(&mut a, &["-pix_fmt", "nv12"]);
            }
            "h264_amf" => {
                push(&mut a, &["-c:v", "h264_amf", "-rc", "cqp", "-qp_i"]);
                a.push(q.to_string());
                a.push("-qp_p".into());
                a.push((q + 2).to_string());
                push(&mut a, &["-pix_fmt", "yuv420p"]);
            }
            "h264_mf" => {
                // MediaFoundation has no CRF: estimate a bitrate.
                let bpp = match s.quality {
                    Quality::Low => 0.05,
                    Quality::Medium => 0.08,
                    Quality::High => 0.12,
                    Quality::Best => 0.2,
                };
                let br = (s.width as f64 * s.height as f64 * s.fps * bpp / 1000.0) as u64;
                push(&mut a, &["-c:v", "h264_mf", "-b:v"]);
                a.push(format!("{br}k"));
                push(&mut a, &["-pix_fmt", "nv12"]);
            }
            _ => {
                push(&mut a, &["-c:v", "libx264", "-preset", s.speed.x264(), "-crf"]);
                a.push(q.to_string());
                push(&mut a, &["-pix_fmt", "yuv420p"]);
            }
        },
        ExportFormat::Mp4H265 => {
            push(&mut a, &["-c:v", "libx265", "-preset", s.speed.x264(), "-crf"]);
            a.push((q + 4).to_string());
            push(&mut a, &["-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-x265-params", "log-level=error"]);
        }
        ExportFormat::WebmVp9 => {
            push(&mut a, &["-c:v", "libvpx-vp9", "-b:v", "0", "-crf"]);
            a.push((q + 12).to_string());
            let cpu = match s.speed {
                Speed::Fastest => "8",
                Speed::Fast => "5",
                Speed::Balanced => "3",
                Speed::Small => "1",
            };
            push(&mut a, &["-deadline", "good", "-cpu-used", cpu, "-row-mt", "1", "-pix_fmt", "yuv420p"]);
        }
        ExportFormat::Gif => {
            let fps = s.fps.min(15.0);
            let w = s.width.min(640);
            push(&mut a, &["-vf"]);
            a.push(format!(
                "fps={fps},scale={w}:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4"
            ));
        }
        ExportFormat::Mp3 | ExportFormat::Wav => {}
    }
    if matches!(s.format, ExportFormat::Mp4H264 | ExportFormat::Mp4H265 | ExportFormat::MovH264) {
        push(&mut a, &["-movflags", "+faststart"]);
    }
    a
}

fn audio_codec_args(s: &ExportSettings) -> Vec<String> {
    let br = format!("{}k", s.audio_bitrate_k);
    match s.format {
        ExportFormat::WebmVp9 => vec!["-c:a".into(), "libopus".into(), "-b:a".into(), br],
        ExportFormat::Mp3 => vec!["-c:a".into(), "libmp3lame".into(), "-b:a".into(), br],
        ExportFormat::Wav => vec!["-c:a".into(), "pcm_s16le".into()],
        _ => vec!["-c:a".into(), "aac".into(), "-b:a".into(), br],
    }
}

/// Start an export on a background thread.
pub fn start_export(project: Project, settings: ExportSettings, fonts: FontRegistry) -> Arc<ExportStatus> {
    let status = Arc::new(ExportStatus::default());
    let st = status.clone();
    std::thread::Builder::new()
        .name("export".into())
        .spawn(move || {
            let res = run_export(&project, &settings, fonts, &st);
            if res.is_ok() {
                st.set_progress(1.0);
            }
            *st.result.lock() = Some(res.map(|_| settings.path.clone()).map_err(|e| format!("{e:#}")));
        })
        .expect("spawn export thread");
    status
}

fn mix_audio(project: &Project, from: f64, to: f64, wav: &Path, st: &ExportStatus, weight: f32) -> anyhow::Result<()> {
    let sr = project.settings.sample_rate;
    let mut mixer = AudioMixer::new(sr, Duration::from_secs(30));
    mixer.set_project(project);
    let mut w = WavWriter::create(wav, sr)?;
    let start = (from * sr as f64).round() as i64;
    let end = (to * sr as f64).round() as i64;
    let block = 8192i64;
    let mut buf = vec![0f32; block as usize * CHANNELS];
    let mut s = start;
    while s < end {
        if st.cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Export cancelled");
        }
        let n = block.min(end - s) as usize;
        mixer.mix(s, &mut buf[..n * CHANNELS]);
        w.write(&buf[..n * CHANNELS])?;
        s += n as i64;
        st.set_progress(weight * (s - start) as f32 / (end - start).max(1) as f32);
    }
    w.finish()?;
    Ok(())
}

fn run_export(project: &Project, s: &ExportSettings, fonts: FontRegistry, st: &ExportStatus) -> anyhow::Result<()> {
    if !ffmpeg::available() {
        anyhow::bail!("FFmpeg was not found. Put ffmpeg.exe next to lumacut.exe or add it to PATH.");
    }
    let (from, to) = s.range.unwrap_or((0.0, project.duration()));
    let duration = (to - from).max(0.0);
    if duration <= 0.0 {
        anyhow::bail!("The timeline is empty.");
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp_wav = std::env::temp_dir().join(format!("lumacut-{}-{stamp}.wav", std::process::id()));
    let audio_weight = if s.format.has_video() { 0.08 } else { 0.7 };

    let has_audio = s.format.has_audio();
    if has_audio {
        *st.stage.lock() = "Mixing audio".into();
        mix_audio(project, from, to, &tmp_wav, st, audio_weight)?;
    }
    let result = if s.format.has_video() {
        encode_video(project, s, fonts, st, from, duration, has_audio.then_some(tmp_wav.as_path()), audio_weight)
    } else {
        encode_audio_only(s, st, &tmp_wav, duration, audio_weight)
    };
    let _ = std::fs::remove_file(&tmp_wav);
    if result.is_err() && st.cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&s.path);
        anyhow::bail!("Export cancelled");
    }
    result
}

fn spawn_stderr_collector(child: &mut std::process::Child) -> std::thread::JoinHandle<String> {
    let mut err = child.stderr.take().expect("piped stderr");
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    })
}

fn encode_audio_only(s: &ExportSettings, st: &ExportStatus, wav: &Path, duration: f64, w0: f32) -> anyhow::Result<()> {
    *st.stage.lock() = "Encoding audio".into();
    let mut cmd = ffmpeg::ffmpeg();
    cmd.args(["-nostdin", "-y"]).arg("-i").arg(wav);
    cmd.args(audio_codec_args(s));
    cmd.args(["-t", &ffmpeg::ts(duration)]).arg(&s.path);
    cmd.stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let err = spawn_stderr_collector(&mut child);
    let status = child.wait()?;
    let msg = err.join().unwrap_or_default();
    st.set_progress(w0 + (1.0 - w0));
    if !status.success() {
        anyhow::bail!("FFmpeg failed: {}", msg.lines().last().unwrap_or("unknown error"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn encode_video(
    project: &Project,
    s: &ExportSettings,
    fonts: FontRegistry,
    st: &ExportStatus,
    from: f64,
    duration: f64,
    wav: Option<&Path>,
    w0: f32,
) -> anyhow::Result<()> {
    let w = even(s.width);
    let h = even(s.height);
    let fps = s.fps.max(1.0);
    let total = (duration * fps).round().max(1.0) as u64;

    let mut cmd = ffmpeg::ffmpeg();
    cmd.args(["-nostdin", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}")]);
    cmd.args(["-framerate", &format!("{fps}"), "-i", "pipe:0"]);
    if let Some(wav) = wav {
        cmd.arg("-i").arg(wav);
        cmd.args(["-map", "0:v:0", "-map", "1:a:0"]);
        cmd.args(audio_codec_args(s));
    }
    cmd.args(video_codec_args(s));
    if s.format != ExportFormat::Gif {
        cmd.args(["-r", &format!("{fps}")]);
    }
    cmd.args(["-t", &ffmpeg::ts(duration)]);
    cmd.arg(&s.path);
    cmd.stdin(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let err = spawn_stderr_collector(&mut child);
    let mut stdin = child.stdin.take().expect("piped stdin");

    // Writer thread: overlaps encoding with compositing.
    let (tx, rx) = bounded::<Vec<u8>>(3);
    let writer = std::thread::spawn(move || -> std::io::Result<()> {
        for frame in rx {
            stdin.write_all(&frame)?;
        }
        stdin.flush()
    });

    let mut opts = DecodeOptions::export(fps);
    opts.hwaccel = s.hwaccel_decode;
    let mut source = MediaFrameSource::new(opts);
    source.still_cache_size = 0;
    let mut comp = Compositor::new(fonts);
    *st.stage.lock() = "Rendering video".into();
    let t0 = Instant::now();
    let mut send_failed = false;
    for i in 0..total {
        if st.cancel.load(Ordering::Relaxed) {
            break;
        }
        let t = from + i as f64 / fps;
        let frame = comp.render(project, t, w, h, &mut source);
        source.end_frame();
        if tx.send(frame.data).is_err() {
            send_failed = true;
            break;
        }
        let done = (i + 1) as f32;
        st.set_progress(w0 + (1.0 - w0) * done / total as f32 * 0.995);
        let el = t0.elapsed().as_secs_f32().max(0.001);
        *st.fps.lock() = done / el;
        *st.eta_secs.lock() = (total as f32 - done) / (done / el);
    }
    drop(tx);
    let write_res = writer.join().unwrap_or(Ok(()));
    if st.cancel.load(Ordering::Relaxed) {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("Export cancelled");
    }
    *st.stage.lock() = "Finalizing".into();
    let status = child.wait()?;
    let msg = err.join().unwrap_or_default();
    if !status.success() || send_failed || write_res.is_err() {
        let last = msg.lines().filter(|l| !l.trim().is_empty()).next_back().unwrap_or("encoder stopped unexpectedly");
        anyhow::bail!("FFmpeg failed: {last}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(fmt: ExportFormat, enc: &str) -> ExportSettings {
        ExportSettings {
            path: "out.mp4".into(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            format: fmt,
            quality: Quality::High,
            speed: Speed::Fast,
            h264_encoder: enc.into(),
            audio_bitrate_k: 192,
            hwaccel_decode: false,
            range: None,
        }
    }

    #[test]
    fn codec_args() {
        let a = video_codec_args(&settings(ExportFormat::Mp4H264, "libx264")).join(" ");
        assert!(a.contains("libx264") && a.contains("-crf 20") && a.contains("faststart"));
        let a = video_codec_args(&settings(ExportFormat::Mp4H264, "h264_mf")).join(" ");
        assert!(a.contains("h264_mf") && a.contains("-b:v"));
        let a = video_codec_args(&settings(ExportFormat::Gif, "")).join(" ");
        assert!(a.contains("palettegen"));
    }
}
