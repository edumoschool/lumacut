//! Built-in text styles (CapCut-style "text templates"), shared by the editor
//! UI and the MCP server.

use crate::effects::{Effect, EffectKind};
use crate::model::*;

#[derive(Clone, Debug)]
pub struct TextStyle {
    /// Stable identifier (used by the MCP server).
    pub id: &'static str,
    pub name: &'static str,
    pub content: TextContent,
    /// Default position (canvas fractions from the centre).
    pub x: f32,
    pub y: f32,
    pub anim_in: Option<Animation>,
    pub anim_out: Option<Animation>,
    pub anim_loop: Option<LoopAnim>,
    pub effects: Vec<Effect>,
}

impl TextStyle {
    /// Apply this style's position, animations and effects to a clip.
    pub fn apply_to(&self, clip: &mut Clip) {
        clip.transform.x.value = self.x;
        clip.transform.y.value = self.y;
        clip.anim_in = self.anim_in;
        clip.anim_out = self.anim_out;
        clip.anim_loop = self.anim_loop;
        clip.effects = self.effects.clone();
    }
}

fn anim(kind: AnimKind, duration: f64) -> Option<Animation> {
    Some(Animation { kind, duration })
}

fn looping(kind: LoopKind, amount: f32) -> Option<LoopAnim> {
    Some(LoopAnim { kind, speed: 1.0, amount })
}

pub fn text_styles() -> Vec<TextStyle> {
    let base = TextContent::default();
    let style = |id, name, content, y: f32, anim_in, anim_out| TextStyle {
        id,
        name,
        content,
        x: 0.0,
        y,
        anim_in,
        anim_out,
        anim_loop: None,
        effects: Vec::new(),
    };
    let mut v = vec![
        style("default", "Default", base.clone(), 0.0, None, None),
        style(
            "big_title",
            "Big Title",
            TextContent { text: "BIG TITLE".into(), font: "Impact".into(), size: 170.0, outline_width: 6.0, ..base.clone() },
            -0.05,
            anim(AnimKind::ZoomIn, 0.5),
            anim(AnimKind::Fade, 0.4),
        ),
        style(
            "subtitle",
            "Subtitle",
            TextContent {
                text: "Subtitle text".into(),
                font: "Segoe UI Bold".into(),
                size: 58.0,
                shadow: false,
                background: Some([0, 0, 0, 170]),
                ..base.clone()
            },
            0.38,
            None,
            None,
        ),
        style(
            "movie_subtitle",
            "Movie Subtitle",
            TextContent {
                text: "Classic yellow subtitle".into(),
                font: "Arial Bold".into(),
                size: 56.0,
                color: [255, 228, 70, 255],
                outline_width: 3.0,
                shadow: false,
                ..base.clone()
            },
            0.4,
            None,
            None,
        ),
        style(
            "neon",
            "Neon",
            TextContent {
                text: "NEON".into(),
                font: "Arial Black".into(),
                size: 140.0,
                color: [225, 255, 255, 255],
                shadow: false,
                glow: 30.0,
                glow_color: [0, 220, 255, 255],
                letter_spacing: 0.05,
                ..base.clone()
            },
            0.0,
            anim(AnimKind::GlitchIn, 0.7),
            anim(AnimKind::Fade, 0.4),
        ),
        TextStyle {
            id: "lower_third",
            name: "Lower Third",
            content: TextContent {
                text: "Your Name\nTitle / Role".into(),
                font: "Segoe UI Bold".into(),
                size: 54.0,
                align: TextAlign::Left,
                shadow: false,
                background: Some([31, 209, 216, 230]),
                color: [10, 10, 14, 255],
                ..base.clone()
            },
            x: -0.28,
            y: 0.3,
            anim_in: anim(AnimKind::SlideRight, 0.45),
            anim_out: anim(AnimKind::SlideLeft, 0.35),
            anim_loop: None,
            effects: Vec::new(),
        },
        style(
            "typewriter",
            "Typewriter",
            TextContent { text: "Typing effect…".into(), font: "Consolas".into(), size: 76.0, ..base.clone() },
            0.0,
            anim(AnimKind::Typewriter, 1.5),
            anim(AnimKind::Fade, 0.3),
        ),
        style(
            "pop",
            "Pop",
            TextContent {
                text: "WOW!".into(),
                font: "Arial Black".into(),
                size: 150.0,
                color: [255, 214, 10, 255],
                outline_width: 7.0,
                ..base.clone()
            },
            0.0,
            anim(AnimKind::Pop, 0.45),
            anim(AnimKind::ZoomOut, 0.3),
        ),
        style(
            "elegant",
            "Elegant",
            TextContent {
                text: "Elegant Title".into(),
                font: "Georgia".into(),
                size: 100.0,
                shadow_color: [0, 0, 0, 120],
                letter_spacing: 0.04,
                ..base.clone()
            },
            0.0,
            anim(AnimKind::LettersFade, 1.2),
            anim(AnimKind::Fade, 0.8),
        ),
        style(
            "sunset",
            "Sunset",
            TextContent {
                text: "SUNSET".into(),
                font: "Arial Black".into(),
                size: 150.0,
                color: [255, 222, 90, 255],
                gradient: Some([255, 60, 140, 255]),
                ..base.clone()
            },
            0.0,
            anim(AnimKind::Bounce, 0.8),
            anim(AnimKind::Fade, 0.4),
        ),
        style(
            "gold",
            "Gold",
            TextContent {
                text: "Golden".into(),
                font: "Georgia Bold".into(),
                size: 140.0,
                color: [255, 240, 160, 255],
                gradient: Some([190, 125, 25, 255]),
                outline_width: 2.0,
                outline_color: [90, 55, 10, 255],
                glow: 12.0,
                glow_color: [255, 200, 80, 140],
                ..base.clone()
            },
            0.0,
            anim(AnimKind::BlurIn, 0.9),
            anim(AnimKind::Fade, 0.6),
        ),
        TextStyle {
            id: "comic",
            name: "Comic",
            content: TextContent {
                text: "BOOM!".into(),
                font: "Impact".into(),
                size: 160.0,
                color: [255, 230, 0, 255],
                outline_width: 10.0,
                letter_spacing: 0.04,
                ..base.clone()
            },
            x: 0.0,
            y: 0.0,
            anim_in: anim(AnimKind::LettersPop, 0.6),
            anim_out: anim(AnimKind::ZoomOut, 0.3),
            anim_loop: looping(LoopKind::Wiggle, 0.5),
            effects: Vec::new(),
        },
        style(
            "retro",
            "Retro 80s",
            TextContent {
                text: "RETRO".into(),
                font: "Arial Black".into(),
                size: 140.0,
                color: [255, 120, 210, 255],
                gradient: Some([120, 70, 255, 255]),
                glow: 24.0,
                glow_color: [255, 0, 200, 200],
                letter_spacing: 0.08,
                shadow: false,
                ..base.clone()
            },
            0.0,
            anim(AnimKind::ZoomOut, 0.6),
            anim(AnimKind::Fade, 0.4),
        ),
        style(
            "minimal",
            "Minimal",
            TextContent {
                text: "MINIMAL".into(),
                font: "Segoe UI Light".into(),
                size: 72.0,
                letter_spacing: 0.4,
                shadow: false,
                ..base.clone()
            },
            0.0,
            anim(AnimKind::LettersFade, 1.2),
            anim(AnimKind::Fade, 0.6),
        ),
        style(
            "breaking",
            "Breaking",
            TextContent {
                text: "BREAKING NEWS".into(),
                font: "Segoe UI Black".into(),
                size: 64.0,
                shadow: false,
                background: Some([220, 30, 40, 255]),
                ..base.clone()
            },
            0.3,
            anim(AnimKind::Wipe, 0.5),
            anim(AnimKind::Fade, 0.3),
        ),
        TextStyle {
            id: "bubble",
            name: "Bubble",
            content: TextContent {
                text: "so cute".into(),
                font: "Segoe UI Black".into(),
                size: 84.0,
                color: [60, 40, 80, 255],
                shadow: false,
                background: Some([255, 214, 232, 255]),
                ..base.clone()
            },
            x: 0.0,
            y: 0.0,
            anim_in: anim(AnimKind::Pop, 0.5),
            anim_out: anim(AnimKind::ZoomOut, 0.3),
            anim_loop: looping(LoopKind::Float, 1.0),
            effects: Vec::new(),
        },
        style(
            "ice",
            "Ice",
            TextContent {
                text: "FROZEN".into(),
                font: "Arial Black".into(),
                size: 130.0,
                color: [255, 255, 255, 255],
                gradient: Some([140, 215, 255, 255]),
                glow: 18.0,
                glow_color: [120, 210, 255, 200],
                shadow: false,
                ..base.clone()
            },
            0.0,
            anim(AnimKind::BlurIn, 0.8),
            anim(AnimKind::Fade, 0.5),
        ),
        TextStyle {
            id: "fire",
            name: "Fire",
            content: TextContent {
                text: "HOT".into(),
                font: "Impact".into(),
                size: 170.0,
                color: [255, 240, 120, 255],
                gradient: Some([255, 60, 0, 255]),
                glow: 26.0,
                glow_color: [255, 90, 0, 220],
                shadow: false,
                ..base.clone()
            },
            x: 0.0,
            y: 0.0,
            anim_in: anim(AnimKind::ZoomIn, 0.4),
            anim_out: anim(AnimKind::Fade, 0.4),
            anim_loop: looping(LoopKind::Pulse, 1.0),
            effects: Vec::new(),
        },
        TextStyle {
            id: "wavy",
            name: "Wavy",
            content: TextContent {
                text: "good vibes".into(),
                font: "Arial Black".into(),
                size: 110.0,
                color: [120, 255, 205, 255],
                outline_width: 5.0,
                outline_color: [20, 40, 70, 255],
                ..base.clone()
            },
            x: 0.0,
            y: 0.0,
            anim_in: anim(AnimKind::LettersRise, 0.8),
            anim_out: anim(AnimKind::Fade, 0.3),
            anim_loop: looping(LoopKind::Wave, 1.0),
            effects: Vec::new(),
        },
        TextStyle {
            id: "glitch",
            name: "Glitch",
            content: TextContent {
                text: "GLITCH".into(),
                font: "Arial Black".into(),
                size: 140.0,
                shadow: false,
                letter_spacing: 0.06,
                ..base.clone()
            },
            x: 0.0,
            y: 0.0,
            anim_in: anim(AnimKind::GlitchIn, 0.8),
            anim_out: anim(AnimKind::GlitchIn, 0.4),
            anim_loop: None,
            effects: vec![Effect { kind: EffectKind::RgbSplit, intensity: 0.35, speed: 1.0, enabled: true }],
        },
        style(
            "rise",
            "Rise Up",
            TextContent { text: "Rise up".into(), font: "Segoe UI Black".into(), size: 110.0, ..base.clone() },
            0.0,
            anim(AnimKind::LettersRise, 1.0),
            anim(AnimKind::Fade, 0.4),
        ),
        style(
            "quote",
            "Quote",
            TextContent {
                text: "“Make it simple,\nbut significant.”".into(),
                font: "Georgia Italic".into(),
                size: 70.0,
                line_spacing: 1.3,
                ..base.clone()
            },
            0.0,
            anim(AnimKind::LettersFade, 1.5),
            anim(AnimKind::Fade, 0.6),
        ),
        style(
            "handwritten",
            "Handwritten",
            TextContent { text: "with love".into(), font: "Segoe Script".into(), size: 96.0, ..base.clone() },
            0.0,
            anim(AnimKind::Wipe, 1.2),
            anim(AnimKind::Fade, 0.5),
        ),
        TextStyle {
            id: "love",
            name: "Love",
            content: TextContent {
                text: "LOVE".into(),
                font: "Arial Black".into(),
                size: 150.0,
                color: [255, 90, 130, 255],
                glow: 16.0,
                glow_color: [255, 40, 100, 200],
                shadow: false,
                ..base
            },
            x: 0.0,
            y: 0.0,
            anim_in: anim(AnimKind::Pop, 0.5),
            anim_out: anim(AnimKind::Fade, 0.4),
            anim_loop: looping(LoopKind::Heartbeat, 1.0),
            effects: Vec::new(),
        },
    ];
    // Keep the list deterministic and ids unique.
    v.dedup_by(|a, b| a.id == b.id);
    v
}

/// Find a style by id or (case-insensitive) name.
pub fn text_style(key: &str) -> Option<TextStyle> {
    let k = key.trim().to_lowercase().replace([' ', '-'], "_");
    text_styles().into_iter().find(|s| s.id == k || s.name.to_lowercase().replace([' ', '-'], "_") == k)
}

#[cfg(test)]
mod tests {
    #[test]
    fn style_ids_are_unique_and_findable() {
        let all = super::text_styles();
        assert!(all.len() >= 24);
        let mut ids: Vec<_> = all.iter().map(|s| s.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        assert_eq!(super::text_style("Retro 80s").unwrap().id, "retro");
        assert_eq!(super::text_style("big-title").unwrap().id, "big_title");
    }
}
