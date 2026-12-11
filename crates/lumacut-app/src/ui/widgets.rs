//! Small reusable widgets.

use crate::app::DragItem;
use crate::theme;
use egui::{Color32, Pos2, RichText, Sense, Stroke, Ui, Vec2};
use lumacut_core::anim::{eval_param, has_key_at, remove_key, set_key, set_param_at};
use lumacut_core::Param;

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong().color(theme::TEXT));
    ui.add_space(2.0);
}

/// Label column of fixed width.
pub fn label(ui: &mut Ui, text: &str) {
    ui.add_sized([86.0, 20.0], egui::Label::new(RichText::new(text).color(theme::TEXT_DIM)).truncate());
}

/// A slider row for an animatable parameter, with a keyframe diamond and a
/// reset button. `display` maps stored→shown value (e.g. ×100 for percent).
#[allow(clippy::too_many_arguments)]
pub fn param_row(
    ui: &mut Ui,
    name: &str,
    p: &mut Param,
    local_t: f64,
    range: std::ops::RangeInclusive<f32>,
    display: f32,
    suffix: &str,
    default: f32,
) {
    ui.horizontal(|ui| {
        label(ui, name);
        let cur = eval_param(p, local_t);
        let mut shown = cur * display;
        let r = ui.add(
            egui::Slider::new(&mut shown, (*range.start() * display)..=(*range.end() * display))
                .suffix(suffix)
                .max_decimals(1)
                .clamping(egui::SliderClamping::Never),
        );
        if r.changed() {
            set_param_at(p, local_t, shown / display);
        }
        // Keyframe toggle.
        let has = has_key_at(p, local_t);
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
        let c = rect.center();
        let s = 5.0;
        let pts = vec![Pos2::new(c.x, c.y - s), Pos2::new(c.x + s, c.y), Pos2::new(c.x, c.y + s), Pos2::new(c.x - s, c.y)];
        let col = if has { theme::ACCENT } else if p.is_animated() { theme::TEXT } else { theme::TEXT_DIM };
        let fill = if has { col } else { Color32::TRANSPARENT };
        ui.painter().add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.2, col)));
        let resp = resp.on_hover_text(if has { "Remove keyframe" } else { "Add keyframe at playhead" });
        if resp.clicked() {
            if has {
                remove_key(p, local_t);
                if p.keys.is_empty() {
                    p.value = cur;
                }
            } else {
                set_key(p, local_t, cur);
            }
        }
        if ui.small_button("↺").on_hover_text("Reset").clicked() {
            p.keys.clear();
            p.value = default;
        }
    });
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
