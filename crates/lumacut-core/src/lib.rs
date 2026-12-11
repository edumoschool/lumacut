//! Lumacut core: project model, editing operations, animation and the
//! CPU compositor shared by preview and export. No FFmpeg / UI dependencies.

pub mod anim;
pub mod color;
pub mod edit;
pub mod effects;
pub mod elements;
pub mod fx_extra;
pub mod lut;
pub mod history;
pub mod keys;
pub mod model;
pub mod plan;
pub mod presets;
pub mod render;
pub mod sfx;
pub mod text;

pub use model::*;
pub use effects::{Effect, EffectCategory, EffectKind};
pub use elements::{ElementCategory, ElementContent, ElementKind};
pub use keys::{AnimProp, KeyGroup, KeyTrack};
pub use lut::{LutChoice, LutLook};
pub use sfx::SfxKind;
pub use render::{Compositor, FrameSource, LayerQuad, RgbaImage};

/// Format seconds as `HH:MM:SS:FF` timecode.
pub fn timecode(t: f64, fps: f64) -> String {
    let t = t.max(0.0);
    let fps_i = fps.round().max(1.0) as u64;
    let total_frames = (t * fps).round() as u64;
    let f = total_frames % fps_i;
    let s = total_frames / fps_i;
    format!("{:02}:{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60, f)
}

/// Short human duration, e.g. `1:05.2`.
pub fn short_duration(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor() as u64;
    let s = t - m as f64 * 60.0;
    if m > 0 {
        format!("{m}:{s:04.1}")
    } else {
        format!("{s:.1}s")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn timecode_formats() {
        assert_eq!(super::timecode(61.5, 30.0), "00:01:01:15");
    }
}
