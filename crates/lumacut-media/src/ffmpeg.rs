//! Locating and spawning FFmpeg. Processes are created without a console
//! window on Windows.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct FfmpegPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

static PATHS: OnceLock<Option<FfmpegPaths>> = OnceLock::new();

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

fn find_in(dir: &Path) -> Option<FfmpegPaths> {
    let f = dir.join(exe_name("ffmpeg"));
    let p = dir.join(exe_name("ffprobe"));
    (f.is_file() && p.is_file()).then_some(FfmpegPaths { ffmpeg: f, ffprobe: p })
}

fn discover() -> Option<FfmpegPaths> {
    // 1. Explicit override.
    if let Some(dir) = std::env::var_os("LUMACUT_FFMPEG_DIR") {
        if let Some(p) = find_in(Path::new(&dir)) {
            return Some(p);
        }
    }
    // 2. Bundled next to the executable (portable distribution).
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for sub in [dir.to_path_buf(), dir.join("ffmpeg"), dir.join("ffmpeg").join("bin")] {
                if let Some(p) = find_in(&sub) {
                    return Some(p);
                }
            }
        }
    }
    // 3. PATH.
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if let Some(p) = find_in(&dir) {
                return Some(p);
            }
        }
    }
    None
}

pub fn paths() -> Option<&'static FfmpegPaths> {
    PATHS.get_or_init(discover).as_ref()
}

pub fn available() -> bool {
    paths().is_some()
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd;
}

/// `ffmpeg -hide_banner -nostdin -loglevel error` with stdin/stderr nulled.
pub fn ffmpeg() -> Command {
    let bin = paths().map(|p| p.ffmpeg.clone()).unwrap_or_else(|| PathBuf::from(exe_name("ffmpeg")));
    let mut c = Command::new(bin);
    hide_window(&mut c);
    c.args(["-hide_banner", "-loglevel", "error"]);
    c.stdin(Stdio::null()).stderr(Stdio::null());
    c
}

pub fn ffprobe() -> Command {
    let bin = paths().map(|p| p.ffprobe.clone()).unwrap_or_else(|| PathBuf::from(exe_name("ffprobe")));
    let mut c = Command::new(bin);
    hide_window(&mut c);
    c.stdin(Stdio::null()).stderr(Stdio::null());
    c
}

pub fn version() -> Option<String> {
    let out = ffmpeg().arg("-version").stdout(Stdio::piped()).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.lines().next().map(|l| l.trim().to_string())
}

/// H.264 encoders, best first, that actually work on this machine
/// (a 1-frame test encode is performed for hardware encoders).
pub fn detect_h264_encoders() -> Vec<String> {
    let mut out = Vec::new();
    let listed = ffmpeg()
        .arg("-encoders")
        .stdout(Stdio::piped())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    for enc in ["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf"] {
        if !listed.contains(enc) {
            continue;
        }
        let pix = if enc == "h264_qsv" { "nv12" } else { "yuv420p" };
        let ok = ffmpeg()
            .args(["-f", "lavfi", "-i", "color=c=black:s=320x240:r=30:d=0.2", "-frames:v", "3"])
            .args(["-pix_fmt", pix, "-c:v", enc, "-f", "null", "-"])
            .stdout(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            out.push(enc.to_string());
        }
    }
    if listed.contains("libx264") {
        out.push("libx264".to_string());
    }
    out
}

pub fn has_encoder(name: &str) -> bool {
    ffmpeg()
        .arg("-encoders")
        .stdout(Stdio::piped())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(name))
        .unwrap_or(false)
}

/// Format seconds for FFmpeg's `-ss`.
pub fn ts(t: f64) -> String {
    format!("{:.6}", t.max(0.0))
}
