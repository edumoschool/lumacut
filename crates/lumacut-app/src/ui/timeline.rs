//! Multi-track timeline: ruler, track headers, clips with filmstrips and
//! waveforms, trimming, moving (with snapping and auto track creation),
//! drag-and-drop from the library, context menu and zoom.

use crate::app::{DragItem, LumacutApp, TlDrag};
use crate::theme;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use lumacut_core::*;

const HEADER_W: f32 = 132.0;
const RULER_H: f32 = 26.0;
const TOOLBAR_H: f32 = 34.0;
const NEW_TRACK_ZONE: f32 = 14.0;
const EDGE_PX: f32 = 7.0;

#[derive(Clone, Copy)]
struct Row {
    track: usize,
    top: f32,
    h: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Left,
    Right,
    Body,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Ruler,
    Clip(Id, Edge),
    /// Keyframe diamond: clip and clip-local time.
    Key(Id, f64),
    Row(usize),
    AboveRows,
    Empty,
}

fn track_h(kind: TrackKind) -> f32 {
    match kind {
        TrackKind::Video => 60.0,
        TrackKind::Audio => 44.0,
    }
}

fn build_rows(p: &Project) -> (Vec<Row>, f32) {
    let mut order: Vec<usize> = (0..p.tracks.len()).filter(|&i| p.tracks[i].kind == TrackKind::Video).rev().collect();
    order.extend((0..p.tracks.len()).filter(|&i| p.tracks[i].kind == TrackKind::Audio));
    let mut y = NEW_TRACK_ZONE;
    let mut rows = Vec::new();
    for (n, i) in order.into_iter().enumerate() {
        let h = track_h(p.tracks[i].kind);
        // Small gap between video and audio sections.
        if n > 0 && p.tracks[i].kind == TrackKind::Audio && rows.last().map(|r: &Row| p.tracks[r.track].kind == TrackKind::Video).unwrap_or(false) {
            y += 8.0;
        }
        rows.push(Row { track: i, top: y, h });
        y += h + 4.0;
    }
    (rows, y + 30.0)
}

struct Geo {
    content: Rect,
    rows_top: f32,
    pps: f32,
    scroll_x: f64,
    scroll_y: f32,
}

impl Geo {
    fn x_of(&self, t: f64) -> f32 {
        self.content.left() + ((t - self.scroll_x) as f32) * self.pps
    }
    fn t_of(&self, x: f32) -> f64 {
        self.scroll_x + ((x - self.content.left()) / self.pps) as f64
    }
    fn row_rect(&self, r: &Row) -> Rect {
        let y = self.rows_top + r.top - self.scroll_y;
        Rect::from_min_max(Pos2::new(self.content.left(), y), Pos2::new(self.content.right(), y + r.h))
    }
}

fn clip_color(p: &Project, c: &Clip) -> Color32 {
    match &c.content {
        ClipContent::Text(_) => theme::CLIP_TEXT,
        ClipContent::Solid { .. } => theme::CLIP_SOLID,
        ClipContent::Adjustment => theme::CLIP_EFFECT,
        ClipContent::Element(_) => theme::CLIP_ELEMENT,
        ClipContent::Media { media_id, .. } => match p.media(*media_id).map(|m| m.kind) {
            Some(MediaKind::Audio) => theme::CLIP_AUDIO,
            Some(MediaKind::Image) => theme::CLIP_IMAGE,
            _ => theme::CLIP_VIDEO,
        },
    }
}

/// Keyframe diamonds sit this far above the clip's bottom edge.
const KEY_Y: f32 = 7.0;

/// Screen x of a keyframe, kept clear of the clip's edges so diamonds at
/// the very start / end stay visible and clickable.
fn key_x(g: &Geo, c: &Clip, kt: f64, x0: f32, x1: f32) -> f32 {
    let x = g.x_of(c.start + kt);
    if x1 - x0 > 14.0 { x.clamp(x0 + 6.0, x1 - 6.0) } else { x }
}

fn hit_test(p: &Project, rows: &[Row], g: &Geo, pos: Pos2) -> Hit {
    if pos.y < g.content.top() + RULER_H {
        return Hit::Ruler;
    }
    if pos.y < g.rows_top + NEW_TRACK_ZONE - g.scroll_y {
        return Hit::AboveRows;
    }
    for r in rows {
        let rr = g.row_rect(r);
        if pos.y >= rr.top() && pos.y < rr.bottom() {
            for c in &p.tracks[r.track].clips {
                let x0 = g.x_of(c.start);
                let x1 = g.x_of(c.end());
                if pos.x >= x0 - 1.0 && pos.x <= x1 + 1.0 {
                    let ky = rr.bottom() - 1.0 - KEY_Y;
                    if (pos.y - ky).abs() <= 7.0 {
                        if let Some(kt) = c
                            .key_times()
                            .into_iter()
                            .filter(|kt| (key_x(g, c, *kt, x0, x1) - pos.x).abs() <= 6.0)
                            .min_by(|a, b| (key_x(g, c, *a, x0, x1) - pos.x).abs().total_cmp(&(key_x(g, c, *b, x0, x1) - pos.x).abs()))
                        {
                            return Hit::Key(c.id, kt);
                        }
                    }
                    let edge_w = EDGE_PX.min((x1 - x0) / 3.0);
                    let e = if pos.x - x0 <= edge_w {
                        Edge::Left
                    } else if x1 - pos.x <= edge_w {
                        Edge::Right
                    } else {
                        Edge::Body
                    };
                    return Hit::Clip(c.id, e);
                }
            }
            return Hit::Row(r.track);
        }
    }
    Hit::Empty
}

pub fn timeline(app: &mut LumacutApp, ui: &mut Ui) {
    toolbar(app, ui);
    let full = ui.available_rect_before_wrap();
    let header = Rect::from_min_max(full.min, Pos2::new(full.left() + HEADER_W, full.bottom()));
    let content = Rect::from_min_max(Pos2::new(full.left() + HEADER_W, full.top()), full.max);
    ui.allocate_rect(full, Sense::hover());

    let (rows, rows_total_h) = build_rows(&app.project);
    let rows_area_h = (content.height() - RULER_H).max(1.0);
    app.tl.scroll_y = app.tl.scroll_y.clamp(0.0, (rows_total_h - rows_area_h).max(0.0));

    // Zoom & scroll with the wheel.
    let hover = ui.input(|i| i.pointer.hover_pos());
    if let Some(hp) = hover {
        if full.contains(hp) {
            let (zoom, scroll, shift) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta, i.modifiers.shift));
            if zoom != 1.0 && content.contains(hp) {
                let t_at = app.tl.scroll_x + ((hp.x - content.left()) / app.tl.pps) as f64;
                app.tl.pps = (app.tl.pps * zoom).clamp(1.0, 800.0);
                app.tl.scroll_x = (t_at - ((hp.x - content.left()) / app.tl.pps) as f64).max(0.0);
            } else if scroll != Vec2::ZERO {
                if shift || scroll.x.abs() > scroll.y.abs() {
                    let dx = if scroll.x != 0.0 { scroll.x } else { scroll.y };
                    app.tl.scroll_x = (app.tl.scroll_x - (dx / app.tl.pps) as f64).max(0.0);
                } else if rows_total_h > rows_area_h {
                    app.tl.scroll_y = (app.tl.scroll_y - scroll.y).clamp(0.0, rows_total_h - rows_area_h);
                } else {
                    app.tl.scroll_x = (app.tl.scroll_x - (scroll.y / app.tl.pps) as f64).max(0.0);
                }
            }
        }
    }

    // Keep the playhead visible while playing.
    if app.tl.follow && app.playing {
        let vis = (content.width() / app.tl.pps) as f64;
        if app.playhead > app.tl.scroll_x + vis * 0.92 || app.playhead < app.tl.scroll_x {
            app.tl.scroll_x = (app.playhead - vis * 0.1).max(0.0);
        }
    }

    let g = Geo { content, rows_top: content.top() + RULER_H, pps: app.tl.pps, scroll_x: app.tl.scroll_x, scroll_y: app.tl.scroll_y };

    headers(app, ui, header, &rows, &g);
    interact(app, ui, &rows, &g);
    paint(app, ui, &rows, &g);
}

fn toolbar(app: &mut LumacutApp, ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), TOOLBAR_H), Sense::hover());
    ui.painter().rect_filled(rect, 0, theme::PANEL);
    ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, theme::BORDER));
    let mut child = ui.new_child(
        egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut child;
    let sel = app.selected.is_some();
    let btn = |ui: &mut Ui, txt: &str, tip: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::new(txt).small()).on_hover_text(tip).clicked();
    if btn(ui, "↶", "Undo (Ctrl+Z)", app.history.can_undo()) {
        app.undo();
    }
    if btn(ui, "↷", "Redo (Ctrl+Y)", app.history.can_redo()) {
        app.redo();
    }
    ui.separator();
    if btn(ui, "✂ Split", "Split at playhead (S)", true) {
        app.split();
    }
    if btn(ui, "⇤ Q", "Delete left of playhead (Q)", sel) {
        app.trim_to_playhead(true);
    }
    if btn(ui, "W ⇥", "Delete right of playhead (W)", sel) {
        app.trim_to_playhead(false);
    }
    if btn(ui, "🗑", "Delete (Del) — Shift+Del closes the gap", sel) {
        app.delete_selected(false);
    }
    if btn(ui, "⧉", "Duplicate (Ctrl+D)", sel) {
        app.duplicate_selected();
    }
    if btn(ui, "❄ Freeze", "Insert a 3 s freeze frame (F)", sel) {
        app.freeze_selected();
    }
    if btn(ui, "♪ Extract", "Extract audio to an audio track", sel) {
        app.detach_audio_selected();
    }
    ui.separator();
    let snap_txt = RichText::new("⊞ Snap").color(if app.settings.snap { theme::ACCENT } else { theme::TEXT_DIM });
    if ui.add(egui::Button::new(snap_txt).small()).on_hover_text("Snapping (N)").clicked() {
        app.settings.snap = !app.settings.snap;
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui.small_button("Fit").on_hover_text("Zoom to fit the whole timeline").clicked() {
            let w = (ui.ctx().content_rect().width() - HEADER_W - 40.0).max(200.0);
            let d = app.project.duration().max(5.0);
            app.tl.pps = (w / d as f32).clamp(1.0, 800.0);
            app.tl.scroll_x = 0.0;
        }
        let mut z = app.tl.pps.ln();
        if ui.add(egui::Slider::new(&mut z, 0.0..=800f32.ln()).show_value(false)).on_hover_text("Zoom").changed() {
            app.tl.pps = z.exp();
        }
        ui.label(RichText::new("🔍").color(theme::TEXT_DIM));
        ui.add_space(10.0);
        ui.label(
            RichText::new(format!(
                "{} / {}",
                timecode(app.playhead, app.project.settings.fps),
                timecode(app.project.duration(), app.project.settings.fps)
            ))
            .monospace()
            .color(theme::TEXT),
        );
    });
}

fn headers(app: &mut LumacutApp, ui: &mut Ui, header: Rect, rows: &[Row], g: &Geo) {
    let p = ui.painter_at(header);
    p.rect_filled(header, 0, theme::PANEL);
    p.line_segment([header.right_top(), header.right_bottom()], Stroke::new(1.0, theme::BORDER));
    let clip_rect = Rect::from_min_max(Pos2::new(header.left(), g.rows_top), header.max);
    let mut toggles: Vec<(usize, u8)> = Vec::new();
    for r in rows {
        let y = g.rows_top + r.top - g.scroll_y;
        let rr = Rect::from_min_size(Pos2::new(header.left() + 4.0, y), egui::vec2(HEADER_W - 8.0, r.h));
        if !clip_rect.intersects(rr) {
            continue;
        }
        let t = &app.project.tracks[r.track];
        let pc = ui.painter_at(clip_rect);
        pc.rect_filled(rr, 5, theme::PANEL_2);
        pc.text(rr.left_top() + egui::vec2(8.0, 6.0), Align2::LEFT_TOP, &t.name, FontId::proportional(12.0), theme::TEXT);
        // Toggle buttons.
        let icons: [(u8, &str, bool); 3] = if t.kind == TrackKind::Video {
            [(0, if t.hidden { "◌" } else { "👁" }, t.hidden), (1, if t.muted { "🔇" } else { "🔊" }, t.muted), (2, "🔒", t.locked)]
        } else {
            [(1, if t.muted { "🔇" } else { "🔊" }, t.muted), (2, "🔒", t.locked), (3, "", false)]
        };
        for (n, (kind, icon, on)) in icons.iter().enumerate() {
            if icon.is_empty() {
                continue;
            }
            let br = Rect::from_min_size(rr.left_bottom() + egui::vec2(6.0 + n as f32 * 26.0, -24.0), egui::vec2(22.0, 20.0));
            if !clip_rect.contains_rect(br) {
                continue;
            }
            let id = egui::Id::unique(("trk", t.id, *kind));
            let resp = ui.interact(br, id, Sense::click());
            let col = if *on { theme::DANGER } else if resp.hovered() { theme::TEXT } else { theme::TEXT_DIM };
            pc.text(br.center(), Align2::CENTER_CENTER, *icon, FontId::proportional(13.0), col);
            let tip = match kind {
                0 => "Hide / show track",
                1 => "Mute / unmute track",
                _ => "Lock / unlock track",
            };
            if resp.on_hover_text(tip).clicked() {
                toggles.push((r.track, *kind));
            }
        }
    }
    for (ti, kind) in toggles {
        app.apply("Track setting", |p| {
            let t = &mut p.tracks[ti];
            match kind {
                0 => t.hidden = !t.hidden,
                1 => t.muted = !t.muted,
                _ => t.locked = !t.locked,
            }
        });
    }
}

fn snap(app: &LumacutApp, t: f64, exclude: Option<Id>, g: &Geo) -> (f64, Option<f64>) {
    if !app.settings.snap {
        return (app.project.settings.snap(t), None);
    }
    let (s, hit) = edit::snap_time(&app.project, t, (9.0 / g.pps) as f64, exclude, app.playhead);
    (s, hit.then_some(s))
}

fn interact(app: &mut LumacutApp, ui: &mut Ui, rows: &[Row], g: &Geo) {
    let resp = ui.interact(g.content, egui::Id::unique("timeline-area"), Sense::click_and_drag());
    let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));

    // Cursor feedback.
    if let Some(hp) = resp.hover_pos() {
        if let TlDrag::None = app.tl.drag {
            match hit_test(&app.project, rows, g, hp) {
                Hit::Clip(_, Edge::Left) | Hit::Clip(_, Edge::Right) => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
                Hit::Clip(_, Edge::Body) => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
                Hit::Key(..) => ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand),
                _ => {}
            }
        }
    }
    match app.tl.drag {
        TlDrag::TrimStart { .. } | TlDrag::TrimEnd { .. } => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
        TlDrag::Move { .. } => ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing),
        TlDrag::Key { .. } => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
        _ => {}
    }

    if resp.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin()).or(pointer).unwrap_or_default();
        let t = g.t_of(origin.x).max(0.0);
        app.tl.drag = match hit_test(&app.project, rows, g, origin) {
            Hit::Key(id, kt) => {
                app.selected = Some(id);
                app.tl.key_sel = Some((id, kt));
                let locked = app.project.find_clip(id).map(|(ti, _)| app.project.tracks[ti].locked).unwrap_or(true);
                if locked {
                    TlDrag::None
                } else {
                    app.pause();
                    app.checkpoint("Move keyframe");
                    TlDrag::Key { clip: id, cur: kt }
                }
            }
            Hit::Clip(id, edge) => {
                app.selected = Some(id);
                app.tl.key_sel = None;
                let locked = app.project.find_clip(id).map(|(ti, _)| app.project.tracks[ti].locked).unwrap_or(true);
                if locked {
                    TlDrag::None
                } else {
                    app.pause();
                    let c = app.project.clip(id).unwrap();
                    match edge {
                        Edge::Left => {
                            app.checkpoint("Trim");
                            TlDrag::TrimStart { clip: id }
                        }
                        Edge::Right => {
                            app.checkpoint("Trim");
                            TlDrag::TrimEnd { clip: id }
                        }
                        Edge::Body => TlDrag::Move {
                            clip: id,
                            grab_dt: t - c.start,
                            orig_track: app.project.clip_track_id(id).unwrap_or(0),
                        },
                    }
                }
            }
            _ => {
                app.pause();
                app.seek(t);
                TlDrag::Scrub
            }
        };
    }

    if resp.dragged() {
        if let Some(pp) = pointer {
            let t = g.t_of(pp.x).max(0.0);
            app.tl.snap_line = None;
            match app.tl.drag {
                TlDrag::Scrub => app.seek(t),
                TlDrag::Key { clip, cur } => {
                    if let Some(c) = app.project.clip(clip) {
                        let fps = app.project.settings.fps.max(1.0);
                        let frame = 1.0 / fps;
                        // Frame-accurate, and never past the neighbouring keyframes.
                        let mut lt = ((t - c.start) * fps).round() / fps;
                        let times = c.key_times();
                        let lo = times.iter().rev().find(|k| **k < cur - 1e-3).map(|k| k + frame).unwrap_or(0.0);
                        let hi = times.iter().find(|k| **k > cur + 1e-3).map(|k| k - frame).unwrap_or(c.duration);
                        lt = lt.clamp(lo, hi.max(lo));
                        if (lt - cur).abs() > 1e-6 {
                            let start = c.start;
                            let new = app.project.clip_mut(clip).map(|c| c.move_keys(cur, lt)).unwrap_or(cur);
                            app.tl.drag = TlDrag::Key { clip, cur: new };
                            app.tl.key_sel = Some((clip, new));
                            app.seek(start + new);
                            app.changed();
                        }
                    }
                }
                TlDrag::TrimStart { clip } => {
                    let (s, line) = snap(app, t, Some(clip), g);
                    app.tl.snap_line = line;
                    edit::trim_start(&mut app.project, clip, s);
                    app.changed();
                }
                TlDrag::TrimEnd { clip } => {
                    let (s, line) = snap(app, t, Some(clip), g);
                    app.tl.snap_line = line;
                    edit::trim_end(&mut app.project, clip, s);
                    app.changed();
                }
                TlDrag::Move { clip, grab_dt, orig_track } => {
                    if let Some(c) = app.project.clip(clip) {
                        let dur = c.duration;
                        let raw = (t - grab_dt).max(0.0);
                        let (s_a, l_a) = snap(app, raw, Some(clip), g);
                        let (s_b, l_b) = snap(app, raw + dur, Some(clip), g);
                        let (start, line) = match (l_a, l_b) {
                            (Some(_), Some(_)) if (s_b - (raw + dur)).abs() < (s_a - raw).abs() => (s_b - dur, l_b),
                            (Some(_), _) => (s_a, l_a),
                            (None, Some(_)) => (s_b - dur, l_b),
                            _ => (s_a, None),
                        };
                        app.tl.snap_line = line;
                        let orig_kind = app.project.track(orig_track).map(|t| t.kind).unwrap_or(TrackKind::Video);
                        let pick = |ti: usize| {
                            let tr = &app.project.tracks[ti];
                            if tr.kind == orig_kind && !tr.locked { Some(tr.id) } else { Some(orig_track) }
                        };
                        let target = match hit_test(&app.project, rows, g, pp) {
                            Hit::AboveRows if orig_kind == TrackKind::Video => None,
                            Hit::Row(ti) => pick(ti),
                            Hit::Clip(cid, _) => app.project.find_clip(cid).map(|x| x.0).and_then(pick),
                            _ => Some(orig_track),
                        };
                        app.tl.ghost = Some((start.max(0.0), target));
                    }
                }
                TlDrag::None => {}
            }
        }
    }

    if resp.drag_stopped() {
        if let TlDrag::Move { clip, orig_track, .. } = app.tl.drag {
            if let Some((start, target)) = app.tl.ghost.take() {
                let same = app.project.clip(clip).map(|c| (c.start - start).abs() < 1e-6).unwrap_or(true)
                    && target == Some(orig_track);
                if !same {
                    app.apply("Move clip", |p| match target {
                        Some(tid) => {
                            edit::move_clip(p, clip, start, Some(tid));
                        }
                        None => {
                            let last_v = p.tracks.iter().rposition(|t| t.kind == TrackKind::Video).unwrap_or(0);
                            let idx = edit::insert_track(p, TrackKind::Video, last_v + 1);
                            let tid = p.tracks[idx].id;
                            edit::move_clip(p, clip, start, Some(tid));
                        }
                    });
                }
            }
        }
        if matches!(app.tl.drag, TlDrag::TrimStart { .. } | TlDrag::TrimEnd { .. }) {
            edit::cleanup_tracks(&mut app.project);
        }
        app.tl.drag = TlDrag::None;
        app.tl.ghost = None;
        app.tl.snap_line = None;
    }

    if resp.clicked() {
        if let Some(pp) = pointer {
            match hit_test(&app.project, rows, g, pp) {
                Hit::Key(id, kt) => {
                    app.selected = Some(id);
                    app.tl.key_sel = Some((id, kt));
                    if let Some(c) = app.project.clip(id) {
                        let at = c.start + kt;
                        app.pause();
                        app.seek(at);
                    }
                }
                Hit::Clip(id, _) => {
                    app.selected = Some(id);
                    app.tl.key_sel = None;
                }
                h => {
                    app.tl.key_sel = None;
                    if h != Hit::Ruler {
                        app.selected = None;
                    }
                    let t = g.t_of(pp.x).max(0.0);
                    app.seek(t);
                }
            }
        }
    }
    if resp.secondary_clicked() {
        if let Some(pp) = pointer {
            app.tl.context_key = None;
            app.tl.context_clip = match hit_test(&app.project, rows, g, pp) {
                Hit::Key(id, kt) => {
                    app.selected = Some(id);
                    app.tl.key_sel = Some((id, kt));
                    app.tl.context_key = Some((id, kt));
                    Some(id)
                }
                Hit::Clip(id, _) => {
                    app.selected = Some(id);
                    Some(id)
                }
                _ => None,
            };
        }
    }
    resp.context_menu(|ui| context_menu(app, ui));

    // Drops from the library.
    if let Some(item) = resp.dnd_release_payload::<DragItem>() {
        if let Some(pp) = pointer {
            let raw = g.t_of(pp.x).max(0.0);
            let (t, _) = snap(app, raw, None, g);
            let hit = hit_test(&app.project, rows, g, pp);
            let row_track = match hit {
                Hit::Row(ti) => Some(ti),
                Hit::Clip(cid, _) => app.project.find_clip(cid).map(|x| x.0),
                _ => None,
            };
            match &*item {
                DragItem::Media(mid) => {
                    if hit == Hit::AboveRows {
                        let mid = *mid;
                        let id = app.apply("Add clip", |p| {
                            let kind = match p.media(mid).map(|m| m.kind) {
                                Some(MediaKind::Audio) => TrackKind::Audio,
                                _ => TrackKind::Video,
                            };
                            let at = if kind == TrackKind::Video {
                                p.tracks.iter().rposition(|t| t.kind == TrackKind::Video).map(|i| i + 1).unwrap_or(0)
                            } else {
                                p.tracks.len()
                            };
                            let idx = edit::insert_track(p, kind, at);
                            edit::add_media(p, mid, t, Some(idx))
                        });
                        app.selected = id;
                    } else {
                        app.add_media_to_timeline(*mid, Some((t, row_track)));
                    }
                }
                DragItem::Text(i) => app.add_text_preset(*i, Some(t)),
                DragItem::Solid(c) => app.add_solid(*c, Some(t)),
                DragItem::Transition(k) => match hit {
                    Hit::Clip(cid, _) => app.apply_transition(cid, *k),
                    _ => app.toast("Drop transitions onto a clip"),
                },
                DragItem::Filter(f) => match hit {
                    Hit::Clip(cid, _) => app.apply_filter(cid, *f),
                    _ => app.toast("Drop filters onto a clip"),
                },
                DragItem::Effect(k) => match hit {
                    Hit::Clip(cid, _) if app.project.clip(cid).map(|c| app.clip_is_visual(c)).unwrap_or(false) => {
                        app.add_effect_to_clip(cid, *k)
                    }
                    _ => app.add_effect_layer(*k, Some(t)),
                },
                DragItem::Element(k) => app.add_element(*k, Some(t)),
                DragItem::Sound(k) => app.add_sound(*k, Some(t)),
                DragItem::Lut(l) => match hit {
                    Hit::Clip(cid, _) => app.apply_lut(cid, Some(LutChoice::Builtin(*l))),
                    _ => app.toast("Drop LUTs onto a clip"),
                },
            }
        }
    }
}

fn key_menu(app: &mut LumacutApp, ui: &mut Ui, id: Id, kt: f64) {
    let Some(c) = app.project.clip(id) else { return };
    let start = c.start;
    let (cur_ease, cur_curve) = c.curve_at(kt).unwrap_or((Ease::EaseInOut, None));
    let props: Vec<String> = c.animated_props().into_iter().filter(|p| c.has_key(*p, kt)).map(|p| p.label(c)).collect();
    ui.label(RichText::new(format!("Keyframe at {:.2}s", kt)).strong());
    ui.label(RichText::new(props.join(", ")).small().color(theme::TEXT_DIM));
    ui.separator();
    if ui.button("Go to keyframe").clicked() {
        app.pause();
        app.seek(start + kt);
        ui.close();
    }
    if ui.button("Delete keyframe").clicked() {
        app.apply("Delete keyframe", |p| {
            if let Some(c) = p.clip_mut(id) {
                c.delete_keys_at(kt);
            }
        });
        app.tl.key_sel = None;
        ui.close();
    }
    ui.separator();
    ui.label(RichText::new("Curve to next keyframe").small().color(theme::TEXT_DIM));
    for e in Ease::ALL {
        let sel = cur_curve.is_none() && cur_ease == e;
        if ui.selectable_label(sel, e.label()).clicked() {
            app.apply("Keyframe curve", |p| {
                if let Some(c) = p.clip_mut(id) {
                    c.set_curve_at(kt, e, None);
                }
            });
            ui.close();
        }
    }
    if ui.selectable_label(cur_curve.is_some(), "Custom… (Keyframes tab)").clicked() {
        app.pause();
        app.seek(start + kt);
        app.insp_tab = crate::app::InspTab::Keyframes;
        ui.close();
    }
}

fn context_menu(app: &mut LumacutApp, ui: &mut Ui) {
    if let Some((id, kt)) = app.tl.context_key {
        key_menu(app, ui, id, kt);
        return;
    }
    let Some(id) = app.tl.context_clip else {
        if ui.button("Paste here").clicked() {
            app.paste();
            ui.close();
        }
        if ui.button("Add video track").clicked() {
            app.apply("Add track", |p| {
                let at = p.tracks.iter().rposition(|t| t.kind == TrackKind::Video).map(|i| i + 1).unwrap_or(0);
                edit::insert_track(p, TrackKind::Video, at);
            });
            ui.close();
        }
        if ui.button("Add audio track").clicked() {
            app.apply("Add track", |p| {
                let n = p.tracks.len();
                edit::insert_track(p, TrackKind::Audio, n);
            });
            ui.close();
        }
        if ui.button("Close gaps on main track").clicked() {
            app.apply("Close gaps", |p| {
                if let Some(i) = edit::first_track_of(p, TrackKind::Video) {
                    edit::close_gaps(p, i);
                }
            });
            ui.close();
        }
        return;
    };
    app.selected = Some(id);
    let items: [(&str, u8); 11] = [
        ("Split at playhead", 0),
        ("Copy", 1),
        ("Cut", 2),
        ("Duplicate", 3),
        ("Delete", 4),
        ("Ripple delete", 5),
        ("Freeze frame", 6),
        ("Extract audio", 7),
        ("Remove transition", 8),
        ("Reset transform", 9),
        ("Reset color & filter", 10),
    ];
    for (label, a) in items {
        if ui.button(label).clicked() {
            match a {
                0 => app.split(),
                1 => app.copy_selected(),
                2 => app.cut_selected(),
                3 => app.duplicate_selected(),
                4 => app.delete_selected(false),
                5 => app.delete_selected(true),
                6 => app.freeze_selected(),
                7 => app.detach_audio_selected(),
                8 => {
                    app.apply("Remove transition", |p| {
                        if let Some(c) = p.clip_mut(id) {
                            c.transition_in = None;
                        }
                    });
                }
                9 => {
                    app.apply("Reset transform", |p| {
                        if let Some(c) = p.clip_mut(id) {
                            c.transform = Transform::default();
                            c.crop = Crop::default();
                            c.flip_h = false;
                            c.flip_v = false;
                        }
                    });
                }
                _ => {
                    app.apply("Reset color", |p| {
                        if let Some(c) = p.clip_mut(id) {
                            c.color = ColorAdjust::default();
                            c.filter = FilterPreset::None;
                        }
                    });
                }
            }
            ui.close();
        }
    }
}

fn nice_step(pps: f32, fps: f64) -> f64 {
    let min_px = 90.0;
    let frame = 1.0 / fps;
    for s in [frame, frame * 5.0, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0] {
        if s as f32 * pps >= min_px {
            return s;
        }
    }
    7200.0
}

fn ruler_label(t: f64, step: f64, fps: f64) -> String {
    if step < 1.0 {
        let f = ((t - t.floor()) * fps).round() as i64;
        if f == 0 {
            format!("{:02}:{:02}", (t / 60.0) as i64, t as i64 % 60)
        } else {
            format!("{f}f")
        }
    } else {
        let s = t.round() as i64;
        if s >= 3600 {
            format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
        } else {
            format!("{:02}:{:02}", s / 60, s % 60)
        }
    }
}

fn paint(app: &mut LumacutApp, ui: &mut Ui, rows: &[Row], g: &Geo) {
    let painter = ui.painter_at(g.content);
    painter.rect_filled(g.content, 0, theme::BG);
    let rows_clip = Rect::from_min_max(Pos2::new(g.content.left(), g.rows_top), g.content.max);
    let rp = ui.painter_at(rows_clip);
    let fps = app.project.settings.fps;
    let duration = app.project.duration();

    // Track backgrounds + end-of-timeline shade.
    for r in rows {
        let rr = g.row_rect(r);
        rp.rect_filled(rr, 0, Color32::from_rgb(0x1b, 0x1b, 0x1f));
    }
    let end_x = g.x_of(duration);
    if end_x < g.content.right() {
        rp.rect_filled(Rect::from_min_max(Pos2::new(end_x.max(g.content.left()), g.rows_top), g.content.max), 0, Color32::from_black_alpha(60));
    }

    // Drop indicator for library drags.
    let dnd = egui::DragAndDrop::payload::<DragItem>(ui.ctx());
    let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| g.content.contains(*p));
    let dnd_target_clip = match (&dnd, hover) {
        (Some(item), Some(hp)) if matches!(**item, DragItem::Transition(_) | DragItem::Filter(_) | DragItem::Effect(_) | DragItem::Lut(_)) => match hit_test(&app.project, rows, g, hp) {
            Hit::Clip(id, _) => Some(id),
            _ => None,
        },
        _ => None,
    };

    let vis_t0 = g.t_of(g.content.left());
    let vis_t1 = g.t_of(g.content.right());
    let selected = app.selected;
    let local_ph = app.playhead;

    for r in rows {
        let rr = g.row_rect(r);
        if !rows_clip.intersects(rr) {
            continue;
        }
        let track = &app.project.tracks[r.track];
        let dim = track.hidden || track.muted;
        for c in &track.clips {
            if c.end() < vis_t0 || c.start > vis_t1 {
                continue;
            }
            let is_moving = matches!(app.tl.drag, TlDrag::Move { clip, .. } if clip == c.id) && app.tl.ghost.is_some();
            let x0 = g.x_of(c.start);
            let x1 = g.x_of(c.end());
            let cr = Rect::from_min_max(Pos2::new(x0, rr.top() + 1.0), Pos2::new(x1.max(x0 + 2.0), rr.bottom() - 1.0));
            let alpha = if is_moving { 0.35 } else if dim { 0.5 } else { 1.0 };
            draw_clip(app, &rp, c, cr, g, track.kind, alpha, selected == Some(c.id) || dnd_target_clip == Some(c.id), local_ph);
        }
    }

    // Ghost while moving.
    if let (TlDrag::Move { clip, .. }, Some((start, target))) = (app.tl.drag, app.tl.ghost) {
        if let Some(c) = app.project.clip(clip) {
            let x0 = g.x_of(start);
            let x1 = g.x_of(start + c.duration);
            let row = match target {
                Some(tid) => rows.iter().find(|r| app.project.tracks[r.track].id == tid).map(|r| g.row_rect(r)),
                None => {
                    let y = g.rows_top - g.scroll_y;
                    Some(Rect::from_min_max(Pos2::new(g.content.left(), y), Pos2::new(g.content.right(), y + NEW_TRACK_ZONE)))
                }
            };
            if let Some(rr) = row {
                let gr = Rect::from_min_max(Pos2::new(x0, rr.top() + 1.0), Pos2::new(x1, rr.bottom() - 1.0));
                let col = clip_color(&app.project, c);
                rp.rect_filled(gr, 5, col.gamma_multiply(0.9));
                rp.rect_stroke(gr, 5, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
                rp.text(gr.left_top() + egui::vec2(6.0, 3.0), Align2::LEFT_TOP, &c.name, FontId::proportional(11.0), Color32::WHITE);
            }
        }
    }

    // DnD insertion line.
    if let (Some(_), Some(hp)) = (&dnd, hover) {
        if dnd_target_clip.is_none() {
            painter.line_segment([Pos2::new(hp.x, g.rows_top), Pos2::new(hp.x, g.content.bottom())], Stroke::new(2.0, theme::ACCENT));
        }
    }

    // Ruler.
    let ruler = Rect::from_min_size(g.content.min, egui::vec2(g.content.width(), RULER_H));
    painter.rect_filled(ruler, 0, theme::PANEL);
    painter.line_segment([ruler.left_bottom(), ruler.right_bottom()], Stroke::new(1.0, theme::BORDER));
    let step = nice_step(g.pps, fps);
    let minor = step / 5.0;
    let mut t = (vis_t0 / minor).floor() * minor;
    while t <= vis_t1 {
        let x = g.x_of(t);
        let major = ((t / step).round() * step - t).abs() < minor * 0.01;
        let h = if major { 10.0 } else { 4.0 };
        painter.line_segment([Pos2::new(x, ruler.bottom() - h), Pos2::new(x, ruler.bottom())], Stroke::new(1.0, theme::TEXT_DIM));
        if major && t >= -1e-9 {
            painter.text(Pos2::new(x + 3.0, ruler.top() + 3.0), Align2::LEFT_TOP, ruler_label(t.max(0.0), step, fps), FontId::proportional(10.5), theme::TEXT_DIM);
        }
        t += minor;
    }

    // Snap guide.
    if let Some(st) = app.tl.snap_line {
        let x = g.x_of(st);
        painter.line_segment([Pos2::new(x, g.rows_top), Pos2::new(x, g.content.bottom())], Stroke::new(1.0, Color32::from_rgb(255, 220, 60)));
    }

    // Playhead.
    let px = g.x_of(app.playhead);
    if px >= g.content.left() && px <= g.content.right() {
        painter.line_segment([Pos2::new(px, g.content.top()), Pos2::new(px, g.content.bottom())], Stroke::new(1.5, theme::PLAYHEAD));
        let tri = vec![Pos2::new(px - 6.0, g.content.top()), Pos2::new(px + 6.0, g.content.top()), Pos2::new(px, g.content.top() + 9.0)];
        painter.add(egui::Shape::convex_polygon(tri, theme::PLAYHEAD, Stroke::NONE));
    }

    // Vertical scrollbar indicator.
    let (_, total_h) = build_rows(&app.project);
    let area_h = g.content.height() - RULER_H;
    if total_h > area_h {
        let frac = area_h / total_h;
        let y0 = g.rows_top + (app.tl.scroll_y / total_h) * area_h;
        let bar = Rect::from_min_size(Pos2::new(g.content.right() - 5.0, y0), egui::vec2(4.0, area_h * frac));
        painter.rect_filled(bar, 2, theme::BORDER);
    }

    if app.project.tracks.iter().all(|t| t.clips.is_empty()) {
        painter.text(
            Pos2::new(g.content.center().x, g.rows_top + 60.0),
            Align2::CENTER_CENTER,
            "Drag media here to start editing",
            FontId::proportional(14.0),
            theme::TEXT_DIM,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_clip(app: &LumacutApp, p: &egui::Painter, c: &Clip, cr: Rect, g: &Geo, kind: TrackKind, alpha: f32, selected: bool, playhead: f64) {
    let base = clip_color(&app.project, c);
    let r = CornerRadius::same(5);
    p.rect_filled(cr, r, base.gamma_multiply(alpha));
    let inner = p.with_clip_rect(cr.intersect(p.clip_rect()));
    let media = c.media_id().and_then(|id| app.project.media(id));
    let thumbs = c.media_id().and_then(|id| app.media.thumbs.get(&id));

    // Filmstrip (video tracks).
    if kind == TrackKind::Video {
        if let (Some(th), Some(m)) = (thumbs, media) {
            if !th.frames.is_empty() {
                let strip_h = cr.height() - 16.0;
                let tex0 = &th.frames[0];
                let aspect = tex0.resolution_vec2().x / tex0.resolution_vec2().y;
                let tw = (strip_h * aspect).max(8.0);
                let vis_l = cr.left().max(p.clip_rect().left());
                let vis_r = cr.right().min(p.clip_rect().right());
                let mut x = cr.left() + ((vis_l - cr.left()) / tw).floor() * tw;
                while x < vis_r {
                    let t_mid = g.t_of(x + tw / 2.0).clamp(c.start, c.end());
                    let src = if m.kind == MediaKind::Image { 0.0 } else { c.source_time(t_mid) };
                    let idx = if th.interval.is_finite() && th.interval > 0.0 {
                        ((src / th.interval) as usize).min(th.frames.len() - 1)
                    } else {
                        0
                    };
                    let tr = Rect::from_min_size(Pos2::new(x, cr.top() + 16.0), egui::vec2(tw, strip_h));
                    inner.image(
                        th.frames[idx].id(),
                        tr,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::from_white_alpha((255.0 * alpha * 0.9) as u8),
                    );
                    x += tw;
                }
            }
        }
    }

    // Waveform (audio tracks, and the lower part of video clips with audio).
    if let (Some(th), Some(_m)) = (thumbs, media) {
        if let Some(wave) = &th.wave {
            if kind == TrackKind::Audio || c.volume > 0.0 {
                let (top, bot) = if kind == TrackKind::Audio {
                    (cr.top() + 14.0, cr.bottom() - 2.0)
                } else {
                    (cr.bottom() - 14.0, cr.bottom() - 1.0)
                };
                let mid = (top + bot) / 2.0;
                let half = (bot - top) / 2.0;
                let col = if kind == TrackKind::Audio {
                    Color32::from_rgb(120, 230, 160).gamma_multiply(alpha)
                } else {
                    Color32::from_rgba_unmultiplied(160, 240, 200, 150)
                };
                if kind == TrackKind::Video {
                    inner.rect_filled(Rect::from_min_max(Pos2::new(cr.left(), top), Pos2::new(cr.right(), bot)), 0, Color32::from_black_alpha(90));
                }
                let x_start = cr.left().max(p.clip_rect().left()).floor() as i32;
                let x_end = cr.right().min(p.clip_rect().right()).ceil() as i32;
                let gain = c.volume.min(2.0);
                let pps_src = lumacut_media::assets::PEAKS_PER_SEC;
                for xi in (x_start..x_end).step_by(2) {
                    let t0 = g.t_of(xi as f32);
                    let t1 = g.t_of(xi as f32 + 2.0);
                    let s0 = (c.source_time(t0) * pps_src).max(0.0) as usize;
                    let s1 = ((c.source_time(t1) * pps_src).max(0.0) as usize).max(s0 + 1);
                    let mut pk = 0f32;
                    for i in s0..s1.min(wave.len()) {
                        pk = pk.max(wave[i]);
                    }
                    // dB scale (-48..0 dB) so quiet material stays readable.
                    let lin = (pk * gain).min(1.0);
                    let db = if lin > 0.0 { 20.0 * lin.log10() } else { -96.0 };
                    let a = ((db + 48.0) / 48.0).clamp(0.0, 1.0) * half;
                    if a > 0.3 {
                        inner.line_segment([Pos2::new(xi as f32, mid - a), Pos2::new(xi as f32, mid + a)], Stroke::new(1.5, col));
                    }
                }
            }
        }
    }

    // Text clips: preview of the text.
    if let ClipContent::Text(tc) = &c.content {
        let txt: String = tc.text.replace('\n', " ");
        inner.text(cr.left_center() + egui::vec2(8.0, 6.0), Align2::LEFT_CENTER, txt, FontId::proportional(12.0), Color32::WHITE.gamma_multiply(alpha));
    }
    if let ClipContent::Solid { color } = &c.content {
        let sw = Rect::from_min_size(cr.left_top() + egui::vec2(6.0, 18.0), egui::vec2(18.0, (cr.height() - 24.0).max(6.0)));
        inner.rect_filled(sw, 3, Color32::from_rgb(color[0], color[1], color[2]));
    }

    // Header strip: name + badges.
    let head = Rect::from_min_size(cr.min, egui::vec2(cr.width(), 15.0));
    inner.rect_filled(head, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, Color32::from_black_alpha(90));
    let mut label = c.name.clone();
    if (c.speed - 1.0).abs() > 1e-3 {
        label = format!("{:.2}x · {label}", c.speed);
    }
    if c.freeze {
        label = format!("❄ {label}");
    }
    if c.filter != FilterPreset::None {
        label = format!("{label} · {}", c.filter.label());
    }
    let offline = c.media_id().map(|id| app.media.offline.contains(&id)).unwrap_or(false);
    if offline {
        label = format!("OFFLINE · {label}");
    }
    inner.text(
        head.left_center() + egui::vec2(5.0, 0.0),
        Align2::LEFT_CENTER,
        format!("{label}  {}", short_duration(c.duration)),
        FontId::proportional(10.5),
        if offline { theme::DANGER } else { Color32::WHITE },
    );

    // Transition marker.
    if let Some(tr) = c.transition_in {
        let w = (tr.duration as f32 * g.pps).max(10.0);
        let mr = Rect::from_min_max(Pos2::new(cr.left() - w, cr.top() + 18.0), Pos2::new(cr.left() + 2.0, cr.bottom() - 4.0));
        p.rect_filled(mr, 3, Color32::from_rgba_unmultiplied(31, 209, 216, 70));
        p.rect_stroke(mr, 3, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
        p.text(mr.center(), Align2::CENTER_CENTER, "⧖", FontId::proportional(12.0), Color32::WHITE);
    }

    // Fades (audio) as ramps.
    let fade_col = Color32::from_white_alpha(140);
    if c.audio_fade_in > 0.0 {
        let fx = cr.left() + c.audio_fade_in as f32 * g.pps;
        inner.line_segment([Pos2::new(cr.left(), cr.bottom()), Pos2::new(fx, cr.top() + 15.0)], Stroke::new(1.0, fade_col));
    }
    if c.audio_fade_out > 0.0 {
        let fx = cr.right() - c.audio_fade_out as f32 * g.pps;
        inner.line_segment([Pos2::new(fx, cr.top() + 15.0), Pos2::new(cr.right(), cr.bottom())], Stroke::new(1.0, fade_col));
    }

    // Keyframe diamonds (every animated property), joined by a thin track.
    let key_times = c.key_times();
    let y = cr.bottom() - KEY_Y;
    if key_times.len() > 1 {
        let xa = key_x(g, c, key_times[0], cr.left(), cr.right());
        let xb = key_x(g, c, key_times[key_times.len() - 1], cr.left(), cr.right());
        inner.line_segment([Pos2::new(xa, y), Pos2::new(xb, y)], Stroke::new(1.0, Color32::from_white_alpha(70)));
    }
    let key_sel = app.tl.key_sel.filter(|(id, _)| *id == c.id).map(|(_, t)| t);
    for kt in key_times {
        let x = key_x(g, c, kt, cr.left(), cr.right());
        let on = ((c.start + kt) - playhead).abs() < 0.5 / app.project.settings.fps;
        let sel = key_sel.map(|s| (s - kt).abs() < 1e-3).unwrap_or(false);
        let s = if sel { 5.5 } else { 4.5 };
        let pts = vec![Pos2::new(x, y - s), Pos2::new(x + s, y), Pos2::new(x, y + s), Pos2::new(x - s, y)];
        let fill = if sel || on { theme::ACCENT } else { Color32::WHITE };
        let stroke = if sel { Stroke::new(1.5, Color32::WHITE) } else { Stroke::new(1.0, Color32::BLACK) };
        inner.add(egui::Shape::convex_polygon(pts, fill, stroke));
    }

    // Selection border with trim handles.
    if selected {
        p.rect_stroke(cr, r, Stroke::new(2.0, Color32::WHITE), StrokeKind::Inside);
        for x in [cr.left() + 3.0, cr.right() - 3.0] {
            p.line_segment([Pos2::new(x, cr.center().y - 8.0), Pos2::new(x, cr.center().y + 8.0)], Stroke::new(2.5, Color32::WHITE));
        }
    } else {
        p.rect_stroke(cr, r, Stroke::new(1.0, Color32::from_black_alpha(120)), StrokeKind::Inside);
    }
}
