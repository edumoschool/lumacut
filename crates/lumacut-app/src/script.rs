//! Scripted UI automation for headless smoke tests and documentation shots.
//!
//! Enabled with the `LUMACUT_SCRIPT` environment variable: a `;`-separated
//! list of steps, executed one per frame (waits excepted):
//!
//! ```text
//! wait:2 ; seek:5.5 ; select:0 ; tab:color ; left:filters ; play ; pause
//! export ; close ; shot:C:/out/frame.png ; quit
//! render:C:/out/video.mp4 ; waitexport ; quit
//! ```
//!
//! `render:` starts an export with the dialog's defaults; `waitexport` blocks
//! until it finishes (a failure is written next to the output as `.error.txt`).
//!
//! `shot:` saves the app's own rendered window (not the desktop) as PNG.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::{InspTab, LeftTab, LumacutApp};

enum Step {
    Wait(f64),
    Seek(f64),
    Play,
    Pause,
    Select(usize),
    Tab(InspTab),
    Left(LeftTab),
    Export,
    Close,
    Render(PathBuf),
    WaitExport,
    Shot(PathBuf),
    Quit,
}

pub struct UiScript {
    steps: Vec<Step>,
    pos: usize,
    wait_until: Option<Instant>,
    shot_pending: Option<Arc<AtomicBool>>,
}

impl UiScript {
    pub fn from_env() -> Option<Self> {
        let src = std::env::var("LUMACUT_SCRIPT").ok()?;
        let mut steps = Vec::new();
        for raw in src.split(';') {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let (cmd, arg) = raw.split_once(':').map(|(a, b)| (a.trim(), b.trim())).unwrap_or((raw, ""));
            let step = match cmd {
                "wait" => Step::Wait(arg.parse().unwrap_or(1.0)),
                "seek" => Step::Seek(arg.parse().unwrap_or(0.0)),
                "play" => Step::Play,
                "pause" => Step::Pause,
                "select" => Step::Select(arg.parse().unwrap_or(0)),
                "tab" => Step::Tab(match arg {
                    "text" => InspTab::Text,
                    "color" => InspTab::Color,
                    "audio" => InspTab::Audio,
                    "speed" => InspTab::Speed,
                    "animation" => InspTab::Animation,
                    "effects" => InspTab::Effects,
                    "element" => InspTab::Element,
                    "keyframes" => InspTab::Keyframes,
                    _ => InspTab::Video,
                }),
                "left" => Step::Left(match arg {
                    "text" => LeftTab::Text,
                    "transitions" => LeftTab::Transitions,
                    "filters" => LeftTab::Filters,
                    "elements" => LeftTab::Elements,
                    "effects" => LeftTab::Effects,
                    "sounds" => LeftTab::Sounds,
                    _ => LeftTab::Media,
                }),
                "export" => Step::Export,
                "close" => Step::Close,
                "render" => Step::Render(PathBuf::from(arg)),
                "waitexport" => Step::WaitExport,
                "shot" => Step::Shot(PathBuf::from(arg)),
                "quit" => Step::Quit,
                other => {
                    log::warn!("LUMACUT_SCRIPT: unknown step '{other}'");
                    continue;
                }
            };
            steps.push(step);
        }
        Some(Self { steps, pos: 0, wait_until: None, shot_pending: None })
    }
}

/// Advance the script by at most one step. Called once per frame.
pub fn run(app: &mut LumacutApp, ctx: &egui::Context) {
    let Some(mut s) = app.script.take() else { return };
    ctx.request_repaint_after(Duration::from_millis(30));

    // A requested screenshot is delivered to a callback a frame or two later.
    if let Some(done) = &s.shot_pending {
        if !done.load(Ordering::Acquire) {
            app.script = Some(s);
            return;
        }
        s.shot_pending = None;
    }
    if let Some(t) = s.wait_until {
        if Instant::now() < t {
            app.script = Some(s);
            return;
        }
        s.wait_until = None;
    }
    let Some(step) = s.steps.get(s.pos) else {
        return; // finished: drop the script
    };
    s.pos += 1;
    match step {
        Step::Wait(sec) => s.wait_until = Some(Instant::now() + Duration::from_secs_f64(*sec)),
        Step::Seek(t) => app.seek(*t),
        Step::Play => app.play(),
        Step::Pause => app.pause(),
        Step::Select(n) => {
            let ids: Vec<_> = app.project.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id)).collect();
            app.selected = ids.get(*n).copied();
        }
        Step::Tab(t) => app.insp_tab = *t,
        Step::Left(t) => app.left_tab = *t,
        Step::Export => {
            let p = app.project.clone();
            app.export.open(&p);
        }
        Step::Close => app.export.open = false,
        Step::Render(p) => {
            let project = app.project.clone();
            app.export.open(&project);
            app.export.path = p.to_string_lossy().to_string();
            crate::ui::export::start(app);
        }
        Step::WaitExport => {
            let done = app.export.status.as_ref().map(|st| st.result.lock().clone());
            match done {
                Some(None) => s.pos -= 1, // still running: retry this step next frame
                Some(Some(Err(e))) => {
                    let p = PathBuf::from(app.export.path.trim()).with_extension("error.txt");
                    let _ = std::fs::write(p, e);
                }
                _ => {}
            }
        }
        Step::Shot(p) => {
            let done = Arc::new(AtomicBool::new(false));
            let (flag, path, repaint) = (done.clone(), p.clone(), ctx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                save_png(&path, img.width() as u32, img.height() as u32, &rgba);
                flag.store(true, Ordering::Release);
                repaint.request_repaint();
            })));
            s.shot_pending = Some(done);
        }
        Step::Quit => {
            app.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    app.script = Some(s);
}

fn save_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) {
    let mut cmd = lumacut_media::ffmpeg::ffmpeg();
    cmd.args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-i", "pipe:0"]);
    cmd.args(["-frames:v", "1"]).arg(path);
    cmd.stdin(std::process::Stdio::piped());
    match cmd.spawn() {
        Ok(mut child) => {
            use std::io::Write;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(rgba);
            }
            let _ = child.wait();
        }
        Err(e) => log::error!("screenshot save failed: {e}"),
    }
}
