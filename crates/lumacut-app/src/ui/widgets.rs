//! Small reusable widgets.

use crate::app::DragItem;
use crate::theme;
use egui::{Color32, Pos2, RichText, Sense, Stroke, Ui, Vec2};
use lumacut_core::keys::{key_curve, KEY_EPS};
use lumacut_core::{AnimProp, Clip, Ease, Keyframe};

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong().color(theme::TEXT));
    ui.add_space(2.0);
}

/// Label column of fixed width.
pub fn label(ui: &mut Ui, text: &str) {
    ui.add_sized([86.0, 20.0], egui::Label::new(RichText::new(text).color(theme::TEXT_DIM)).truncate());
}

/// How a keyframable property is shown in the inspector.
pub struct KeySpec<'a> {
    pub name: &'a str,
    pub prop: AnimProp,
    /// Slider range in display units.
    pub range: std::ops::RangeInclusive<f32>,
    pub to_ui: fn(f32) -> f32,
    pub from_ui: fn(f32) -> f32,
    pub suffix: &'a str,
    /// Reset value (stored units).
    pub default: f32,
}

fn pct_to(v: f32) -> f32 {
    v * 100.0
}
fn pct_from(v: f32) -> f32 {
    v / 100.0
}
fn same(v: f32) -> f32 {
    v
}
fn db_to(v: f32) -> f32 {
    if v <= 0.0 { -60.0 } else { 20.0 * v.log10() }
}
fn db_from(db: f32) -> f32 {
    if db <= -59.9 { 0.0 } else { 10f32.powf(db / 20.0) }
}

impl<'a> KeySpec<'a> {
    /// Stored 0..1-style value shown as a percentage.
    pub fn pct(name: &'a str, prop: AnimProp, lo: f32, hi: f32, default: f32) -> Self {
        Self { name, prop, range: lo..=hi, to_ui: pct_to, from_ui: pct_from, suffix: "%", default }
    }
    pub fn deg(name: &'a str, prop: AnimProp) -> Self {
        Self { name, prop, range: -180.0..=180.0, to_ui: same, from_ui: same, suffix: "°", default: 0.0 }
    }
    pub fn db(name: &'a str, prop: AnimProp) -> Self {
        Self { name, prop, range: -60.0..=12.0, to_ui: db_to, from_ui: db_from, suffix: " dB", default: 1.0 }
    }
}

/// Keyframe diamond; returns the response.
pub fn diamond(ui: &mut Ui, on_key: bool, animated: bool, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size + 8.0), Sense::click());
    let c = rect.center();
    let s = size / 2.0;
    let pts = vec![Pos2::new(c.x, c.y - s), Pos2::new(c.x + s, c.y), Pos2::new(c.x, c.y + s), Pos2::new(c.x - s, c.y)];
    let hover = resp.hovered();
    let col = if on_key {
        theme::ACCENT
    } else if animated || hover {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    let fill = if on_key { col } else { Color32::TRANSPARENT };
    ui.painter().add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.3, col)));
    resp
}

/// Small ◀ / ▶ keyframe navigation arrow; returns true when clicked.
pub fn nav_arrow(ui: &mut Ui, left: bool, enabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(12.0, 18.0), if enabled { Sense::click() } else { Sense::hover() });
    let c = rect.center();
    let d = if left { -1.0 } else { 1.0 };
    let col = if !enabled {
        theme::TEXT_DIM.gamma_multiply(0.35)
    } else if resp.hovered() {
        theme::ACCENT
    } else {
        theme::TEXT
    };
    let pts = vec![Pos2::new(c.x + 3.5 * d, c.y), Pos2::new(c.x - 2.5 * d, c.y - 4.0), Pos2::new(c.x - 2.5 * d, c.y + 4.0)];
    ui.painter().add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
    let tip = if left { "Previous keyframe" } else { "Next keyframe" };
    enabled && resp.on_hover_text(tip).clicked()
}

/// A slider row for any keyframable clip property: ◀ ◆ ▶ keyframe controls
/// and reset. Editing an animated property adds/updates the keyframe at the
/// playhead. Returns a clip-local time to seek to (keyframe navigation).
pub fn key_row(ui: &mut Ui, c: &mut Clip, lt: f64, spec: &KeySpec) -> Option<f64> {
    let p = spec.prop;
    let mut seek = None;
    ui.horizontal(|ui| {
        label(ui, spec.name);
        let cur = c.value_at(p, lt);
        let mut shown = (spec.to_ui)(cur);
        let animated = c.is_prop_animated(p);
        let r = ui.add(
            egui::Slider::new(&mut shown, spec.range.clone()).suffix(spec.suffix).max_decimals(1).clamping(egui::SliderClamping::Never),
        );
        if r.changed() {
            c.set_value_at(p, lt, (spec.from_ui)(shown));
        }
        let keys = c.keys(p);
        let prev = keys.iter().rev().find(|k| k.t < lt - KEY_EPS).map(|k| k.t);
        let next = keys.iter().find(|k| k.t > lt + KEY_EPS).map(|k| k.t);
        if nav_arrow(ui, true, prev.is_some()) {
            seek = prev;
        }
        let on = c.has_key(p, lt);
        let tip = if on { "Remove keyframe" } else { "Add keyframe at playhead" };
        if diamond(ui, on, animated, 10.0).on_hover_text(tip).clicked() {
            c.toggle_key(p, lt);
        }
        if nav_arrow(ui, false, next.is_some()) {
            seek = next;
        }
        if ui.small_button("↺").on_hover_text(if animated { "Remove animation and reset" } else { "Reset" }).clicked() {
            c.keys_mut(p).clear();
            c.prune_keys();
            c.set_static(p, spec.default);
        }
    });
    seek
}

/// Bezier control points that approximate a preset (for "Custom" editing).
pub fn ease_bezier(e: Ease) -> [f32; 4] {
    match e {
        Ease::Linear => [0.0, 0.0, 1.0, 1.0],
        Ease::EaseIn => [0.55, 0.0, 1.0, 0.45],
        Ease::EaseOut => [0.0, 0.55, 0.45, 1.0],
        Ease::Back => [0.34, 1.56, 0.64, 1.0],
        _ => [0.65, 0.0, 0.35, 1.0],
    }
}

fn curve_points(ease: Ease, curve: Option<[f32; 4]>, rect: egui::Rect, lo: f32, hi: f32, n: usize) -> Vec<Pos2> {
    let k = Keyframe { t: 0.0, v: 0.0, ease, curve };
    (0..=n)
        .map(|i| {
            let x = i as f32 / n as f32;
            let y = if ease == Ease::Hold && curve.is_none() { if i == n { 1.0 } else { 0.0 } } else { key_curve(&k, x) };
            Pos2::new(rect.left() + x * rect.width(), rect.bottom() - (y - lo) / (hi - lo) * rect.height())
        })
        .collect()
}

/// Curve chooser + graph ("Graphs" in CapCut). Edits `ease` / `curve`;
/// returns true when changed.
pub fn curve_editor(ui: &mut Ui, ease: &mut Ease, curve: &mut Option<[f32; 4]>) -> bool {
    let mut changed = false;
    // Preset chips with a tiny curve icon each.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        let chip = |ui: &mut Ui, label: &str, e: Ease, c: Option<[f32; 4]>, sel: bool| -> bool {
            let size = egui::vec2(70.0, 44.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let bg = if sel { theme::ACCENT.gamma_multiply(0.25) } else if resp.hovered() { Color32::from_gray(52) } else { Color32::from_gray(38) };
            ui.painter().rect_filled(rect, 4, bg);
            if sel {
                ui.painter().rect_stroke(rect, 4, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let g = egui::Rect::from_min_size(rect.min + egui::vec2(18.0, 5.0), egui::vec2(34.0, 20.0));
            ui.painter().add(egui::Shape::line(curve_points(e, c, g, -0.25, 1.25, 24), Stroke::new(1.4, if sel { theme::ACCENT } else { theme::TEXT })));
            ui.painter().text(egui::pos2(rect.center().x, rect.bottom() - 9.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(10.5), theme::TEXT);
            resp.clicked()
        };
        for e in Ease::ALL {
            if chip(ui, e.label(), e, None, curve.is_none() && *ease == e) {
                *ease = e;
                *curve = None;
                changed = true;
            }
        }
        let custom_icon = curve.unwrap_or([0.2, 0.9, 0.4, 1.0]);
        if chip(ui, "Custom", Ease::Linear, Some(custom_icon), curve.is_some()) && curve.is_none() {
            *curve = Some(ease_bezier(*ease));
            changed = true;
        }
    });

    // Graph.
    ui.add_space(6.0);
    let w = ui.available_width().min(300.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, w * 0.62), Sense::click_and_drag());
    let painter = ui.painter_at(rect.expand(2.0));
    painter.rect_filled(rect, 4, Color32::from_gray(24));
    let (lo, hi) = (-0.35, 1.35);
    let plot = rect.shrink2(egui::vec2(14.0, 6.0));
    let to_screen = |x: f32, y: f32| Pos2::new(plot.left() + x * plot.width(), plot.bottom() - (y - lo) / (hi - lo) * plot.height());
    let from_screen = |p: Pos2| ((p.x - plot.left()) / plot.width(), lo + (plot.bottom() - p.y) / plot.height() * (hi - lo));
    for y in [0.0, 1.0] {
        painter.line_segment([to_screen(0.0, y), to_screen(1.0, y)], Stroke::new(1.0, Color32::from_gray(60)));
    }
    for x in [0.25, 0.5, 0.75] {
        painter.line_segment([to_screen(x, lo), to_screen(x, hi)], Stroke::new(1.0, Color32::from_gray(36)));
    }
    painter.text(to_screen(0.0, hi) + egui::vec2(2.0, 2.0), egui::Align2::LEFT_TOP, "value", egui::FontId::proportional(10.0), theme::TEXT_DIM);
    painter.text(to_screen(1.0, lo) + egui::vec2(-2.0, -2.0), egui::Align2::RIGHT_BOTTOM, "time →", egui::FontId::proportional(10.0), theme::TEXT_DIM);
    let pts = curve_points(*ease, *curve, egui::Rect::from_min_max(to_screen(0.0, hi), to_screen(1.0, lo)), lo, hi, 80);
    painter.add(egui::Shape::line(pts, Stroke::new(2.0, theme::ACCENT)));
    for (x, y) in [(0.0, 0.0), (1.0, 1.0)] {
        painter.circle_filled(to_screen(x, y), 3.5, Color32::WHITE);
    }
    if let Some(c) = curve {
        // Draggable bezier handles.
        let h1 = to_screen(c[0], c[1]);
        let h2 = to_screen(c[2], c[3]);
        painter.line_segment([to_screen(0.0, 0.0), h1], Stroke::new(1.0, Color32::from_gray(150)));
        painter.line_segment([to_screen(1.0, 1.0), h2], Stroke::new(1.0, Color32::from_gray(150)));
        let drag_id = resp.id.with("handle");
        if resp.drag_started() {
            if let Some(pp) = resp.interact_pointer_pos() {
                let which = if pp.distance(h1) <= pp.distance(h2) { 1u8 } else { 2u8 };
                ui.data_mut(|d| d.insert_temp(drag_id, which));
            }
        }
        if resp.dragged() {
            if let (Some(pp), Some(which)) = (resp.interact_pointer_pos(), ui.data(|d| d.get_temp::<u8>(drag_id))) {
                let (x, y) = from_screen(pp);
                let (x, y) = (x.clamp(0.0, 1.0), y.clamp(lo, hi));
                if which == 1 {
                    c[0] = x;
                    c[1] = y;
                } else {
                    c[2] = x;
                    c[3] = y;
                }
                changed = true;
            }
        }
        for h in [h1, h2] {
            painter.circle_filled(h, 5.0, theme::ACCENT);
            painter.circle_stroke(h, 5.0, Stroke::new(1.5, Color32::WHITE));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        ui.label(RichText::new(format!("cubic-bezier({:.2}, {:.2}, {:.2}, {:.2}) — drag the handles", c[0], c[1], c[2], c[3])).small().color(theme::TEXT_DIM));
    }
    changed
}

/// Slider with a reset-to-zero button. Returns true if the value changed.
pub fn slider_row(ui: &mut Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, suffix: &str) -> bool {
    ui.horizontal(|ui| {
        label(ui, name);
        let mut changed = ui.add(egui::Slider::new(v, range).suffix(suffix).max_decimals(2)).changed();
        if ui.small_button("↺").on_hover_text("Reset").clicked() {
            *v = 0.0;
            changed = true;
        }
        changed
    })
    .inner
}

pub fn color4(ui: &mut Ui, c: &mut [u8; 4]) -> egui::Response {
    ui.color_edit_button_srgba_unmultiplied(c)
}

pub fn color3(ui: &mut Ui, c: &mut [u8; 3]) -> egui::Response {
    ui.color_edit_button_srgb(c)
}

pub fn level_meter(ui: &mut Ui, peaks: [f32; 2]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(70.0, 12.0), Sense::hover());
    let p = ui.painter();
    for (i, pk) in peaks.iter().enumerate() {
        let r = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.top() + i as f32 * 6.0),
            egui::vec2(rect.width(), 5.0),
        );
        p.rect_filled(r, 1, theme::BG);
        // dBFS → bar
        let db = 20.0 * pk.max(1e-5).log10();
        let f = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        let col = if db > -1.0 { theme::DANGER } else if db > -9.0 { Color32::from_rgb(230, 200, 60) } else { Color32::from_rgb(60, 200, 110) };
        p.rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(r.width() * f, r.height())), 1, col);
    }
}

/// Floating label that follows the pointer while dragging a library item.
pub fn drag_ghost(ctx: &egui::Context) {
    let Some(item) = egui::DragAndDrop::payload::<DragItem>(ctx) else { return };
    let Some(pos) = ctx.pointer_interact_pos() else { return };
    let text = match &*item {
        DragItem::Media(_) => "Media clip",
        DragItem::Text(_) => "Text",
        DragItem::Transition(k) => k.label(),
        DragItem::Filter(f) => f.label(),
        DragItem::Solid(_) => "Color",
        DragItem::Effect(k) => k.label(),
        DragItem::Element(k) => k.label(),
        DragItem::Sound(k) => k.label(),
        DragItem::Lut(l) => l.label(),
    };
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag-ghost")));
    let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), Color32::BLACK);
    let r = egui::Rect::from_min_size(pos + egui::vec2(14.0, 10.0), galley.size() + egui::vec2(14.0, 8.0));
    painter.rect_filled(r, 5, theme::ACCENT);
    painter.galley(r.min + egui::vec2(7.0, 4.0), galley, Color32::BLACK);
}

/// A selectable tile button used in grids (filters, transitions, presets).
pub fn tile(ui: &mut Ui, text: &str, selected: bool, size: Vec2, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let p = ui.painter();
    let fill = if resp.hovered() { theme::PANEL_2.gamma_multiply(1.3) } else { theme::PANEL_2 };
    p.rect_filled(rect, 6, fill);
    // Color swatch strip at top.
    let sw = egui::Rect::from_min_size(rect.min + egui::vec2(6.0, 6.0), egui::vec2(rect.width() - 12.0, rect.height() - 30.0));
    p.rect_filled(sw, 4, color);
    p.text(
        egui::pos2(rect.center().x, rect.bottom() - 12.0),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(12.0),
        theme::TEXT,
    );
    if selected {
        p.rect_stroke(rect, 6, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
    }
    resp
}

/// Library tile with a thumbnail image (letterboxed) and a caption.
pub fn image_tile(ui: &mut Ui, text: &str, selected: bool, size: Vec2, tex: &egui::TextureHandle, hover_text: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let p = ui.painter();
    let fill = if resp.hovered() { theme::PANEL_2.gamma_multiply(1.3) } else { theme::PANEL_2 };
    p.rect_filled(rect, 6, fill);
    let area = egui::Rect::from_min_size(rect.min + egui::vec2(5.0, 5.0), egui::vec2(rect.width() - 10.0, rect.height() - 27.0));
    let s = tex.resolution_vec2();
    let k = (area.width() / s.x).min(area.height() / s.y);
    let r = egui::Rect::from_center_size(area.center(), s * k);
    p.rect_filled(area, 4, theme::BG);
    p.image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)), egui::Color32::WHITE);
    p.text(
        egui::pos2(rect.center().x, rect.bottom() - 11.0),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(11.5),
        theme::TEXT,
    );
    if selected || resp.hovered() {
        let c = if selected { theme::ACCENT } else { theme::ACCENT.gamma_multiply(0.6) };
        p.rect_stroke(rect, 6, Stroke::new(if selected { 2.0 } else { 1.0 }, c), egui::StrokeKind::Inside);
    }
    if hover_text.is_empty() {
        resp
    } else {
        resp.on_hover_text(hover_text)
    }
}
