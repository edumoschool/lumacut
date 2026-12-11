//! Application state and editor actions. UI panels live in `ui/`.

use crate::audio_out::{AudioEngine, Clock};
use crate::media_cache::{JobResult, MediaCache};
use crate::playback::PlaybackEngine;
use crate::settings::AppSettings;
use crate::theme;
use crate::ui;
use egui::{Context, Key, Modifiers, TextureHandle};
use lumacut_core::history::History;
use lumacut_core::text::FontRegistry;
use lumacut_core::*;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MEDIA_EXTS: &[&str] = &[
    "mp4", "mov", "mkv", "avi", "webm", "m4v", "wmv", "flv", "mts", "m2ts", "ts", "3gp", "gif", "mp3", "wav", "m4a",
    "aac", "flac", "ogg", "opus", "wma", "png", "jpg", "jpeg", "bmp", "webp", "tif", "tiff",
];
pub const PROJECT_EXT: &str = "lcp";

/// Things that can be dragged from the left panel onto the timeline/clips.
#[derive(Clone, Debug)]
pub enum DragItem {
    Media(Id),
    Text(usize),
    Transition(TransitionKind),
    Filter(FilterPreset),
    Solid([u8; 4]),
    Effect(EffectKind),
    Element(ElementKind),
    Sound(SfxKind),
    Lut(LutLook),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LeftTab {
    Media,
    Text,
    Transitions,
    Effects,
    Filters,
    Elements,
    Sounds,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InspTab {
    Video,
    Text,
    Color,
    Audio,
    Speed,
    Animation,
    Effects,
    Element,
    Keyframes,
}

#[derive(Clone, Copy, PartialEq)]
pub enum TlDrag {
    None,
    Scrub,
    Move { clip: Id, grab_dt: f64, orig_track: Id },
    TrimStart { clip: Id },
    TrimEnd { clip: Id },
    /// Retiming the keyframes at clip-local time `cur`.
    Key { clip: Id, cur: f64 },
}

pub struct TimelineState {
    /// Pixels per second.
    pub pps: f32,
    /// Seconds at the left edge.
    pub scroll_x: f64,
    pub scroll_y: f32,
    pub drag: TlDrag,
    /// Ghost position while moving a clip: (start, target track or None=new top track).
    pub ghost: Option<(f64, Option<Id>)>,
    pub context_clip: Option<Id>,
    pub snap_line: Option<f64>,
    pub follow: bool,
    /// Selected keyframe group on the timeline: (clip, clip-local time).
    pub key_sel: Option<(Id, f64)>,
    /// Keyframe group the context menu is open for.
    pub context_key: Option<(Id, f64)>,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            pps: 60.0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            drag: TlDrag::None,
            key_sel: None,
            context_key: None,
            ghost: None,
            context_clip: None,
            snap_line: None,
            follow: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum GizmoMode {
    Move,
    Scale,
    Rotate,
}

#[derive(Default)]
pub struct PreviewState {
    pub texture: Option<TextureHandle>,
    pub seq: u64,
    pub frame_size: (u32, u32),
    pub quads: Vec<LayerQuad>,
    pub render_ms: f32,
    /// (mode, clip, start pointer, start x/y/scale/rot)
    pub gizmo: Option<(GizmoMode, Id, egui::Pos2, [f32; 4])>,
    pub guides: (bool, bool),
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

pub struct LumacutApp {
    pub project: Project,
    pub project_path: Option<PathBuf>,
    pub dirty: bool,
    pub history: History,
    pub revision: u64,
    sent_revision: u64,
    pub selected: Option<Id>,
    pub clipboard: Vec<(TrackKind, Clip)>,
    pub playhead: f64,
    pub playing: bool,
    pub clock: Arc<Clock>,
    pub engine: PlaybackEngine,
    pub audio: AudioEngine,
    pub media: MediaCache,
    pub tl: TimelineState,
    pub preview: PreviewState,
    pub left_tab: LeftTab,
    pub insp_tab: InspTab,
    pub settings: AppSettings,
    pub fonts: FontRegistry,
    pub font_names: Vec<String>,
    pub export: ui::export::ExportUi,
    pub toasts: Vec<Toast>,
    last_change: Option<(String, Instant)>,
    pub ffmpeg_ok: bool,
    pub ffmpeg_version: String,
    pub show_shortcuts: bool,
    pub show_about: bool,
    pub show_project_settings: bool,
    pub confirm_close: bool,
    pub allow_close: bool,
    pub focus_mode: bool,
    pub encoders: Arc<Mutex<Option<Vec<String>>>>,
    last_autosave: Instant,
    /// Modification time of the project file when we last loaded/saved it.
    disk_mtime: Option<std::time::SystemTime>,
    last_disk_check: Instant,
    pub library_filter: String,
    pub script: Option<crate::script::UiScript>,
    pub previews: ui::previews::Previews,
    pub sfx_cache: std::collections::HashMap<SfxKind, std::sync::Arc<Vec<f32>>>,
}

fn file_mtime(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

pub fn autosave_path() -> PathBuf {
    crate::settings::config_dir().join("autosave.lcp")
}

impl LumacutApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let settings = AppSettings::load();
        let mut fonts = FontRegistry::system();
        // Embedded fallback font for systems without the usual Windows fonts.
        if let Some(fd) = egui::FontDefinitions::default().font_data.get("Ubuntu-Light") {
            fonts.set_fallback(fd.font.as_ref().as_ref().to_vec());
        }
        let font_names = fonts.names();
        let fonts_for_previews = fonts.clone();
        let clock = Arc::new(Clock::new());
        let engine = PlaybackEngine::new(ctx.clone(), clock.clone(), fonts.clone(), settings.preview_height);
        engine.set_decode(settings.hwaccel, settings.use_proxies);
        let audio = AudioEngine::new(clock.clone());
        audio.set_volume(settings.master_volume);
        let ffmpeg_ok = lumacut_media::ffmpeg::available();
        let ffmpeg_version = lumacut_media::ffmpeg::version().unwrap_or_else(|| "FFmpeg not found".into());

        // Detect hardware encoders off the UI thread.
        let encoders = Arc::new(Mutex::new(None));
        if ffmpeg_ok {
            let e = encoders.clone();
            std::thread::spawn(move || {
                *e.lock() = Some(lumacut_media::ffmpeg::detect_h264_encoders());
            });
        }

        let mut app = Self {
            project: Project::new("Untitled project", ProjectSettings::default()),
            project_path: None,
            dirty: false,
            history: History::default(),
            revision: 1,
            sent_revision: 0,
            selected: None,
            clipboard: Vec::new(),
            playhead: 0.0,
            playing: false,
            clock,
            engine,
            audio,
            media: MediaCache::new(ctx.clone()),
            tl: TimelineState::default(),
            preview: PreviewState::default(),
            left_tab: LeftTab::Media,
            insp_tab: InspTab::Video,
            settings,
            fonts,
            font_names,
            export: ui::export::ExportUi::default(),
            toasts: Vec::new(),
            last_change: None,
            ffmpeg_ok,
            ffmpeg_version,
            show_shortcuts: false,
            show_about: false,
            show_project_settings: false,
            confirm_close: false,
            allow_close: false,
            focus_mode: false,
            encoders,
            last_autosave: Instant::now(),
            disk_mtime: None,
            last_disk_check: Instant::now(),
            library_filter: String::new(),
            script: crate::script::UiScript::from_env(),
            previews: ui::previews::Previews::new(fonts_for_previews),
            sfx_cache: Default::default(),
        };
        if !app.ffmpeg_ok {
            app.toast_err("FFmpeg not found. Install it (winget install ffmpeg) or place ffmpeg.exe next to lumacut.exe.");
        }
        // Open a project passed on the command line.
        if let Some(arg) = std::env::args().nth(1) {
            let p = PathBuf::from(arg);
            if p.extension().map(|e| e == PROJECT_EXT).unwrap_or(false) {
                app.open_path(&p);
            } else if p.exists() {
                app.media.import(p, None);
            }
        }
        app
    }

    // ------------------------------------------------------------------
    // Change tracking
    // ------------------------------------------------------------------

    pub fn changed(&mut self) {
        self.revision += 1;
        self.dirty = true;
    }

    /// Snapshot for undo before a discrete edit.
    pub fn checkpoint(&mut self, label: &str) {
        self.history.push(label, self.project.clone());
        self.last_change = None;
    }

    /// Run a discrete, undoable edit.
    pub fn apply<R>(&mut self, label: &str, f: impl FnOnce(&mut Project) -> R) -> R {
        self.checkpoint(label);
        let r = f(&mut self.project);
        self.changed();
        r
    }

    /// Record a continuous edit (slider drag, typing). Consecutive changes to
    /// the same target are merged into one undo step.
    pub fn record_continuous(&mut self, key: &str, label: &str, before: Project, pointer_down: bool) {
        let merge = match &self.last_change {
            Some((k, at)) => k == key && (pointer_down || at.elapsed() < Duration::from_millis(900)),
            None => false,
        };
        if !merge {
            self.history.push(label, before);
        }
        self.last_change = Some((key.to_string(), Instant::now()));
        self.changed();
    }

    pub fn undo(&mut self) {
        self.pause();
        if let Some(l) = self.history.undo(&mut self.project) {
            self.toast(format!("Undo: {l}"));
            self.after_structural_change();
        }
    }

    pub fn redo(&mut self) {
        self.pause();
        if let Some(l) = self.history.redo(&mut self.project) {
            self.toast(format!("Redo: {l}"));
            self.after_structural_change();
        }
    }

    fn after_structural_change(&mut self) {
        self.last_change = None;
        if let Some(id) = self.selected {
            if self.project.clip(id).is_none() {
                self.selected = None;
            }
        }
        self.changed();
    }

    pub fn sync_engines(&mut self) {
        if self.revision != self.sent_revision {
            self.sent_revision = self.revision;
            let p = Arc::new(self.project.clone());
            self.engine.set_project(p.clone());
            self.audio.set_project(p);
            if !self.playing {
                self.engine.render(self.playhead);
            }
        }
    }

    // ------------------------------------------------------------------
    // Transport
    // ------------------------------------------------------------------

    pub fn seek(&mut self, t: f64) {
        let t = t.clamp(0.0, self.project.duration().max(0.0));
        self.playhead = t;
        if self.playing {
            self.audio.play(t);
            self.engine.play(t);
        } else {
            self.clock.set(t);
            self.engine.render(t);
        }
    }

    pub fn play(&mut self) {
        if self.playing {
            return;
        }
        let dur = self.project.duration();
        if dur <= 0.0 {
            return;
        }
        if self.playhead >= dur - 1e-3 {
            self.playhead = 0.0;
        }
        self.sync_engines();
        self.playing = true;
        self.audio.play(self.playhead);
        self.engine.play(self.playhead);
    }

    pub fn pause(&mut self) {
        if !self.playing {
            return;
        }
        self.playing = false;
        let t = self.clock.stop();
        self.audio.stop();
        self.engine.pause();
        self.playhead = t.min(self.project.duration());
        self.clock.set(self.playhead);
        self.engine.render(self.playhead);
    }

    pub fn toggle_play(&mut self) {
        if self.playing {
            self.pause()
        } else {
            self.play()
        }
    }

    pub fn step_frames(&mut self, n: i64) {
        self.pause();
        let fps = self.project.settings.fps;
        let f = (self.playhead * fps).round() as i64 + n;
        self.seek(f.max(0) as f64 / fps);
    }

    /// Jump to the previous/next edit point.
    pub fn jump_edit(&mut self, forward: bool) {
        let mut pts: Vec<f64> = vec![0.0, self.project.duration()];
        for t in &self.project.tracks {
            for c in &t.clips {
                pts.push(c.start);
                pts.push(c.end());
            }
        }
        let cur = self.playhead;
        let target = if forward {
            pts.into_iter().filter(|p| *p > cur + 1e-4).fold(f64::MAX, f64::min)
        } else {
            pts.into_iter().filter(|p| *p < cur - 1e-4).fold(f64::MIN, f64::max)
        };
        if target.is_finite() && target != f64::MAX && target != f64::MIN {
            self.pause();
            self.seek(target);
        }
    }

    // ------------------------------------------------------------------
    // Notifications
    // ------------------------------------------------------------------

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast { text: text.into(), error: false, at: Instant::now() });
    }

    pub fn toast_err(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast { text: text.into(), error: true, at: Instant::now() });
    }

    // ------------------------------------------------------------------
    // Editing commands
    // ------------------------------------------------------------------

    pub fn split(&mut self) {
        let t = self.playhead;
        let sel = self.selected;
        let ids = self.apply("Split", |p| edit::split_at(p, t, sel));
        if ids.is_empty() {
            self.history.undo(&mut self.project);
            self.history.clear_redo();
        }
    }

    /// Seek to the previous / next keyframe of the selected clip.
    pub fn jump_keyframe(&mut self, forward: bool) {
        let Some(c) = self.selected.and_then(|id| self.project.clip(id)) else { return };
        let lt = self.playhead - c.start;
        let target = if forward { c.next_key_time(lt) } else { c.prev_key_time(lt) };
        if let Some(t) = target {
            let (id, abs) = (c.id, c.start + t);
            self.pause();
            self.seek(abs);
            self.tl.key_sel = Some((id, t));
        }
    }

    /// Toggle transform keyframes of the selected clip at the playhead.
    pub fn toggle_transform_keys(&mut self) {
        let Some(id) = self.selected else { return };
        let Some(c) = self.project.clip(id) else { return };
        let lt = self.playhead - c.start;
        if lt < -1e-6 || lt > c.duration + 1e-6 {
            self.toast("Move the playhead over the clip to add a keyframe");
            return;
        }
        let lt = lt.clamp(0.0, c.duration);
        let all = AnimProp::TRANSFORM.iter().all(|p| c.has_key(*p, lt));
        self.apply(if all { "Remove keyframe" } else { "Add keyframe" }, |p| {
            if let Some(c) = p.clip_mut(id) {
                for prop in AnimProp::TRANSFORM {
                    if all {
                        c.remove_key(prop, lt);
                    } else if !c.has_key(prop, lt) {
                        c.add_key(prop, lt);
                    }
                }
            }
        });
    }

    /// Delete the keyframes selected on the timeline. Returns false when
    /// there was no keyframe selection.
    pub fn delete_selected_keys(&mut self) -> bool {
        let Some((id, lt)) = self.tl.key_sel.take() else { return false };
        if !self.project.clip(id).map(|c| c.key_times().iter().any(|t| (t - lt).abs() < lumacut_core::keys::KEY_EPS)).unwrap_or(false) {
            return false;
        }
        self.apply("Delete keyframe", |p| {
            if let Some(c) = p.clip_mut(id) {
                c.delete_keys_at(lt);
            }
        });
        true
    }

    pub fn delete_selected(&mut self, ripple: bool) {
        if !ripple && self.delete_selected_keys() {
            return;
        }
        if let Some(id) = self.selected.take() {
            if ripple {
                self.apply("Ripple delete", |p| edit::ripple_delete(p, id));
            } else {
                self.apply("Delete", |p| edit::delete_clip(p, id));
            }
        }
    }

    pub fn duplicate_selected(&mut self) {
        if let Some(id) = self.selected {
            if let Some(n) = self.apply("Duplicate", |p| edit::duplicate_clip(p, id)) {
                self.selected = Some(n);
            }
        }
    }

    pub fn copy_selected(&mut self) {
        if let Some(id) = self.selected {
            if let (Some(c), Some(tid)) = (self.project.clip(id), self.project.clip_track_id(id)) {
                let kind = self.project.track(tid).map(|t| t.kind).unwrap_or(TrackKind::Video);
                self.clipboard = vec![(kind, c.clone())];
                self.toast("Copied");
            }
        }
    }

    pub fn cut_selected(&mut self) {
        self.copy_selected();
        self.delete_selected(false);
    }

    pub fn paste(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        let clips = self.clipboard.clone();
        let t = self.playhead;
        let ids = self.apply("Paste", |p| edit::paste_clips(p, &clips, t));
        self.selected = ids.first().copied();
    }

    pub fn freeze_selected(&mut self) {
        let Some(id) = self.selected else { return self.toast("Select a video clip first") };
        let t = self.playhead;
        match self.apply("Freeze frame", |p| edit::freeze_frame(p, id, t, 3.0)) {
            Some(f) => self.selected = Some(f),
            None => {
                self.history.undo(&mut self.project);
                self.history.clear_redo();
                self.toast("Freeze frame needs a video clip under the playhead");
            }
        }
    }

    pub fn detach_audio_selected(&mut self) {
        let Some(id) = self.selected else { return };
        if self.apply("Extract audio", |p| edit::detach_audio(p, id)).is_none() {
            self.history.undo(&mut self.project);
            self.history.clear_redo();
            self.toast("This clip has no audio to extract");
        }
    }

    pub fn trim_to_playhead(&mut self, left: bool) {
        let Some(id) = self.selected else { return };
        let t = self.playhead;
        if left {
            self.apply("Trim start", |p| edit::trim_left_to(p, id, t));
        } else {
            self.apply("Trim end", |p| edit::trim_right_to(p, id, t));
        }
    }

    pub fn add_media_to_timeline(&mut self, media_id: Id, at: Option<(f64, Option<usize>)>) {
        let id = match at {
            Some((t, ti)) => self.apply("Add clip", |p| edit::add_media(p, media_id, t, ti)),
            None => self.apply("Add clip", |p| edit::append_media(p, media_id)),
        };
        if let Some(id) = id {
            self.selected = Some(id);
        }
    }

    pub fn add_text_preset(&mut self, idx: usize, at: Option<f64>) {
        let presets = lumacut_core::presets::text_styles();
        let Some(preset) = presets.get(idx) else { return };
        let t = at.unwrap_or(self.playhead);
        let pr = preset.clone();
        let id = self.apply("Add text", |p| {
            let id = edit::add_text(p, pr.content.clone(), t, 3.0);
            if let Some(c) = p.clip_mut(id) {
                pr.apply_to(c);
            }
            id
        });
        self.selected = Some(id);
        self.insp_tab = InspTab::Text;
    }

    pub fn add_solid(&mut self, color: [u8; 4], at: Option<f64>) {
        let t = at.unwrap_or(self.playhead);
        let id = self.apply("Add color", |p| edit::add_solid(p, color, t, 3.0));
        self.selected = Some(id);
    }

    pub fn apply_transition(&mut self, clip: Id, kind: TransitionKind) {
        let d = edit::clamp_transition(&self.project, clip, 0.6);
        self.apply("Add transition", |p| {
            if let Some(c) = p.clip_mut(clip) {
                c.transition_in = Some(Transition { kind, duration: d });
            }
        });
        self.selected = Some(clip);
        self.insp_tab = InspTab::Animation;
    }

    /// Whether effects can be applied to this clip (it has a picture).
    pub fn clip_is_visual(&self, c: &Clip) -> bool {
        match c.media_id().and_then(|m| self.project.media(m)) {
            Some(m) => m.has_video,
            None => true,
        }
    }

    pub fn add_effect_to_clip(&mut self, clip: Id, kind: EffectKind) {
        self.apply("Add effect", |p| {
            if let Some(c) = p.clip_mut(clip) {
                c.effects.push(Effect::new(kind));
            }
        });
        self.selected = Some(clip);
        self.insp_tab = InspTab::Effects;
    }

    /// Effect layer at `at` (default: playhead) that affects everything below.
    pub fn add_effect_layer(&mut self, kind: EffectKind, at: Option<f64>) {
        let t = at.unwrap_or(self.playhead);
        let id = self.apply("Add effect layer", |p| edit::add_effect_layer(p, vec![Effect::new(kind)], t, 3.0));
        self.selected = Some(id);
        self.insp_tab = InspTab::Effects;
    }

    /// Library click: add to the selected visual clip, else as an effect layer.
    pub fn apply_effect(&mut self, kind: EffectKind) {
        let target = self.selected.and_then(|id| self.project.clip(id)).filter(|c| self.clip_is_visual(c) && !c.is_adjustment()).map(|c| c.id);
        match target {
            Some(id) => self.add_effect_to_clip(id, kind),
            None => self.add_effect_layer(kind, None),
        }
    }

    pub fn add_element(&mut self, kind: ElementKind, at: Option<f64>) {
        let t = at.unwrap_or(self.playhead);
        let dur = if kind.is_background() { 5.0 } else { 4.0 };
        let id = self.apply("Add element", |p| edit::add_element(p, ElementContent::new(kind), t, dur));
        self.selected = Some(id);
        self.insp_tab = InspTab::Element;
    }

    /// Add a built-in sound effect at `at` (default: playhead).
    pub fn add_sound(&mut self, kind: SfxKind, at: Option<f64>) {
        let t = at.unwrap_or(self.playhead);
        match lumacut_media::assets::sfx_asset(kind) {
            Ok(asset) => {
                let id = self.apply("Add sound", |p| edit::add_sound(p, asset, t));
                if let Some(id) = id {
                    self.selected = Some(id);
                    self.insp_tab = InspTab::Audio;
                }
            }
            Err(e) => self.toast_err(format!("Could not create the sound: {e:#}")),
        }
    }

    /// Audition a sound effect without adding it.
    pub fn preview_sound(&mut self, kind: SfxKind) {
        if self.playing {
            return;
        }
        let buf = self.sfx_cache.entry(kind).or_insert_with(|| std::sync::Arc::new(lumacut_core::sfx::render(kind))).clone();
        self.audio.preview(buf);
    }

    pub fn apply_lut(&mut self, clip: Id, lut: Option<LutChoice>) {
        let label = if lut.is_some() { "Apply LUT" } else { "Remove LUT" };
        self.apply(label, |p| {
            if let Some(c) = p.clip_mut(clip) {
                c.lut = lut;
                c.lut_strength = 1.0;
            }
        });
        self.selected = Some(clip);
    }

    /// Pick a .cube file and apply it to `clip`.
    pub fn load_cube_dialog(&mut self, clip: Id) {
        let mut dlg = rfd::FileDialog::new().add_filter("3D LUT (.cube)", &["cube", "CUBE"]);
        if let Some(d) = self.settings.last_dir.clone() {
            dlg = dlg.set_directory(d);
        }
        let Some(path) = dlg.pick_file() else { return };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        match lumacut_core::lut::Lut3D::parse_cube(&text) {
            Ok(_) => {
                self.apply_lut(clip, Some(LutChoice::File(path.to_string_lossy().into_owned())));
                self.toast(format!("LUT applied: {}", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
            }
            Err(e) => self.toast_err(format!("Not a usable .cube LUT: {e}")),
        }
    }

    pub fn apply_filter(&mut self, clip: Id, f: FilterPreset) {
        self.apply("Apply filter", |p| {
            if let Some(c) = p.clip_mut(clip) {
                c.filter = f;
                c.filter_strength = 1.0;
            }
        });
        self.selected = Some(clip);
    }

    // ------------------------------------------------------------------
    // Files
    // ------------------------------------------------------------------

    pub fn import_dialog(&mut self) {
        let dir = self.settings.last_dir.clone();
        let mut dlg = rfd::FileDialog::new().add_filter("Media", MEDIA_EXTS).add_filter("All files", &["*"]);
        if let Some(d) = dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(files) = dlg.pick_files() {
            if let Some(d) = files.first().and_then(|f| f.parent()) {
                self.settings.last_dir = Some(d.to_string_lossy().to_string());
            }
            for f in files {
                self.media.import(f, None);
            }
        }
    }

    pub fn handle_job_results(&mut self, ctx: &Context) {
        for r in self.media.poll(ctx) {
            match r {
                JobResult::Probed { path, result, place_at } => match result {
                    Ok(mut asset) => {
                        // Re-importing the same file reuses the asset.
                        let existing = self.project.media.iter().find(|m| m.path == asset.path).map(|m| m.id);
                        let id = match existing {
                            Some(id) => id,
                            None => {
                                self.checkpoint("Import media");
                                asset.id = self.project.alloc_id();
                                let id = asset.id;
                                self.media.request_thumbs(&asset);
                                self.project.media.push(asset);
                                self.changed();
                                id
                            }
                        };
                        if let Some(t) = place_at {
                            self.add_media_to_timeline(id, Some((t, None)));
                        } else if self.project.duration() == 0.0 && self.settings.auto_add_first {
                            self.add_media_to_timeline(id, None);
                        }
                    }
                    Err(e) => self.toast_err(format!("Could not import {}: {e}", path.display())),
                },
                JobResult::Proxy { media_id, result } => match result {
                    Ok(p) => {
                        if let Some(m) = self.project.media.iter_mut().find(|m| m.id == media_id) {
                            m.proxy_path = Some(p.to_string_lossy().to_string());
                        }
                        self.changed();
                        self.engine.set_decode(self.settings.hwaccel, self.settings.use_proxies);
                        self.toast("Proxy ready — preview will be smoother");
                    }
                    Err(e) => self.toast_err(format!("Proxy failed: {e}")),
                },
                JobResult::Thumbs { .. } => {}
            }
        }
    }

    pub fn new_project(&mut self) {
        self.pause();
        self.project = Project::new("Untitled project", ProjectSettings::default());
        self.project_path = None;
        self.history.clear();
        self.selected = None;
        self.playhead = 0.0;
        self.media.reset();
        self.dirty = false;
        self.revision += 1;
    }

    pub fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("Lumacut project", &[PROJECT_EXT]).pick_file() {
            self.open_path(&p);
        }
    }

    pub fn open_path(&mut self, path: &Path) {
        match std::fs::read_to_string(path).map_err(anyhow::Error::from).and_then(|s| Project::from_json(&s)) {
            Ok(p) => {
                self.pause();
                self.project = p;
                self.project_path = Some(path.to_path_buf());
                self.disk_mtime = file_mtime(path);
                self.history.clear();
                self.selected = None;
                self.playhead = 0.0;
                self.media.reset();
                let media = self.project.media.clone();
                for m in &media {
                    self.media.request_thumbs(m);
                }
                let missing = media.iter().filter(|m| !Path::new(&m.path).exists()).count();
                if missing > 0 {
                    self.toast_err(format!("{missing} media file(s) are missing (shown as Offline)"));
                }
                self.dirty = false;
                self.revision += 1;
                self.settings.push_recent(path);
                self.toast(format!("Opened {}", path.display()));
            }
            Err(e) => self.toast_err(format!("Could not open project: {e:#}")),
        }
    }

    pub fn save(&mut self) -> bool {
        match self.project_path.clone() {
            Some(p) => self.save_to(&p),
            None => self.save_as(),
        }
    }

    pub fn save_as(&mut self) -> bool {
        let name = format!("{}.{PROJECT_EXT}", self.project.name);
        if let Some(p) = rfd::FileDialog::new().add_filter("Lumacut project", &[PROJECT_EXT]).set_file_name(name).save_file() {
            let p = if p.extension().is_none() { p.with_extension(PROJECT_EXT) } else { p };
            if let Some(stem) = p.file_stem() {
                self.project.name = stem.to_string_lossy().to_string();
            }
            return self.save_to(&p);
        }
        false
    }

    fn save_to(&mut self, path: &Path) -> bool {
        let res = self.project.to_json().and_then(|s| {
            // Write atomically: temp file then rename.
            let tmp = path.with_extension("lcp.tmp");
            std::fs::write(&tmp, s)?;
            std::fs::rename(&tmp, path)?;
            Ok(())
        });
        match res {
            Ok(()) => {
                self.project_path = Some(path.to_path_buf());
                self.disk_mtime = file_mtime(path);
                self.dirty = false;
                self.settings.push_recent(path);
                self.toast(format!("Saved {}", path.display()));
                true
            }
            Err(e) => {
                self.toast_err(format!("Save failed: {e:#}"));
                false
            }
        }
    }

    /// Reload the project when another program (e.g. the Lumacut MCP server
    /// driven by an AI assistant) changes the file. Unsaved local edits win:
    /// the user is told instead.
    fn watch_disk(&mut self, ctx: &Context) {
        let Some(path) = self.project_path.clone() else { return };
        ctx.request_repaint_after(Duration::from_millis(700));
        if self.last_disk_check.elapsed() < Duration::from_millis(400) {
            return;
        }
        self.last_disk_check = Instant::now();
        let Some(m) = file_mtime(&path) else { return };
        if self.disk_mtime == Some(m) {
            return;
        }
        let first = self.disk_mtime.is_none();
        self.disk_mtime = Some(m);
        if first {
            return;
        }
        if self.dirty {
            self.toast_err("The project file was changed by another program. Save to overwrite it, or reopen it to load those changes.");
            return;
        }
        let parsed = std::fs::read_to_string(&path).map_err(anyhow::Error::from).and_then(|s| Project::from_json(&s));
        match parsed {
            Ok(p) => {
                let known: Vec<Id> = self.project.media.iter().map(|m| m.id).collect();
                // Undoable, like any other edit.
                self.history.push("External change", self.project.clone());
                self.project = p;
                for m in self.project.media.clone() {
                    if !known.contains(&m.id) {
                        self.media.request_thumbs(&m);
                    }
                }
                if self.selected.is_some_and(|id| self.project.clip(id).is_none()) {
                    self.selected = None;
                }
                self.playhead = self.playhead.min(self.project.duration());
                self.revision += 1;
                self.toast("Project updated from disk");
            }
            // Mid-write or invalid: try again on the next change.
            Err(e) => log::warn!("reload of {} failed: {e:#}", path.display()),
        }
    }

    fn autosave(&mut self) {
        if self.dirty && self.last_autosave.elapsed() > Duration::from_secs(60) {
            self.last_autosave = Instant::now();
            if let Ok(s) = self.project.to_json() {
                let _ = std::fs::create_dir_all(crate::settings::config_dir());
                let _ = std::fs::write(autosave_path(), s);
            }
        }
    }

    pub fn recover_autosave(&mut self) {
        let p = autosave_path();
        if p.exists() {
            self.open_path(&p);
            self.project_path = None;
            self.dirty = true;
        } else {
            self.toast("No autosave found");
        }
    }

    /// Export the current frame as PNG at project resolution.
    pub fn snapshot(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("PNG image", &["png"]).set_file_name("frame.png").save_file() else {
            return;
        };
        let project = self.project.clone();
        let t = self.playhead;
        let fonts = self.fonts.clone();
        std::thread::spawn(move || {
            let (w, h) = (project.settings.width, project.settings.height);
            let mut src = lumacut_media::MediaFrameSource::new(lumacut_media::DecodeOptions::export(project.settings.fps));
            let img = Compositor::new(fonts).render(&project, t, w, h, &mut src);
            let mut cmd = lumacut_media::ffmpeg::ffmpeg();
            cmd.args(["-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-i", "pipe:0"]);
            cmd.args(["-frames:v", "1"]).arg(&path);
            cmd.stdin(std::process::Stdio::piped());
            if let Ok(mut child) = cmd.spawn() {
                use std::io::Write;
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&img.data);
                }
                let _ = child.wait();
            }
        });
        self.toast("Saving snapshot…");
    }

    // ------------------------------------------------------------------
    // Keyboard
    // ------------------------------------------------------------------

    fn shortcuts(&mut self, ctx: &Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let cmd = Modifiers::COMMAND;
        let shift_cmd = Modifiers::COMMAND | Modifiers::SHIFT;
        let c = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        if c(cmd, Key::S) {
            self.save();
        }
        if c(shift_cmd, Key::S) {
            self.save_as();
        }
        if c(cmd, Key::O) {
            self.open_dialog();
        }
        if c(cmd, Key::I) {
            self.import_dialog();
        }
        if c(cmd, Key::E) {
            self.export.open(&self.project);
        }
        if c(cmd, Key::N) {
            self.request_new();
        }
        if typing {
            return;
        }
        if c(shift_cmd, Key::Z) || c(cmd, Key::Y) {
            self.redo();
        }
        if c(cmd, Key::Z) {
            self.undo();
        }
        if c(cmd, Key::C) {
            self.copy_selected();
        }
        if c(cmd, Key::X) {
            self.cut_selected();
        }
        if c(cmd, Key::V) {
            self.paste();
        }
        if c(cmd, Key::D) {
            self.duplicate_selected();
        }
        if c(cmd, Key::B) || c(Modifiers::NONE, Key::S) {
            self.split();
        }
        if c(Modifiers::NONE, Key::Space) || c(Modifiers::NONE, Key::K) {
            self.toggle_play();
        }
        if c(Modifiers::NONE, Key::L) {
            self.play();
        }
        if c(Modifiers::SHIFT, Key::Delete) || c(Modifiers::SHIFT, Key::Backspace) {
            self.delete_selected(true);
        }
        if c(Modifiers::NONE, Key::Delete) || c(Modifiers::NONE, Key::Backspace) {
            self.delete_selected(false);
        }
        if c(Modifiers::ALT, Key::ArrowLeft) {
            self.jump_keyframe(false);
        }
        if c(Modifiers::ALT, Key::ArrowRight) {
            self.jump_keyframe(true);
        }
        if c(Modifiers::ALT, Key::K) {
            self.toggle_transform_keys();
        }
        if c(Modifiers::SHIFT, Key::ArrowLeft) {
            self.step_frames(-(self.project.settings.fps.round() as i64));
        }
        if c(Modifiers::SHIFT, Key::ArrowRight) {
            self.step_frames(self.project.settings.fps.round() as i64);
        }
        if c(Modifiers::NONE, Key::ArrowLeft) {
            self.step_frames(-1);
        }
        if c(Modifiers::NONE, Key::ArrowRight) {
            self.step_frames(1);
        }
        if c(Modifiers::NONE, Key::ArrowUp) {
            self.jump_edit(false);
        }
        if c(Modifiers::NONE, Key::ArrowDown) {
            self.jump_edit(true);
        }
        if c(Modifiers::NONE, Key::Home) {
            self.pause();
            self.seek(0.0);
        }
        if c(Modifiers::NONE, Key::End) {
            self.pause();
            let d = self.project.duration();
            self.seek(d);
        }
        if c(Modifiers::NONE, Key::Q) {
            self.trim_to_playhead(true);
        }
        if c(Modifiers::NONE, Key::W) {
            self.trim_to_playhead(false);
        }
        if c(Modifiers::NONE, Key::F) {
            self.freeze_selected();
        }
        if c(Modifiers::NONE, Key::N) {
            self.settings.snap = !self.settings.snap;
            let s = if self.settings.snap { "Snapping on" } else { "Snapping off" };
            self.toast(s);
        }
        if c(Modifiers::NONE, Key::Plus) || c(Modifiers::NONE, Key::Equals) {
            self.tl.pps = (self.tl.pps * 1.25).min(800.0);
        }
        if c(Modifiers::NONE, Key::Minus) {
            self.tl.pps = (self.tl.pps / 1.25).max(1.0);
        }
        if c(Modifiers::NONE, Key::Escape) {
            if self.focus_mode {
                self.focus_mode = false;
            } else {
                self.selected = None;
            }
        }
        if c(Modifiers::NONE, Key::F11) || c(Modifiers::NONE, Key::Backtick) {
            self.focus_mode = !self.focus_mode;
        }
    }

    pub fn request_new(&mut self) {
        if self.dirty {
            self.confirm_close = true;
            self.export.pending_new = true;
        } else {
            self.new_project();
        }
    }

    pub fn title(&self) -> String {
        format!("{}{} — Lumacut", if self.dirty { "• " } else { "" }, self.project.name)
    }

    fn handle_dropped_files(&mut self, ctx: &Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for p in dropped {
            if p.extension().map(|e| e.eq_ignore_ascii_case(PROJECT_EXT)).unwrap_or(false) {
                self.open_path(&p);
            } else {
                self.media.import(p, None);
            }
        }
    }
}

impl eframe::App for LumacutApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Close handling with unsaved changes.
        if ctx.input(|i| i.viewport().close_requested()) && self.dirty && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }

        crate::script::run(self, &ctx);
        self.handle_job_results(&ctx);
        self.handle_dropped_files(&ctx);
        self.shortcuts(&ctx);

        if self.playing {
            self.playhead = self.clock.now().min(self.project.duration());
            if self.engine.reached_end.swap(false, std::sync::atomic::Ordering::Relaxed) {
                self.playing = false;
                self.clock.stop();
                self.audio.stop();
                self.playhead = self.project.duration();
                self.clock.set(self.playhead);
            }
            ctx.request_repaint();
        }

        ui::layout(self, ui);

        self.sync_engines();
        self.autosave();
        self.watch_disk(&ctx);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.title()));
        // Keep toasts animating.
        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        // Proxies report progress via repaint requests.
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.settings.save();
        if !self.dirty {
            let _ = std::fs::remove_file(autosave_path());
        }
    }
}
