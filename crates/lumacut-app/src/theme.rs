//! Dark, CapCut-inspired theme and UI fonts.

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x15, 0x15, 0x18);
pub const PANEL: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x22);
pub const PANEL_2: Color32 = Color32::from_rgb(0x26, 0x26, 0x2b);
pub const BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x3a);
pub const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe6, 0xea);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x9a, 0x9a, 0xa4);
pub const ACCENT: Color32 = Color32::from_rgb(0x1f, 0xd1, 0xd8);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x12, 0x6e, 0x73);
pub const DANGER: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);
pub const PLAYHEAD: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);

pub const CLIP_VIDEO: Color32 = Color32::from_rgb(0x1b, 0x4d, 0x5c);
pub const CLIP_AUDIO: Color32 = Color32::from_rgb(0x1f, 0x5a, 0x3c);
pub const CLIP_TEXT: Color32 = Color32::from_rgb(0x7a, 0x4a, 0x1c);
pub const CLIP_SOLID: Color32 = Color32::from_rgb(0x4a, 0x3a, 0x6b);
pub const CLIP_IMAGE: Color32 = Color32::from_rgb(0x2a, 0x45, 0x70);
pub const CLIP_EFFECT: Color32 = Color32::from_rgb(0x6b, 0x2a, 0x6e);
pub const CLIP_ELEMENT: Color32 = Color32::from_rgb(0x2a, 0x63, 0x5a);

pub fn apply(ctx: &egui::Context) {
    // Fonts: prefer Segoe UI (crisp ClearType-like metrics on Windows).
    let mut fonts = FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for (name, file) in [("segoe", "segoeui.ttf"), ("segoe-sym", "seguisym.ttf")] {
        if let Ok(bytes) = std::fs::read(format!("{windir}\\Fonts\\{file}")) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            let fam = fonts.families.entry(FontFamily::Proportional).or_default();
            let pos = if name == "segoe" { 0 } else { fam.len() };
            fam.insert(pos.min(fam.len()), name.into());
        }
    }
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        v.dark_mode = true;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BG;
        v.faint_bg_color = PANEL_2;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(6);
        v.selection.bg_fill = ACCENT_DIM;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.slider_trailing_fill = true;
        let r = CornerRadius::same(5);
        v.widgets.noninteractive.bg_fill = PANEL;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_DIM);
        v.widgets.inactive.bg_fill = PANEL_2;
        v.widgets.inactive.weak_bg_fill = PANEL_2;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.inactive.corner_radius = r;
        v.widgets.hovered.bg_fill = Color32::from_rgb(0x32, 0x32, 0x39);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x32, 0x32, 0x39);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_DIM);
        v.widgets.hovered.corner_radius = r;
        v.widgets.active.bg_fill = ACCENT_DIM;
        v.widgets.active.weak_bg_fill = ACCENT_DIM;
        v.widgets.active.corner_radius = r;
        v.widgets.open.corner_radius = r;
        style.spacing.item_spacing = egui::vec2(6.0, 5.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.slider_width = 150.0;
        style.spacing.interact_size.y = 22.0;
    });
}

/// Simple generated window icon (play triangle on accent square).
pub fn icon() -> egui::IconData {
    let n = 64u32;
    egui::IconData { rgba: crate::icon_art::icon_rgba(n), width: n, height: n }
}
