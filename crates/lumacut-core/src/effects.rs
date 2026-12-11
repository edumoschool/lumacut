//! Creative video effects (CapCut-style "Effects"): blur, glitch, VHS, film,
//! light leaks, particles, camera shake, …
//!
//! Every effect is resolution-independent (sizes are fractions of the image
//! height), deterministic for a given time (noise is hashed from the frame
//! number, so preview and export match), and CPU-only, parallelised with rayon.

use crate::render::RgbaImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum EffectKind {
    // Basic
    Blur,
    MotionBlur,
    Pixelate,
    Letterbox,
    // Glitch
    Glitch,
    RgbSplit,
    Strobe,
    // Retro
    Vhs,
    FilmGrain,
    OldFilm,
    Crt,
    // Stylize
    Rainbow,
    Posterize,
    Duotone,
    Halftone,
    NeonEdges,
    // Distort
    Mirror,
    Kaleidoscope,
    Fisheye,
    // Light & particles
    LightLeak,
    Bokeh,
    Snow,
    // Camera motion
    Shake,
    ZoomPulse,
    // ---- added: colour ----
    Invert,
    ThermalVision,
    GradientTint,
    // blur
    ZoomBlur,
    TiltShift,
    // shadow & glow
    DropShadow,
    LongShadow,
    Glow,
    Outline,
    Shine,
    // distort
    Wave,
    Twirl,
    Magnify,
    Tile,
    // stylize
    Emboss,
    Paper,
    // retro
    Scanlines,
    TvSignalOff,
    // light & weather
    Rain,
    Lightning,
    Starburst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectCategory {
    Color,
    Basic,
    ShadowGlow,
    Glitch,
    Retro,
    Stylize,
    Distort,
    Light,
    Motion,
}

impl EffectCategory {
    pub const ALL: [EffectCategory; 9] = [
        EffectCategory::Color,
        EffectCategory::Basic,
        EffectCategory::ShadowGlow,
        EffectCategory::Glitch,
        EffectCategory::Retro,
        EffectCategory::Stylize,
        EffectCategory::Distort,
        EffectCategory::Light,
        EffectCategory::Motion,
    ];
    pub fn label(self) -> &'static str {
        match self {
            EffectCategory::Color => "Colour",
            EffectCategory::Basic => "Blur & basics",
            EffectCategory::ShadowGlow => "Shadow & glow",
            EffectCategory::Glitch => "Glitch",
            EffectCategory::Retro => "Retro",
            EffectCategory::Stylize => "Stylize",
            EffectCategory::Distort => "Distort",
            EffectCategory::Light => "Light & particles",
            EffectCategory::Motion => "Camera motion",
        }
    }
}

impl EffectKind {
    pub const ALL: [EffectKind; 45] = [
        EffectKind::Invert,
        EffectKind::ThermalVision,
        EffectKind::GradientTint,
        EffectKind::Blur,
        EffectKind::MotionBlur,
        EffectKind::ZoomBlur,
        EffectKind::TiltShift,
        EffectKind::DropShadow,
        EffectKind::LongShadow,
        EffectKind::Glow,
        EffectKind::Outline,
        EffectKind::Shine,
        EffectKind::Wave,
        EffectKind::Twirl,
        EffectKind::Magnify,
        EffectKind::Tile,
        EffectKind::Emboss,
        EffectKind::Paper,
        EffectKind::Scanlines,
        EffectKind::TvSignalOff,
        EffectKind::Rain,
        EffectKind::Lightning,
        EffectKind::Starburst,
        EffectKind::Pixelate,
        EffectKind::Letterbox,
        EffectKind::Glitch,
        EffectKind::RgbSplit,
        EffectKind::Strobe,
        EffectKind::Vhs,
        EffectKind::FilmGrain,
        EffectKind::OldFilm,
        EffectKind::Crt,
        EffectKind::Rainbow,
        EffectKind::Posterize,
        EffectKind::Duotone,
        EffectKind::Halftone,
        EffectKind::NeonEdges,
        EffectKind::Mirror,
        EffectKind::Kaleidoscope,
        EffectKind::Fisheye,
        EffectKind::LightLeak,
        EffectKind::Bokeh,
        EffectKind::Snow,
        EffectKind::Shake,
        EffectKind::ZoomPulse,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Blur => "Blur",
            EffectKind::MotionBlur => "Motion Blur",
            EffectKind::Pixelate => "Pixelate",
            EffectKind::Letterbox => "Cinema Bars",
            EffectKind::Glitch => "Glitch",
            EffectKind::RgbSplit => "RGB Split",
            EffectKind::Strobe => "Strobe",
            EffectKind::Vhs => "VHS",
            EffectKind::FilmGrain => "Film Grain",
            EffectKind::OldFilm => "Old Film",
            EffectKind::Crt => "CRT",
            EffectKind::Rainbow => "Rainbow",
            EffectKind::Posterize => "Posterize",
            EffectKind::Duotone => "Duotone",
            EffectKind::Halftone => "Comic Dots",
            EffectKind::NeonEdges => "Neon Edges",
            EffectKind::Mirror => "Mirror",
            EffectKind::Kaleidoscope => "Kaleidoscope",
            EffectKind::Fisheye => "Fisheye",
            EffectKind::LightLeak => "Light Leak",
            EffectKind::Bokeh => "Bokeh",
            EffectKind::Snow => "Snow",
            EffectKind::Shake => "Shake",
            EffectKind::ZoomPulse => "Zoom Pulse",
            EffectKind::Invert => "Invert",
            EffectKind::ThermalVision => "Thermal Vision",
            EffectKind::GradientTint => "Gradient Tint",
            EffectKind::ZoomBlur => "Zoom Blur",
            EffectKind::TiltShift => "Tilt Shift",
            EffectKind::DropShadow => "Drop Shadow",
            EffectKind::LongShadow => "Long Shadow",
            EffectKind::Glow => "Glow",
            EffectKind::Outline => "Outline",
            EffectKind::Shine => "Shine",
            EffectKind::Wave => "Wave",
            EffectKind::Twirl => "Twirl",
            EffectKind::Magnify => "Magnify",
            EffectKind::Tile => "Tile",
            EffectKind::Emboss => "Emboss",
            EffectKind::Paper => "Paper",
            EffectKind::Scanlines => "Scanlines",
            EffectKind::TvSignalOff => "Signal Off",
            EffectKind::Rain => "Rain",
            EffectKind::Lightning => "Lightning",
            EffectKind::Starburst => "Starburst",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            EffectKind::Blur => "Soft gaussian-like blur",
            EffectKind::MotionBlur => "Horizontal speed blur",
            EffectKind::Pixelate => "Mosaic / censor blocks",
            EffectKind::Letterbox => "Black cinema bars (2.39:1)",
            EffectKind::Glitch => "Digital glitch: sliced, shifted bands and RGB split",
            EffectKind::RgbSplit => "Chromatic aberration",
            EffectKind::Strobe => "Flashing brightness strobe",
            EffectKind::Vhs => "VHS tape: scanlines, colour bleed, noise and tracking",
            EffectKind::FilmGrain => "Animated film grain",
            EffectKind::OldFilm => "Sepia, scratches, dust and flicker",
            EffectKind::Crt => "CRT monitor scanlines and RGB mask",
            EffectKind::Rainbow => "Cycling hue shift",
            EffectKind::Posterize => "Flat poster colours",
            EffectKind::Duotone => "Two-colour purple/orange map",
            EffectKind::Halftone => "Comic-book halftone dots",
            EffectKind::NeonEdges => "Glowing neon outlines",
            EffectKind::Mirror => "Left half mirrored onto the right",
            EffectKind::Kaleidoscope => "Four-way mirror",
            EffectKind::Fisheye => "Bulging lens distortion",
            EffectKind::LightLeak => "Warm drifting light leaks",
            EffectKind::Bokeh => "Floating soft light orbs",
            EffectKind::Snow => "Falling snow",
            EffectKind::Shake => "Hand-held camera shake",
            EffectKind::ZoomPulse => "Beat-style zoom pulse",
            EffectKind::Invert => "Photographic negative",
            EffectKind::ThermalVision => "Heat-camera colours",
            EffectKind::GradientTint => "Pink-to-orange gradient colour wash",
            EffectKind::ZoomBlur => "Radial blur rushing towards the centre",
            EffectKind::TiltShift => "Miniature look: sharp centre band, blurred top and bottom",
            EffectKind::DropShadow => "Soft shadow behind text, stickers and cut-outs",
            EffectKind::LongShadow => "Long flat diagonal shadow (for text and logos)",
            EffectKind::Glow => "Soft bloom around bright areas",
            EffectKind::Outline => "Solid white outline around text and cut-outs",
            EffectKind::Shine => "Glossy light sweep across the clip",
            EffectKind::Wave => "Wavy, flowing distortion",
            EffectKind::Twirl => "Swirl around the centre",
            EffectKind::Magnify => "Magnifying-glass lens in the middle",
            EffectKind::Tile => "Repeat the picture in a grid",
            EffectKind::Emboss => "Raised relief, like stamped metal",
            EffectKind::Paper => "Printed-on-paper texture",
            EffectKind::Scanlines => "Thin horizontal monitor lines",
            EffectKind::TvSignalOff => "Colour bars test pattern with static",
            EffectKind::Rain => "Falling rain streaks",
            EffectKind::Lightning => "Lightning bolts and sky flashes",
            EffectKind::Starburst => "Rotating light rays from the centre",
        }
    }

    pub fn category(self) -> EffectCategory {
        use EffectKind::*;
        match self {
            Blur | MotionBlur | Pixelate | Letterbox => EffectCategory::Basic,
            Glitch | RgbSplit | Strobe => EffectCategory::Glitch,
            Vhs | FilmGrain | OldFilm | Crt => EffectCategory::Retro,
            Rainbow | Posterize | Duotone | Halftone | NeonEdges => EffectCategory::Stylize,
            Mirror | Kaleidoscope | Fisheye => EffectCategory::Distort,
            LightLeak | Bokeh | Snow => EffectCategory::Light,
            Shake | ZoomPulse => EffectCategory::Motion,
            Invert | ThermalVision | GradientTint => EffectCategory::Color,
            ZoomBlur | TiltShift => EffectCategory::Basic,
            DropShadow | LongShadow | Glow | Outline | Shine => EffectCategory::ShadowGlow,
            Wave | Twirl | Magnify | Tile => EffectCategory::Distort,
            Emboss | Paper => EffectCategory::Stylize,
            Scanlines | TvSignalOff => EffectCategory::Retro,
            Rain | Lightning | Starburst => EffectCategory::Light,
        }
    }

    /// Moves the picture instead of changing pixels.
    pub fn is_motion(self) -> bool {
        matches!(self, EffectKind::Shake | EffectKind::ZoomPulse)
    }

    /// Only visible on layers with transparency (text, stickers, keyed video).
    pub fn needs_transparency(self) -> bool {
        matches!(self, EffectKind::DropShadow | EffectKind::LongShadow | EffectKind::Outline)
    }

    /// Whether the effect changes over time (needs per-frame rendering).
    pub fn is_animated(self) -> bool {
        use EffectKind::*;
        matches!(
            self,
            Glitch | Strobe | Vhs | FilmGrain | OldFilm | Rainbow | NeonEdges | LightLeak | Bokeh | Snow | Shake | ZoomPulse | Shine | Wave
                | TvSignalOff | Rain | Lightning | Starburst
        )
    }

    pub fn default_intensity(self) -> f32 {
        match self {
            EffectKind::Blur | EffectKind::MotionBlur => 0.35,
            EffectKind::Letterbox | EffectKind::Mirror | EffectKind::Kaleidoscope | EffectKind::Invert | EffectKind::Outline => 1.0,
            EffectKind::ZoomBlur | EffectKind::Tile => 0.4,
            EffectKind::Paper | EffectKind::GradientTint => 0.5,
            _ => 0.6,
        }
    }
}

fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Effect {
    pub kind: EffectKind,
    /// 0..1
    pub intensity: f32,
    /// Animation tempo multiplier (1 = default).
    #[serde(default = "one")]
    pub speed: f32,
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        Self { kind, intensity: kind.default_intensity(), speed: 1.0, enabled: true }
    }
}

// ---------------------------------------------------------------------------
// Camera motion
// ---------------------------------------------------------------------------

/// Geometric offset for motion effects at local time `t`:
/// (dx, dy in canvas fractions, scale multiplier, rotation degrees).
pub fn motion(e: &Effect, t: f64) -> (f32, f32, f32, f32) {
    if !e.enabled || e.intensity <= 0.0 {
        return (0.0, 0.0, 1.0, 0.0);
    }
    let i = e.intensity.clamp(0.0, 1.0);
    let ts = (t * e.speed.max(0.01) as f64) as f32;
    match e.kind {
        EffectKind::Shake => {
            // Sum of incommensurate sines = smooth pseudo-random hand-held motion.
            let n = |a: f32, b: f32, c: f32| ((ts * a).sin() + (ts * b + 1.3).sin() * 0.6 + (ts * c + 2.1).sin() * 0.3) / 1.9;
            let dx = n(13.0, 29.0, 47.0) * 0.022 * i;
            let dy = n(17.0, 31.0, 53.0) * 0.022 * i;
            let rot = n(11.0, 23.0, 41.0) * 1.6 * i;
            (dx, dy, 1.0 + 0.05 * i, rot)
        }
        EffectKind::ZoomPulse => {
            // 120 BPM by default: a sharp zoom on each beat that decays.
            let phase = (ts * 2.0).fract();
            let pulse = (-phase * 7.0).exp();
            (0.0, 0.0, 1.0 + 0.14 * i * pulse, 0.0)
        }
        _ => (0.0, 0.0, 1.0, 0.0),
    }
}

/// Re-sample `img` with a transform about its centre (edges clamp, so no
/// borders appear). Used for motion effects on effect layers.
pub fn warp_affine(img: &mut RgbaImage, dx: f32, dy: f32, scale: f32, rot_deg: f32) {
    if dx.abs() < 1e-5 && dy.abs() < 1e-5 && (scale - 1.0).abs() < 1e-5 && rot_deg.abs() < 1e-4 {
        return;
    }
    let src = img.clone();
    let (w, h) = (img.w as f32, img.h as f32);
    let (sn, cs) = rot_deg.to_radians().sin_cos();
    let cx = w / 2.0 + dx * w;
    let cy = h / 2.0 + dy * h;
    let inv = 1.0 / scale.max(0.01);
    let row_bytes = img.w as usize * 4;
    img.data.par_chunks_mut(row_bytes).enumerate().for_each(|(y, row)| {
        let py = y as f32 + 0.5;
        for x in 0..src.w as usize {
            let px = x as f32 + 0.5;
            let (ddx, ddy) = (px - cx, py - cy);
            let lx = (ddx * cs + ddy * sn) * inv;
            let ly = (-ddx * sn + ddy * cs) * inv;
            let s = sample(&src, lx + w / 2.0 - 0.5, ly + h / 2.0 - 0.5);
            row[x * 4..x * 4 + 4].copy_from_slice(&s);
        }
    });
}

// ---------------------------------------------------------------------------
// Pixel effects
// ---------------------------------------------------------------------------

/// Apply a pixel effect to `img` at local time `t` (seconds since clip start).
/// Motion effects are ignored here (see [`motion`]).
pub fn apply(img: &mut RgbaImage, e: &Effect, t: f64) {
    if !e.enabled || e.intensity <= 0.0 || img.w < 2 || img.h < 2 {
        return;
    }
    let i = e.intensity.clamp(0.0, 1.0);
    let ts = t.max(0.0) * e.speed.max(0.01) as f64;
    let h = img.h as f32;
    match e.kind {
        EffectKind::Blur => blur(img, i * h * 0.03, true, true),
        EffectKind::MotionBlur => blur(img, i * h * 0.07, true, false),
        EffectKind::Pixelate => pixelate(img, ((i * h / 16.0).round() as usize).max(2)),
        EffectKind::Letterbox => letterbox(img, i),
        EffectKind::Glitch => glitch(img, i, ts),
        EffectKind::RgbSplit => shift_channels(img, (i * h * 0.016).max(1.0), &[]),
        EffectKind::Strobe => strobe(img, i, ts),
        EffectKind::Vhs => vhs(img, i, ts),
        EffectKind::FilmGrain => grain(img, i * 42.0, frame(ts, 24.0), 7),
        EffectKind::OldFilm => old_film(img, i, ts),
        EffectKind::Crt => crt(img, i),
        EffectKind::Rainbow => hue_rotate(img, (ts * 0.4).fract() as f32 * 360.0, i),
        EffectKind::Posterize => posterize(img, 2 + ((1.0 - i) * 8.0).round() as u32),
        EffectKind::Duotone => duotone(img, i),
        EffectKind::Halftone => halftone(img, i),
        EffectKind::NeonEdges => neon_edges(img, i, ts),
        EffectKind::Mirror => mirror(img, false),
        EffectKind::Kaleidoscope => mirror(img, true),
        EffectKind::Fisheye => fisheye(img, i),
        EffectKind::LightLeak => light_leak(img, i, ts),
        EffectKind::Bokeh => particles(img, i, ts, false),
        EffectKind::Snow => particles(img, i, ts, true),
        EffectKind::Shake | EffectKind::ZoomPulse => {}
        k => crate::fx_extra::apply(img, k, i, ts),
    }
}

#[inline]
pub(crate) fn hash3(a: u32, b: u32, c: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ c.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h
}

#[inline]
pub(crate) fn rnd(a: u32, b: u32, c: u32) -> f32 {
    hash3(a, b, c) as f32 / u32::MAX as f32
}

pub(crate) fn frame(ts: f64, fps: f64) -> u32 {
    (ts * fps).floor().max(0.0) as u32
}

#[inline]
pub(crate) fn luma(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[inline]
pub(crate) fn clamp8(v: f32) -> u8 {
    v.clamp(0.0, 255.0) as u8
}

/// Bilinear sample (straight alpha), edge-clamped.
pub(crate) fn sample(img: &RgbaImage, x: f32, y: f32) -> [u8; 4] {
    let (w, h) = (img.w as i32, img.h as i32);
    let x0f = x.floor();
    let y0f = y.floor();
    let (fx, fy) = (x - x0f, y - y0f);
    let x0 = (x0f as i32).clamp(0, w - 1);
    let y0 = (y0f as i32).clamp(0, h - 1);
    let x1 = (x0f as i32 + 1).clamp(0, w - 1);
    let y1 = (y0f as i32 + 1).clamp(0, h - 1);
    let d = &img.data;
    let at = |xx: i32, yy: i32, c: usize| d[((yy * w + xx) * 4) as usize + c] as f32;
    let mut out = [0u8; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let v = at(x0, y0, c) * (1.0 - fx) * (1.0 - fy)
            + at(x1, y0, c) * fx * (1.0 - fy)
            + at(x0, y1, c) * (1.0 - fx) * fy
            + at(x1, y1, c) * fx * fy;
        *o = clamp8(v + 0.5);
    }
    out
}

pub(crate) fn for_each_px(img: &mut RgbaImage, f: impl Fn(usize, usize, &mut [u8]) + Sync) {
    let w = img.w as usize;
    img.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            f(x, y, &mut row[x * 4..x * 4 + 4]);
        }
    });
}

// ---- blur -----------------------------------------------------------------

pub(crate) fn premultiply(data: &mut [u8]) {
    data.par_chunks_mut(4).for_each(|p| {
        if p[3] < 255 {
            let a = p[3] as u32;
            p[0] = ((p[0] as u32 * a + 127) / 255) as u8;
            p[1] = ((p[1] as u32 * a + 127) / 255) as u8;
            p[2] = ((p[2] as u32 * a + 127) / 255) as u8;
        }
    });
}

pub(crate) fn unpremultiply(data: &mut [u8]) {
    data.par_chunks_mut(4).for_each(|p| {
        if p[3] < 255 && p[3] > 0 {
            let a = p[3] as u32;
            p[0] = ((p[0] as u32 * 255 + a / 2) / a).min(255) as u8;
            p[1] = ((p[1] as u32 * 255 + a / 2) / a).min(255) as u8;
            p[2] = ((p[2] as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    });
}

/// Sliding-window box blur of every row.
fn box_rows(data: &mut [u8], w: usize, r: usize) {
    let r = r.min(w.saturating_sub(1) / 2).max(1);
    let win = (2 * r + 1) as u32;
    data.par_chunks_mut(w * 4).for_each(|row| {
        let src = row.to_vec();
        let idx = |k: isize| (k.clamp(0, w as isize - 1) as usize) * 4;
        for c in 0..4 {
            let mut sum: u32 = 0;
            for k in -(r as isize)..=(r as isize) {
                sum += src[idx(k) + c] as u32;
            }
            for x in 0..w {
                row[x * 4 + c] = ((sum + win / 2) / win) as u8;
                sum += src[idx(x as isize + r as isize + 1) + c] as u32;
                sum -= src[idx(x as isize - r as isize) + c] as u32;
            }
        }
    });
}

fn transpose(data: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; data.len()];
    out.par_chunks_mut(h * 4).enumerate().for_each(|(x, orow)| {
        for y in 0..h {
            let s = (y * w + x) * 4;
            orow[y * 4..y * 4 + 4].copy_from_slice(&data[s..s + 4]);
        }
    });
    out
}

/// Approximate gaussian blur (3 box passes) with radius in pixels.
pub fn blur(img: &mut RgbaImage, radius: f32, horizontal: bool, vertical: bool) {
    let r = (radius / 1.7).round() as usize; // 3 passes ≈ 1.7× one box radius
    if r == 0 {
        return;
    }
    let (w, h) = (img.w as usize, img.h as usize);
    premultiply(&mut img.data);
    for _ in 0..3 {
        if horizontal {
            box_rows(&mut img.data, w, r);
        }
        if vertical {
            let mut t = transpose(&img.data, w, h);
            box_rows(&mut t, h, r);
            img.data = transpose(&t, h, w);
        }
    }
    unpremultiply(&mut img.data);
}

// ---- simple pixel ops -----------------------------------------------------

fn pixelate(img: &mut RgbaImage, block: usize) {
    let (w, h) = (img.w as usize, img.h as usize);
    let src = img.data.clone();
    img.data.par_chunks_mut(w * 4 * block).enumerate().for_each(|(by, band)| {
        let y0 = by * block;
        let rows = band.len() / (w * 4);
        let mut bx = 0;
        while bx < w {
            let bw = block.min(w - bx);
            let mut acc = [0u32; 4];
            for yy in 0..rows {
                for xx in bx..bx + bw {
                    let i = ((y0 + yy) * w + xx) * 4;
                    for c in 0..4 {
                        acc[c] += src[i + c] as u32;
                    }
                }
            }
            let n = (rows * bw) as u32;
            let avg = [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, (acc[3] / n) as u8];
            for yy in 0..rows {
                for xx in bx..bx + bw {
                    let i = (yy * w + xx) * 4;
                    band[i..i + 4].copy_from_slice(&avg);
                }
            }
            bx += block;
        }
    });
    let _ = h;
}

fn letterbox(img: &mut RgbaImage, i: f32) {
    let (w, h) = (img.w as f32, img.h as f32);
    let target = w / 2.39;
    let bar = if h > target { (h - target) / 2.0 } else { h * 0.1 } * i;
    let bar = bar.round() as usize;
    let hh = img.h as usize;
    for_each_px(img, |_, y, p| {
        if y < bar || y >= hh.saturating_sub(bar) {
            p.copy_from_slice(&[0, 0, 0, 255]);
        }
    });
}

/// Shift R by +off and B by -off pixels; `bands` adds per-row shifts (y0, y1, dx).
fn shift_channels(img: &mut RgbaImage, off: f32, bands: &[(usize, usize, f32)]) {
    let src = img.clone();
    let w = img.w as i32;
    let off = off.round() as i32;
    img.data.par_chunks_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
        let band = bands.iter().find(|b| y >= b.0 && y < b.1).map(|b| b.2.round() as i32).unwrap_or(0);
        let srow = &src.data[y * w as usize * 4..(y + 1) * w as usize * 4];
        let at = |x: i32, c: usize| srow[(x.rem_euclid(w) as usize) * 4 + c];
        for x in 0..w {
            let bx = x - band;
            let o = x as usize * 4;
            row[o] = at(bx - off, 0);
            row[o + 1] = at(bx, 1);
            row[o + 2] = at(bx + off, 2);
            row[o + 3] = at(bx, 3).max(at(bx - off, 3)).max(at(bx + off, 3));
        }
    });
}

fn glitch(img: &mut RgbaImage, i: f32, ts: f64) {
    let slot = frame(ts, 11.0);
    // Glitches come in bursts: some slots are clean.
    if rnd(slot, 1, 91) > 0.35 + 0.6 * i {
        shift_channels(img, i * img.h as f32 * 0.004, &[]);
        return;
    }
    let (w, h) = (img.w as f32, img.h as f32);
    let n = 2 + (i * 9.0) as u32;
    let bands: Vec<(usize, usize, f32)> = (0..n)
        .map(|k| {
            let y0 = rnd(slot, k, 2) * h;
            let bh = h * (0.01 + 0.08 * rnd(slot, k, 3));
            let dx = (rnd(slot, k, 4) - 0.5) * w * 0.18 * i;
            (y0 as usize, (y0 + bh) as usize, dx)
        })
        .collect();
    let off = i * h * (0.008 + 0.02 * rnd(slot, 9, 5));
    shift_channels(img, off, &bands);
    // A couple of bright noise lines.
    let lines: Vec<usize> = (0..(1 + (i * 3.0) as u32)).map(|k| (rnd(slot, k, 6) * h) as usize).collect();
    for_each_px(img, |x, y, p| {
        if lines.iter().any(|&ly| y == ly) {
            let v = 120.0 + 135.0 * rnd(x as u32, y as u32, slot);
            p[0] = clamp8(p[0] as f32 * 0.4 + v * 0.6);
            p[1] = clamp8(p[1] as f32 * 0.4 + v * 0.6);
            p[2] = clamp8(p[2] as f32 * 0.4 + v * 0.6);
        }
    });
}

fn strobe(img: &mut RgbaImage, i: f32, ts: f64) {
    let on = frame(ts, 8.0) % 2 == 0;
    let k = if on { 1.0 + 0.8 * i } else { 1.0 - 0.45 * i };
    for_each_px(img, |_, _, p| {
        p[0] = clamp8(p[0] as f32 * k);
        p[1] = clamp8(p[1] as f32 * k);
        p[2] = clamp8(p[2] as f32 * k);
    });
}

fn grain(img: &mut RgbaImage, amount: f32, f: u32, salt: u32) {
    for_each_px(img, |x, y, p| {
        let n = (rnd(x as u32, y as u32, f.wrapping_mul(31).wrapping_add(salt)) - 0.5) * 2.0 * amount;
        p[0] = clamp8(p[0] as f32 + n);
        p[1] = clamp8(p[1] as f32 + n);
        p[2] = clamp8(p[2] as f32 + n);
    });
}

fn vhs(img: &mut RgbaImage, i: f32, ts: f64) {
    let h = img.h as f32;
    let f = frame(ts, 24.0);
    // Tracking band drifting down the frame with horizontal jitter.
    let band_y = (((ts * 0.25).fract() as f32) * 1.3 - 0.15) * h;
    let band_h = h * 0.06;
    let bands = [(band_y.max(0.0) as usize, (band_y + band_h).max(0.0) as usize, (rnd(f, 3, 3) - 0.5) * h * 0.04 * i)];
    shift_channels(img, h * (0.003 + 0.006 * i), &bands);
    let period = (h / 200.0).max(2.0) as usize;
    for_each_px(img, |x, y, p| {
        let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
        let l = luma(r, g, b);
        // Slightly washed out, warm.
        let sat = 1.0 - 0.3 * i;
        let (mut r, g, mut b) = (l + (r - l) * sat, l + (g - l) * sat, l + (b - l) * sat);
        r = r * (1.0 + 0.06 * i) + 6.0 * i;
        b *= 1.0 - 0.06 * i;
        let scan = if (y / period) % 2 == 1 { 1.0 - 0.22 * i } else { 1.0 };
        let mut n = (rnd(x as u32 / 2, y as u32, f) - 0.5) * 36.0 * i;
        let yf = y as f32;
        if yf >= band_y && yf < band_y + band_h {
            n += 40.0 * i * rnd(x as u32, y as u32, f + 7);
        }
        p[0] = clamp8(r * scan + n);
        p[1] = clamp8(g * scan + n);
        p[2] = clamp8(b * scan + n);
    });
}

fn old_film(img: &mut RgbaImage, i: f32, ts: f64) {
    let (w, h) = (img.w as f32, img.h as f32);
    let f = frame(ts, 18.0);
    let flicker = 1.0 + (rnd(f, 1, 1) - 0.5) * 0.18 * i;
    let scratches: Vec<f32> = (0..3).filter(|k| rnd(f, *k, 2) < 0.6).map(|k| rnd(f, k, 3) * w).collect();
    let dust: Vec<(f32, f32, f32)> =
        (0..(2 + (i * 6.0) as u32)).map(|k| (rnd(f, k, 4) * w, rnd(f, k, 5) * h, h * (0.002 + 0.006 * rnd(f, k, 6)))).collect();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let maxd = (cx * cx + cy * cy).sqrt();
    for_each_px(img, |x, y, p| {
        let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
        let l = luma(r, g, b);
        let (sr, sg, sb) = (l * 1.07 + 12.0, l * 0.92 + 6.0, l * 0.72);
        let (mut r, mut g, mut b) = (r + (sr - r) * i, g + (sg - g) * i, b + (sb - b) * i);
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() / maxd;
        let vig = 1.0 - 0.7 * i * d * d;
        let n = (rnd(x as u32, y as u32, f) - 0.5) * 34.0 * i;
        let mut k = flicker * vig;
        for &sx in &scratches {
            if (fx - sx).abs() < (h / 540.0).max(0.6) {
                k *= 1.35;
            }
        }
        for &(dx, dy, dr) in &dust {
            if (fx - dx).powi(2) + (fy - dy).powi(2) < dr * dr {
                k *= 0.25;
            }
        }
        r = r * k + n;
        g = g * k + n;
        b = b * k + n;
        p[0] = clamp8(r);
        p[1] = clamp8(g);
        p[2] = clamp8(b);
    });
}

fn crt(img: &mut RgbaImage, i: f32) {
    let (w, h) = (img.w as f32, img.h as f32);
    let period = (h / 270.0).max(2.0) as usize;
    let (cx, cy) = (w / 2.0, h / 2.0);
    let maxd = (cx * cx + cy * cy).sqrt();
    for_each_px(img, |x, y, p| {
        let scan = if (y / period) % 2 == 1 { 1.0 - 0.35 * i } else { 1.0 + 0.08 * i };
        let m = [1.0 - 0.18 * i, 1.0 - 0.18 * i, 1.0 - 0.18 * i];
        let mut mask = m;
        mask[x % 3] = 1.0 + 0.18 * i;
        let d = (((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt()) / maxd;
        let vig = 1.0 - 0.55 * i * d.powi(3);
        for c in 0..3 {
            p[c] = clamp8(p[c] as f32 * scan * mask[c] * vig);
        }
    });
}

/// Rotate hue by `deg` (mixed with the original by `mix`).
fn hue_rotate(img: &mut RgbaImage, deg: f32, mix: f32) {
    let (s, c) = deg.to_radians().sin_cos();
    // Rotation about the grey axis (luminance-preserving approximation).
    let m = [
        [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928],
        [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283],
        [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072],
    ];
    for_each_px(img, |_, _, p| {
        let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
        for (k, row) in m.iter().enumerate() {
            let v = row[0] * r + row[1] * g + row[2] * b;
            let o = [r, g, b][k];
            p[k] = clamp8(o + (v - o) * mix);
        }
    });
}

fn posterize(img: &mut RgbaImage, levels: u32) {
    let l = (levels.max(2) - 1) as f32;
    for_each_px(img, |_, _, p| {
        for c in 0..3 {
            p[c] = clamp8((p[c] as f32 / 255.0 * l).round() / l * 255.0);
        }
    });
}

fn duotone(img: &mut RgbaImage, i: f32) {
    let dark = [38.0, 16.0, 92.0];
    let light = [255.0, 186.0, 72.0];
    for_each_px(img, |_, _, p| {
        let l = luma(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0;
        let l = l * l * (3.0 - 2.0 * l); // smooth contrast
        for c in 0..3 {
            let v = dark[c] + (light[c] - dark[c]) * l;
            p[c] = clamp8(p[c] as f32 + (v - p[c] as f32) * i);
        }
    });
}

fn halftone(img: &mut RgbaImage, i: f32) {
    let (w, h) = (img.w as usize, img.h as usize);
    let cell = ((h as f32 / (70.0 - 45.0 * i)).round() as usize).max(3);
    let cols = w.div_ceil(cell);
    let rows = h.div_ceil(cell);
    // Average colour per cell.
    let mut avg = vec![[0f32; 3]; cols * rows];
    for (ci, a) in avg.iter_mut().enumerate() {
        let (cx, cy) = (ci % cols, ci / cols);
        let mut acc = [0f32; 3];
        let mut n = 0.0;
        for y in cy * cell..((cy + 1) * cell).min(h) {
            for x in cx * cell..((cx + 1) * cell).min(w) {
                let k = (y * w + x) * 4;
                for c in 0..3 {
                    acc[c] += img.data[k + c] as f32;
                }
                n += 1.0;
            }
        }
        *a = [acc[0] / n, acc[1] / n, acc[2] / n];
    }
    let paper = [246.0, 240.0, 222.0];
    let cf = cell as f32;
    for_each_px(img, |x, y, p| {
        let (cx, cy) = (x / cell, y / cell);
        let a = avg[cy * cols + cx];
        let l = luma(a[0], a[1], a[2]) / 255.0;
        let r = cf * 0.5 * (1.0 - l).sqrt() * 1.35 + cf * 0.06;
        let (ox, oy) = ((cx as f32 + 0.5) * cf, (cy as f32 + 0.5) * cf);
        let d = ((x as f32 + 0.5 - ox).powi(2) + (y as f32 + 0.5 - oy).powi(2)).sqrt();
        let cov = (r - d + 0.5).clamp(0.0, 1.0);
        // Boost dot saturation for a printed look.
        let al = luma(a[0], a[1], a[2]);
        for c in 0..3 {
            let dot = (al + (a[c] - al) * 1.4) * 0.85;
            p[c] = clamp8(paper[c] + (dot - paper[c]) * cov);
        }
    });
}

fn neon_edges(img: &mut RgbaImage, i: f32, ts: f64) {
    let (w, h) = (img.w as usize, img.h as usize);
    let l: Vec<f32> = img.data.chunks(4).map(|p| luma(p[0] as f32, p[1] as f32, p[2] as f32)).collect();
    let mut edges = vec![0f32; w * h];
    edges.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let at = |x: isize, yy: isize| l[(yy.clamp(0, h as isize - 1) as usize) * w + x.clamp(0, w as isize - 1) as usize];
        let y = y as isize;
        for (x, e) in row.iter_mut().enumerate() {
            let x = x as isize;
            let gx = at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1) - at(x - 1, y - 1) - 2.0 * at(x - 1, y) - at(x - 1, y + 1);
            let gy = at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1) - at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1);
            *e = ((gx * gx + gy * gy).sqrt() / 255.0).min(1.0);
        }
    });
    // Soft glow around the edges.
    let mut glow = RgbaImage { w: w as u32, h: h as u32, data: edges.iter().flat_map(|&e| [clamp8(e * 255.0); 4]).collect() };
    blur(&mut glow, h as f32 * 0.006, true, true);
    let shift = (ts * 0.15).fract() as f32;
    for_each_px(img, |x, y, p| {
        let e = edges[y * w + x];
        let g = glow.data[(y * w + x) * 4] as f32 / 255.0;
        let hue = (x as f32 / w as f32 * 0.6 + y as f32 / h as f32 * 0.3 + shift).fract();
        let col = hsv(hue, 0.85, 1.0);
        let k = (e * 1.8 + g * 1.4).min(1.6);
        for c in 0..3 {
            let base = p[c] as f32 * (1.0 - 0.88 * i);
            p[c] = clamp8(base + col[c] * k * i);
        }
    });
}

pub(crate) fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = h * 6.0;
    let c = v * s;
    let x = c * (1.0 - ((h6 % 2.0) - 1.0).abs());
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [(r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0]
}

fn mirror(img: &mut RgbaImage, both: bool) {
    let src = img.clone();
    let (w, h) = (img.w as usize, img.h as usize);
    for_each_px(img, |x, y, p| {
        let sx = if x >= w / 2 { w - 1 - x } else { x };
        let sy = if both && y >= h / 2 { h - 1 - y } else { y };
        let i = (sy * w + sx) * 4;
        p.copy_from_slice(&src.data[i..i + 4]);
    });
}

fn fisheye(img: &mut RgbaImage, i: f32) {
    let src = img.clone();
    let (w, h) = (img.w as f32, img.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let rad = (cx * cx + cy * cy).sqrt();
    let k = 0.55 * i;
    for_each_px(img, |x, y, p| {
        let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
        let r = (dx * dx + dy * dy).sqrt() / rad;
        let f = 1.0 - k * (1.0 - r * r);
        p.copy_from_slice(&sample(&src, cx + dx * f - 0.5, cy + dy * f - 0.5));
    });
}

fn light_leak(img: &mut RgbaImage, i: f32, ts: f64) {
    let (w, h) = (img.w as f32, img.h as f32);
    let t = ts as f32;
    let diag = (w * w + h * h).sqrt();
    let blobs = [
        ([255.0, 120.0, 40.0], 0.10 + 0.12 * (t * 0.6).sin(), 0.15 + 0.10 * (t * 0.45).cos(), 0.55),
        ([255.0, 60.0, 110.0], 0.92 + 0.08 * (t * 0.5 + 1.0).sin(), 0.80 + 0.12 * (t * 0.35).sin(), 0.5),
        ([255.0, 210.0, 90.0], 0.55 + 0.30 * (t * 0.27 + 2.0).sin(), -0.05, 0.4),
    ];
    for_each_px(img, |x, y, p| {
        let (fx, fy) = (x as f32 / w, y as f32 / h);
        let mut add = [0f32; 3];
        for (col, bx, by, r) in &blobs {
            let d = (((fx - bx) * w).powi(2) + ((fy - by) * h).powi(2)).sqrt() / (diag * r);
            let a = (1.0 - d).max(0.0).powi(2) * 0.85 * i;
            for c in 0..3 {
                add[c] += col[c] * a;
            }
        }
        for c in 0..3 {
            // Screen blend.
            let d = p[c] as f32 / 255.0;
            let s = (add[c] / 255.0).min(1.0);
            p[c] = clamp8((1.0 - (1.0 - d) * (1.0 - s)) * 255.0);
        }
    });
}

fn particles(img: &mut RgbaImage, i: f32, ts: f64, snow: bool) {
    let (w, h) = (img.w as f32, img.h as f32);
    let t = ts as f32;
    let n = if snow { 40 + (i * 260.0) as u32 } else { 10 + (i * 50.0) as u32 };
    let palette = [[255.0, 214.0, 140.0], [255.0, 150.0, 190.0], [150.0, 230.0, 255.0], [255.0, 255.0, 230.0]];
    let iw = img.w as i32;
    let ih = img.h as i32;
    for k in 0..n {
        let seed = if snow { 1000 } else { 2000 };
        let (r0, r1, r2, r3) = (rnd(k, seed, 1), rnd(k, seed, 2), rnd(k, seed, 3), rnd(k, seed, 4));
        let (x, y, rad, alpha, col) = if snow {
            let speed = 0.06 + 0.12 * r2;
            let y = (r1 + t * speed).fract() * (h + 20.0) - 10.0;
            let x = (r0 + 0.02 * (t * (0.8 + r3) + k as f32).sin()).rem_euclid(1.0) * w;
            (x, y, h * (0.0015 + 0.005 * r2), 0.65 + 0.35 * r3, [255.0, 255.0, 255.0])
        } else {
            let speed = 0.015 + 0.03 * r2;
            let rad = h * (0.02 + 0.05 * r3);
            let y = (r1 - t * speed).rem_euclid(1.0) * (h + rad * 2.0) - rad;
            let x = (r0 + 0.03 * (t * 0.4 + k as f32).sin()).rem_euclid(1.0) * w;
            let tw = 0.5 + 0.5 * (t * (1.0 + r2) + k as f32 * 2.0).sin();
            (x, y, rad, (0.18 + 0.25 * r2) * (0.6 + 0.4 * tw), palette[(k % 4) as usize])
        };
        let alpha = alpha * i.max(0.3);
        let x0 = ((x - rad - 1.0) as i32).max(0);
        let x1 = ((x + rad + 1.0) as i32).min(iw - 1);
        let y0 = ((y - rad - 1.0) as i32).max(0);
        let y1 = ((y + rad + 1.0) as i32).min(ih - 1);
        for yy in y0..=y1 {
            for xx in x0..=x1 {
                let d = ((xx as f32 + 0.5 - x).powi(2) + (yy as f32 + 0.5 - y).powi(2)).sqrt();
                let cov = if snow {
                    (rad - d + 0.5).clamp(0.0, 1.0)
                } else {
                    // Soft disc with a slightly brighter rim (bokeh look).
                    let edge = ((rad - d) / (rad * 0.25)).clamp(0.0, 1.0);
                    let rim = if d > rad * 0.8 { 1.25 } else { 1.0 };
                    edge * rim
                };
                if cov <= 0.0 {
                    continue;
                }
                let a = (cov * alpha).min(1.0);
                let o = ((yy * iw + xx) * 4) as usize;
                for c in 0..3 {
                    let d = img.data[o + c] as f32 / 255.0;
                    let s = col[c] / 255.0 * a;
                    img.data[o + c] = clamp8((1.0 - (1.0 - d) * (1.0 - s)) * 255.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_image() -> RgbaImage {
        let (w, h) = (64u32, 36u32);
        let mut img = RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                img.data[i] = (x * 4) as u8;
                img.data[i + 1] = (y * 7) as u8;
                img.data[i + 2] = 128;
                img.data[i + 3] = 255;
            }
        }
        img
    }

    #[test]
    fn every_effect_runs_and_is_deterministic() {
        for k in EffectKind::ALL {
            let e = Effect { kind: k, intensity: 0.8, speed: 1.0, enabled: true };
            let mut changed = false;
            for t in [0.1, 0.55, 1.37, 2.2] {
                let mut a = test_image();
                let mut b = test_image();
                apply(&mut a, &e, t);
                apply(&mut b, &e, t);
                assert_eq!(a, b, "{k:?} not deterministic");
                assert_eq!(a.data.len(), 64 * 36 * 4);
                changed |= a != test_image();
            }
            // Shadows need transparency; lightning strikes only in some cycles
            // (both covered in fx_extra's tests).
            if !k.needs_transparency() && k != EffectKind::Lightning {
                assert_eq!(changed, !k.is_motion(), "{k:?}");
            }
        }
    }

    #[test]
    fn disabled_or_zero_is_identity() {
        let mut img = test_image();
        apply(&mut img, &Effect { kind: EffectKind::Glitch, intensity: 0.0, speed: 1.0, enabled: true }, 1.0);
        apply(&mut img, &Effect { kind: EffectKind::Vhs, intensity: 1.0, speed: 1.0, enabled: false }, 1.0);
        assert_eq!(img, test_image());
    }

    #[test]
    fn blur_keeps_flat_colour_and_alpha() {
        let mut img = RgbaImage::filled(40, 30, [90, 160, 220, 255]);
        blur(&mut img, 6.0, true, true);
        assert_eq!(img.pixel(20, 15), [90, 160, 220, 255]);
        assert_eq!(img.pixel(0, 0), [90, 160, 220, 255]);
    }

    #[test]
    fn letterbox_draws_bars() {
        let mut img = RgbaImage::filled(192, 108, [200, 200, 200, 255]);
        apply(&mut img, &Effect::new(EffectKind::Letterbox), 0.0);
        assert_eq!(img.pixel(50, 0), [0, 0, 0, 255]);
        assert_eq!(img.pixel(50, 54), [200, 200, 200, 255]);
    }

    #[test]
    fn shake_moves_over_time() {
        let e = Effect::new(EffectKind::Shake);
        assert_ne!(motion(&e, 0.3), motion(&e, 0.8));
        let p = motion(&Effect::new(EffectKind::ZoomPulse), 0.0);
        assert!(p.2 > 1.0);
    }
}
