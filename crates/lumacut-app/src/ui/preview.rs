//! Player panel: preview image, on-canvas transform gizmo, transport.

use crate::app::{GizmoMode, LumacutApp};
use crate::theme;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use lumacut_core::anim::{eval_param, set_param_at};
use lumacut_core::*;

fn upload_frame(app: &mut LumacutApp, ui: &Ui) {
    let guard = app.engine.latest.lock();
    if let Some(f) = guard.as_ref() {
        if f.seq != app.preview.seq {
            let img = egui::ColorImage::from_rgba_unmultiplied([f.image.w as usize, f.image.h as usize], &f.image.data);
            match &mut app.preview.texture {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => {
                    app.preview.texture = Some(ui.ctx().load_texture("preview", img, egui::TextureOptions::LINEAR));
                }
            }
            app.preview.seq = f.seq;
            app.preview.frame_size = (f.image.w, f.image.h);
            app.preview.quads = f.quads.clone();
            app.preview.render_ms = f.render_ms;
        }
    }
}

pub fn preview(app: &mut LumacutApp, ui: &mut Ui) {
    upload_frame(app, ui);

    // Top bar.
    ui.horizontal(|ui| {
        ui.label(RichText::new("Player").strong());
        ui.add_space(8.0);
        let s = &app.project.settings;
        let cur = format!("{}:{}", s.width, s.height);
        egui::ComboBox::from_id_salt("ratio")
            .selected_text(ratio_label(s.width, s.height))
            .width(120.0)
            .show_ui(ui, |ui| {
                for (label, w, h) in RATIOS {
                    if ui.selectable_label(cur == format!("{w}:{h}"), *label).clicked() {
                        let (w, h) = (*w, *h);
                        app.apply("Canvas ratio", |p| {
                            p.settings.width = w;
                            p.settings.height = h;
                        });
                    }
                }
            });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let fm = if app.focus_mode { "⤡ Exit focus" } else { "⤢ Focus" };
            if ui.small_button(fm).on_hover_text("Large player (F11)").clicked() {
                app.focus_mode = !app.focus_mode;
            }
            if ui.small_button("📷").on_hover_text("Save current frame as PNG").clicked() {
                app.snapshot();
            }
            egui::ComboBox::from_id_salt("pq")
                .selected_text(format!("{}p", app.settings.preview_height))
                .width(64.0)
                .show_ui(ui, |ui| {
                    for h in [270u32, 360, 540, 720] {
                        if ui.selectable_label(app.settings.preview_height == h, format!("{h}p")).clicked() {
                            app.settings.preview_height = h;
                            app.engine.set_height(h);
                            app.settings.save();
                        }
                    }
                })
                .response
                .on_hover_text("Preview quality — lower is faster on older PCs");
        });
    });

    let controls_h = 44.0;
    let avail = ui.available_rect_before_wrap();
    let area = Rect::from_min_max(avail.min, Pos2::new(avail.right(), avail.bottom() - controls_h));
    ui.allocate_rect(area, Sense::hover());
    let aspect = app.project.settings.aspect();
    let (w, h) = if area.width() / area.height().max(1.0) > aspect {
        (area.height() * aspect, area.height())
    } else {
        (area.width(), area.width() / aspect)
    };
    let canvas = Rect::from_center_size(area.center(), Vec2::new(w, h));
    let painter = ui.painter_at(area);
    painter.rect_filled(canvas, 0, Color32::BLACK);
    if let Some(tex) = &app.preview.texture {
        painter.image(tex.id(), canvas, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
    if app.project.duration() == 0.0 {
        painter.text(canvas.center(), Align2::CENTER_CENTER, "Import media and drag it to the timeline", FontId::proportional(15.0), theme::TEXT_DIM);
    }

    gizmo(app, ui, canvas);

    // Transport.
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let fps = app.project.settings.fps;
        ui.label(RichText::new(timecode(app.playhead, fps)).monospace().color(theme::ACCENT));
        ui.label(RichText::new(format!("/ {}", timecode(app.project.duration(), fps))).monospace().color(theme::TEXT_DIM));
        // Centre the transport group, but always leave room for the volume slider.
        const GROUP_W: f32 = 250.0;
        const VOLUME_W: f32 = 150.0;
        let total_w = ui.available_width();
        ui.add_space(((total_w - GROUP_W) / 2.0).min(total_w - GROUP_W - VOLUME_W).max(8.0));
        if ui.button("⏮").on_hover_text("Start (Home)").clicked() {
            app.pause();
            app.seek(0.0);
        }
        if ui.button("⏪").on_hover_text("Previous edit (↑)").clicked() {
            app.jump_edit(false);
        }
        if ui.button("◀").on_hover_text("Previous frame (←)").clicked() {
            app.step_frames(-1);
        }
        let play = egui::Button::new(RichText::new(if app.playing { "  ⏸  " } else { "  ▶  " }).size(16.0).color(Color32::BLACK))
            .fill(theme::ACCENT)
            .corner_radius(16);
        if ui.add(play).on_hover_text("Play / pause (Space)").clicked() {
            app.toggle_play();
        }
        if ui.button("▶|").on_hover_text("Next frame (→)").clicked() {
            app.step_frames(1);
        }
        if ui.button("⏩").on_hover_text("Next edit (↓)").clicked() {
            app.jump_edit(true);
        }
        if ui.button("⏭").on_hover_text("End (End)").clicked() {
            app.pause();
            let d = app.project.duration();
            app.seek(d);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut v = app.settings.master_volume;
            ui.spacing_mut().slider_width = 90.0;
            if ui.add(egui::Slider::new(&mut v, 0.0..=1.5).show_value(false)).on_hover_text("Preview volume").changed() {
                app.settings.master_volume = v;
                app.audio.set_volume(v);
            }
            ui.label("🔊");
        });
    });
}

const RATIOS: &[(&str, u32, u32)] = &[
    ("16:9 Landscape", 1920, 1080),
    ("9:16 TikTok/Reels", 1080, 1920),
    ("1:1 Square", 1080, 1080),
    ("4:5 Instagram", 1080, 1350),
    ("4:3 Classic", 1440, 1080),
    ("21:9 Cinema", 2560, 1080),
    ("16:9 4K", 3840, 2160),
    ("16:9 720p", 1280, 720),
];

fn ratio_label(w: u32, h: u32) -> String {
    RATIOS.iter().find(|(_, rw, rh)| *rw == w && *rh == h).map(|r| r.0.to_string()).unwrap_or_else(|| format!("{w}×{h}"))
}

fn transform_at(c: &Clip, t: f64) -> [f32; 4] {
    let lt = t - c.start;
    [
        eval_param(&c.transform.x, lt),
        eval_param(&c.transform.y, lt),
        eval_param(&c.transform.scale, lt),
        eval_param(&c.transform.rotation, lt),
    ]
}

/// Sampled screen-space path of a clip's position keyframes plus one
/// (screen point, timeline time) per keyframe. None when not animated.
fn motion_path(c: &Clip, canvas: Rect) -> Option<(Vec<Pos2>, Vec<(Pos2, f64)>)> {
    let (kx, ky) = (&c.transform.x.keys, &c.transform.y.keys);
    if kx.len() + ky.len() < 2 {
        return None;
    }
    let to_screen = |lt: f64| {
        Pos2::new(
            canvas.left() + canvas.width() * (0.5 + eval_param(&c.transform.x, lt)),
            canvas.top() + canvas.height() * (0.5 + eval_param(&c.transform.y, lt)),
        )
    };
    let mut times: Vec<f64> = kx.iter().chain(ky.iter()).map(|k| k.t).collect();
    times.sort_by(|a, b| a.total_cmp(b));
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let (t0, t1) = (times[0], times[times.len() - 1]);
    if t1 - t0 < 1e-3 {
        return None;
    }
    let n = 120;
    let line: Vec<Pos2> = (0..=n).map(|i| to_screen(t0 + (t1 - t0) * i as f64 / n as f64)).collect();
    let dots = times.iter().map(|t| (to_screen(*t), c.start + t)).collect();
    Some((line, dots))
}

fn point_in_quad(q: &[Pos2; 4], p: Pos2) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross != 0.0 {
            if sign == 0.0 {
                sign = cross.signum();
            } else if sign != cross.signum() {
                return false;
            }
        }
    }
    true
}

fn gizmo(app: &mut LumacutApp, ui: &mut Ui, canvas: Rect) {
    let (fw, _) = app.preview.frame_size;
    if fw == 0 {
        return;
    }
    let k = canvas.width() / fw as f32;
    let to_screen = |c: [f32; 2]| Pos2::new(canvas.left() + c[0] * k, canvas.top() + c[1] * k);
    let quads: Vec<(Id, [Pos2; 4])> = app
        .preview
        .quads
        .iter()
        .map(|q| (q.clip_id, [to_screen(q.corners[0]), to_screen(q.corners[1]), to_screen(q.corners[2]), to_screen(q.corners[3])]))
        .collect();
    let resp = ui.interact(canvas, egui::Id::unique("preview-canvas"), Sense::click_and_drag());
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let sel_quad = app.selected.and_then(|id| quads.iter().find(|(qid, _)| *qid == id)).map(|(_, q)| *q);
    let painter = ui.painter_at(canvas.expand(30.0));

    // Handles.
    let rot_handle = sel_quad.map(|q| {
        let top_mid = q[0].lerp(q[1], 0.5);
        let center = q[0].lerp(q[2], 0.5);
        let dir = (top_mid - center).normalized();
        top_mid + dir * 22.0
    });

    if resp.drag_started() {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
            let mut mode = None;
            if let (Some(q), Some(rh)) = (sel_quad, rot_handle) {
                if origin.distance(rh) < 10.0 {
                    mode = Some(GizmoMode::Rotate);
                } else if q.iter().any(|c| c.distance(origin) < 10.0) {
                    mode = Some(GizmoMode::Scale);
                } else if point_in_quad(&q, origin) {
                    mode = Some(GizmoMode::Move);
                }
            }
            if mode.is_none() {
                // Pick the top-most layer under the pointer.
                if let Some((id, _)) = quads.iter().rev().find(|(_, q)| point_in_quad(q, origin)) {
                    app.selected = Some(*id);
                    mode = Some(GizmoMode::Move);
                }
            }
            if let (Some(m), Some(id)) = (mode, app.selected) {
                let locked = app.project.find_clip(id).map(|(ti, _)| app.project.tracks[ti].locked).unwrap_or(true);
                if let (Some(c), false) = (app.project.clip(id), locked) {
                    let t = app.playhead;
                    let start = transform_at(c, t);
                    app.pause();
                    app.checkpoint("Transform");
                    app.preview.gizmo = Some((m, id, origin, start));
                }
            }
        }
    }

    if let (Some((mode, id, origin, start)), Some(pp), true) = (app.preview.gizmo, pointer, resp.dragged()) {
        let t = app.playhead;
        let center = Pos2::new(
            canvas.left() + canvas.width() * (0.5 + start[0]),
            canvas.top() + canvas.height() * (0.5 + start[1]),
        );
        let mut guides = (false, false);
        if let Some(c) = app.project.clip_mut(id) {
            let lt = t - c.start;
            match mode {
                GizmoMode::Move => {
                    let mut nx = start[0] + (pp.x - origin.x) / canvas.width();
                    let mut ny = start[1] + (pp.y - origin.y) / canvas.height();
                    let snap = 6.0 / canvas.width();
                    if nx.abs() < snap {
                        nx = 0.0;
                        guides.0 = true;
                    }
                    if ny.abs() < 6.0 / canvas.height() {
                        ny = 0.0;
                        guides.1 = true;
                    }
                    set_param_at(&mut c.transform.x, lt, nx);
                    set_param_at(&mut c.transform.y, lt, ny);
                }
                GizmoMode::Scale => {
                    let d0 = origin.distance(center).max(1.0);
                    let d1 = pp.distance(center);
                    let s = (start[2] * d1 / d0).clamp(0.02, 20.0);
                    set_param_at(&mut c.transform.scale, lt, s);
                }
                GizmoMode::Rotate => {
                    let a0 = (origin - center).angle();
                    let a1 = (pp - center).angle();
                    let mut r = start[3] + (a1 - a0).to_degrees();
                    for snap in [-180.0f32, -90.0, 0.0, 90.0, 180.0] {
                        if (r - snap).abs() < 3.0 {
                            r = snap;
                        }
                    }
                    set_param_at(&mut c.transform.rotation, lt, r);
                }
            }
        }
        app.preview.guides = guides;
        app.changed();
    }
    if resp.drag_stopped() {
        app.preview.gizmo = None;
        app.preview.guides = (false, false);
    }
    // Motion path of the selected clip (when its position is keyframed).
    let path = app.selected.and_then(|id| app.project.clip(id)).and_then(|c| motion_path(c, canvas));
    if resp.clicked() {
        if let Some(pp) = pointer {
            // Clicking a keyframe dot on the path jumps to it.
            let hit_dot = path.as_ref().and_then(|(_, dots)| dots.iter().find(|(p, _)| p.distance(pp) < 7.0).map(|(_, t)| *t));
            if let (Some(t), Some(id)) = (hit_dot, app.selected) {
                app.pause();
                app.seek(t);
                if let Some(c) = app.project.clip(id) {
                    app.tl.key_sel = Some((id, t - c.start));
                }
            } else {
                app.selected = quads.iter().rev().find(|(_, q)| point_in_quad(q, pp)).map(|(id, _)| *id);
            }
        }
    }
    if let Some((line, dots)) = &path {
        let dash = Color32::from_rgba_unmultiplied(255, 255, 255, 150);
        for w in line.windows(2).step_by(2) {
            painter.line_segment([w[0], w[1]], Stroke::new(1.5, dash));
        }
        let ph = app.playhead;
        let fps = app.project.settings.fps.max(1.0);
        for (p, t) in dots {
            let on = (t - ph).abs() < 0.5 / fps;
            let s = 5.0;
            let pts = vec![Pos2::new(p.x, p.y - s), Pos2::new(p.x + s, p.y), Pos2::new(p.x, p.y + s), Pos2::new(p.x - s, p.y)];
            painter.add(egui::Shape::convex_polygon(pts, if on { theme::ACCENT } else { Color32::WHITE }, Stroke::new(1.0, Color32::BLACK)));
        }
        if let Some(hp) = resp.hover_pos() {
            if dots.iter().any(|(p, _)| p.distance(hp) < 7.0) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
    }

    // Draw selection.
    if let Some(q) = sel_quad {
        let stroke = Stroke::new(1.5, theme::ACCENT);
        for i in 0..4 {
            painter.line_segment([q[i], q[(i + 1) % 4]], stroke);
        }
        for c in q {
            painter.circle_filled(c, 4.5, Color32::WHITE);
            painter.circle_stroke(c, 4.5, stroke);
        }
        if let Some(rh) = rot_handle {
            painter.line_segment([q[0].lerp(q[1], 0.5), rh], stroke);
            painter.circle_filled(rh, 5.0, theme::ACCENT);
            painter.text(rh, Align2::CENTER_CENTER, "↻", FontId::proportional(10.0), Color32::BLACK);
        }
        if let Some(hp) = resp.hover_pos() {
            if rot_handle.map(|r| r.distance(hp) < 10.0).unwrap_or(false) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Alias);
            } else if q.iter().any(|c| c.distance(hp) < 10.0) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            } else if point_in_quad(&q, hp) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        }
    }
    let gstroke = Stroke::new(1.0, Color32::from_rgb(255, 80, 160));
    if app.preview.guides.0 {
        painter.line_segment([canvas.center_top(), canvas.center_bottom()], gstroke);
    }
    if app.preview.guides.1 {
        painter.line_segment([canvas.left_center(), canvas.right_center()], gstroke);
    }
}
