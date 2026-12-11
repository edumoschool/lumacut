//! Keyframe interpolation, in/out animations and transition modifiers.

use crate::model::*;

pub fn ease(e: Ease, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    match e {
        Ease::Linear => x,
        Ease::EaseIn => x * x * x,
        Ease::EaseOut => 1.0 - (1.0 - x).powi(3),
        Ease::EaseInOut => {
            if x < 0.5 {
                4.0 * x * x * x
            } else {
                1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
            }
        }
        Ease::Hold => 0.0,
    }
}

fn ease_out_bounce(x: f32) -> f32 {
    let (n1, d1) = (7.5625, 2.75);
    if x < 1.0 / d1 {
        n1 * x * x
    } else if x < 2.0 / d1 {
        let x = x - 1.5 / d1;
        n1 * x * x + 0.75
    } else if x < 2.5 / d1 {
        let x = x - 2.25 / d1;
        n1 * x * x + 0.9375
    } else {
        let x = x - 2.625 / d1;
        n1 * x * x + 0.984375
    }
}

/// Cheap deterministic hash → 0..1 (for flicker effects).
fn hash01(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 13;
    h as f32 / u32::MAX as f32
}

pub fn ease_out_back(x: f32) -> f32 {
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

/// Evaluate a parameter at clip-local time `t`.
pub fn eval_param(p: &Param, t: f64) -> f32 {
    let keys = &p.keys;
    match keys.len() {
        0 => p.value,
        1 => keys[0].v,
        _ => {
            if t <= keys[0].t {
                return keys[0].v;
            }
            let last = keys[keys.len() - 1];
            if t >= last.t {
                return last.v;
            }
            let i = keys.partition_point(|k| k.t <= t);
            let a = keys[i - 1];
            let b = keys[i];
            let span = (b.t - a.t).max(1e-9);
            let x = ((t - a.t) / span) as f32;
            let w = ease(a.ease, x);
            a.v + (b.v - a.v) * w
        }
    }
}

/// Insert or replace a keyframe at clip-local time `t`.
pub fn set_key(p: &mut Param, t: f64, v: f32) {
    if let Some(k) = p.keys.iter_mut().find(|k| (k.t - t).abs() < 1e-3) {
        k.v = v;
    } else {
        let i = p.keys.partition_point(|k| k.t < t);
        p.keys.insert(i, Keyframe { t, v, ease: Ease::EaseInOut });
    }
}

pub fn remove_key(p: &mut Param, t: f64) {
    p.keys.retain(|k| (k.t - t).abs() >= 1e-3);
    if p.keys.is_empty() {
        // keep the last evaluated value as static
    }
}

pub fn has_key_at(p: &Param, t: f64) -> bool {
    p.keys.iter().any(|k| (k.t - t).abs() < 1e-3)
}

/// Set a parameter "the CapCut way": if it is animated, edit/add the keyframe
/// at the playhead; otherwise change the static value.
pub fn set_param_at(p: &mut Param, t: f64, v: f32) {
    if p.is_animated() {
        set_key(p, t, v);
    } else {
        p.value = v;
    }
}

/// Region mask in normalized canvas coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mask {
    /// Visible where x < p
    RevealRight(f32),
    /// Visible where x > 1 - p
    RevealLeft(f32),
    /// Visible where y < p
    RevealDown(f32),
    /// Visible where y > 1 - p
    RevealUp(f32),
    /// Visible inside a circle of radius p (in units of the canvas half-diagonal).
    Circle(f32),
    /// Radial sweep clockwise from 12 o'clock.
    Clock(f32),
    /// Vertical slit opening from the centre (horizontal barn door).
    BarnH(f32),
    /// Horizontal slit opening from the centre.
    BarnV(f32),
    /// Soft diagonal wipe from the top-left.
    Diagonal(f32),
    /// Venetian blinds.
    Blinds(f32),
    /// Random tiles.
    Checker(f32),
    Diamond(f32),
    Heart(f32),
}

/// Per-letter text animation (applied by the text rasterizer).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CharAnim {
    Rise,
    Fade,
    Pop,
}

/// Geometric re-sampling of a layer's own image (3D turns, ripples, burns).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Warp {
    /// Perspective turn about a vertical axis at `pivot` (0 = left edge,
    /// 1 = right edge); `angle` in degrees, positive turns the right side away.
    Turn { angle: f32, pivot: f32 },
    /// Concentric water ripple: strength 0..1 and phase (radians).
    Ripple { amount: f32, phase: f32 },
    /// Horizontal stretch by `sx` about `anchor` (0 = left edge, 1 = right edge).
    Stretch { sx: f32, anchor: f32 },
    /// Film burn reveal: 0 = nothing visible, 1 = fully revealed.
    Burn(f32),
}

/// Multiplicative / additive modifiers applied on top of a clip's transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mods {
    pub opacity: f32,
    pub scale: f32,
    pub dx: f32,
    pub dy: f32,
    pub rotation: f32,
    pub tint: Option<([u8; 3], f32)>,
    pub mask: Option<Mask>,
    pub text_reveal: f32,
    /// Transient effect strengths (0..1) used by transitions / animations.
    pub blur: f32,
    pub motion_blur: f32,
    pub pixelate: f32,
    pub glitch: f32,
    /// Per-letter animation progress (text only).
    pub chars: Option<(CharAnim, f32)>,
    /// Letter wave (phase radians, amplitude in em) (text only).
    pub wave: Option<(f32, f32)>,
    /// Radial zoom blur strength 0..1.
    pub zoom_blur: f32,
    pub warp: Option<Warp>,
}

impl Default for Mods {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            scale: 1.0,
            dx: 0.0,
            dy: 0.0,
            rotation: 0.0,
            tint: None,
            mask: None,
            text_reveal: 1.0,
            blur: 0.0,
            motion_blur: 0.0,
            pixelate: 0.0,
            glitch: 0.0,
            chars: None,
            wave: None,
            zoom_blur: 0.0,
            warp: None,
        }
    }
}

impl Mods {
    pub fn combine(mut self, o: Mods) -> Mods {
        self.opacity *= o.opacity;
        self.scale *= o.scale;
        self.dx += o.dx;
        self.dy += o.dy;
        self.rotation += o.rotation;
        if o.tint.is_some() {
            self.tint = o.tint;
        }
        if o.mask.is_some() {
            self.mask = o.mask;
        }
        self.text_reveal = self.text_reveal.min(o.text_reveal);
        self.blur = self.blur.max(o.blur);
        self.motion_blur = self.motion_blur.max(o.motion_blur);
        self.pixelate = self.pixelate.max(o.pixelate);
        self.glitch = self.glitch.max(o.glitch);
        if o.chars.is_some() {
            self.chars = o.chars;
        }
        if o.wave.is_some() {
            self.wave = o.wave;
        }
        self.zoom_blur = self.zoom_blur.max(o.zoom_blur);
        if o.warp.is_some() {
            self.warp = o.warp;
        }
        self
    }
}

/// Modifiers for the incoming clip (B) of a transition at progress `p` (0..1).
pub fn transition_in_mods(kind: TransitionKind, p: f32) -> Mods {
    let p = p.clamp(0.0, 1.0);
    let s = ease(Ease::EaseInOut, p);
    let mut m = Mods::default();
    match kind {
        TransitionKind::Dissolve => m.opacity = p,
        TransitionKind::DipBlack | TransitionKind::DipWhite => {
            let c = if kind == TransitionKind::DipBlack { [0, 0, 0] } else { [255, 255, 255] };
            if p < 0.5 {
                m.opacity = p * 2.0;
                m.tint = Some((c, 1.0));
            } else {
                m.tint = Some((c, (1.0 - p) * 2.0));
            }
        }
        TransitionKind::WipeLeft => m.mask = Some(Mask::RevealLeft(s)),
        TransitionKind::WipeRight => m.mask = Some(Mask::RevealRight(s)),
        TransitionKind::WipeUp => m.mask = Some(Mask::RevealUp(s)),
        TransitionKind::WipeDown => m.mask = Some(Mask::RevealDown(s)),
        TransitionKind::SlideLeft | TransitionKind::PushLeft => m.dx = 1.0 - s,
        TransitionKind::SlideRight | TransitionKind::PushRight => m.dx = -(1.0 - s),
        TransitionKind::SlideUp => m.dy = 1.0 - s,
        TransitionKind::SlideDown => m.dy = -(1.0 - s),
        TransitionKind::ZoomIn => {
            m.scale = 0.6 + 0.4 * s;
            m.opacity = p;
        }
        TransitionKind::Iris => m.mask = Some(Mask::Circle(s * 1.05)),
        TransitionKind::ZoomOut => {
            m.scale = 1.8 - 0.8 * s;
            m.opacity = (p * 1.6).min(1.0);
        }
        TransitionKind::SpinIn => {
            m.rotation = (1.0 - s) * -200.0;
            m.scale = 0.2 + 0.8 * s;
            m.opacity = (p * 2.0).min(1.0);
        }
        TransitionKind::WhipLeft | TransitionKind::WhipRight => {
            let dir = if kind == TransitionKind::WhipLeft { 1.0 } else { -1.0 };
            let e = ease(Ease::EaseOut, p);
            m.dx = (1.0 - e) * dir;
            m.motion_blur = (1.0 - p).min(1.0) * 0.9 + 0.1 * (1.0 - e);
        }
        TransitionKind::Flash => {
            // Old clip stays until the flash peaks, then the new one burns in.
            m.opacity = (p * 4.0).min(1.0);
            let peak = if p < 0.25 { 1.0 } else { ((1.0 - p) / 0.75).powf(1.5) };
            m.tint = Some(([255, 255, 255], peak));
        }
        TransitionKind::Glitch => {
            let flick = hash01((p * 20.0) as u32, 77) < 0.3;
            m.opacity = if p < 0.5 { if flick { 1.0 } else { 0.0 } } else if flick { 0.0 } else { 1.0 };
            m.glitch = 1.0 - (2.0 * p - 1.0).abs() * 0.6;
        }
        TransitionKind::BlurDissolve => {
            m.opacity = s;
            m.blur = (1.0 - p) * 0.9;
        }
        TransitionKind::Pixelate => {
            m.opacity = if p < 0.5 { 0.0 } else { 1.0 };
            m.pixelate = if p < 0.5 { 1.0 } else { (1.0 - p) * 2.0 };
        }
        TransitionKind::ClockWipe => m.mask = Some(Mask::Clock(s)),
        TransitionKind::BarnDoorH => m.mask = Some(Mask::BarnH(s)),
        TransitionKind::BarnDoorV => m.mask = Some(Mask::BarnV(s)),
        TransitionKind::DiagonalWipe => m.mask = Some(Mask::Diagonal(s)),
        TransitionKind::Blinds => m.mask = Some(Mask::Blinds(s)),
        TransitionKind::Checker => m.mask = Some(Mask::Checker(p)),
        TransitionKind::DiamondIris => m.mask = Some(Mask::Diamond(s)),
        TransitionKind::Heart => m.mask = Some(Mask::Heart(s)),
        TransitionKind::BlurSlide => {
            m.dx = 1.0 - s;
            m.motion_blur = (std::f32::consts::PI * p).sin() * 0.8;
        }
        TransitionKind::PageFlip => {
            // Turns in about its left edge like a page landing on the stack.
            m.warp = Some(Warp::Turn { angle: 89.0 * (1.0 - s), pivot: 0.0 });
            m.tint = Some(([0, 0, 0], 0.5 * (1.0 - s)));
        }
        TransitionKind::Crosswarp => {
            m.warp = Some(Warp::Stretch { sx: 1.0 + 2.5 * (1.0 - s), anchor: 1.0 });
            m.opacity = smoothstep(0.25, 0.75, p);
        }
        TransitionKind::CrossZoom => {
            m.opacity = smoothstep(0.4, 0.6, p);
            m.scale = 1.0 + 0.9 * (1.0 - s);
            m.zoom_blur = (1.0 - p) * 1.0;
        }
        TransitionKind::Cube => {
            m.warp = Some(Warp::Turn { angle: 90.0 * (1.0 - s), pivot: 0.0 });
            m.dx = 1.0 - s;
            m.tint = Some(([0, 0, 0], 0.45 * (1.0 - s)));
        }
        TransitionKind::DreamyZoom => {
            m.opacity = s;
            m.scale = 1.25 - 0.25 * s;
            m.rotation = -8.0 * (1.0 - s);
            m.blur = (1.0 - p) * 0.35;
            m.tint = Some(([255, 240, 255], 0.35 * (std::f32::consts::PI * p).sin()));
        }
        TransitionKind::FilmBurn => m.warp = Some(Warp::Burn(p)),
        TransitionKind::Flip => {
            if p < 0.5 {
                m.opacity = 0.0;
            } else {
                let q = ease(Ease::EaseOut, (p - 0.5) * 2.0);
                m.warp = Some(Warp::Turn { angle: -90.0 * (1.0 - q), pivot: 0.5 });
                m.scale = 0.9 + 0.1 * q;
            }
        }
        TransitionKind::LinearBlur => {
            m.opacity = s;
            m.motion_blur = (std::f32::consts::PI * p).sin();
        }
        TransitionKind::Ripple => {
            m.opacity = s;
            m.warp = Some(Warp::Ripple { amount: (std::f32::consts::PI * p).sin(), phase: p * 14.0 });
        }
        TransitionKind::Swap => {
            let k = (std::f32::consts::PI * p).sin();
            m.opacity = if p < 0.5 { 0.0 } else { 1.0 };
            m.dx = 0.42 * k;
            m.scale = 1.0 - 0.3 * k;
        }
        TransitionKind::ZoomBlur => {
            m.opacity = s;
            m.zoom_blur = (std::f32::consts::PI * p).sin();
        }
        TransitionKind::ZoomInOut => {
            m.opacity = smoothstep(0.35, 0.65, p);
            m.scale = 0.55 + 0.45 * s;
        }
    }
    m
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Modifiers for the outgoing clip (A) of a transition at progress `p`.
pub fn transition_out_mods(kind: TransitionKind, p: f32) -> Option<Mods> {
    let s = ease(Ease::EaseInOut, p.clamp(0.0, 1.0));
    match kind {
        TransitionKind::PushLeft => Some(Mods { dx: -s, ..Default::default() }),
        TransitionKind::PushRight => Some(Mods { dx: s, ..Default::default() }),
        TransitionKind::WhipLeft | TransitionKind::WhipRight => {
            let dir = if kind == TransitionKind::WhipLeft { -1.0 } else { 1.0 };
            let e = ease(Ease::EaseIn, p);
            Some(Mods { dx: e * dir, motion_blur: (p * 1.4).min(1.0), ..Default::default() })
        }
        TransitionKind::BlurDissolve => Some(Mods { blur: p.min(1.0) * 0.9, ..Default::default() }),
        TransitionKind::Pixelate => Some(Mods { pixelate: (p * 2.0).min(1.0), ..Default::default() }),
        TransitionKind::Glitch => Some(Mods { glitch: (p * 2.0).min(1.0), ..Default::default() }),
        TransitionKind::BlurSlide => Some(Mods { dx: -s, motion_blur: (std::f32::consts::PI * p).sin() * 0.8, ..Default::default() }),
        TransitionKind::Crosswarp => Some(Mods { warp: Some(Warp::Stretch { sx: 1.0 + 2.5 * s, anchor: 0.0 }), ..Default::default() }),
        TransitionKind::CrossZoom => Some(Mods { scale: 1.0 + 0.9 * s, zoom_blur: p, ..Default::default() }),
        TransitionKind::Cube => Some(Mods {
            warp: Some(Warp::Turn { angle: -90.0 * s, pivot: 1.0 }),
            dx: -s,
            tint: Some(([0, 0, 0], 0.45 * s)),
            ..Default::default()
        }),
        TransitionKind::DreamyZoom => Some(Mods { scale: 1.0 + 0.25 * s, rotation: 8.0 * s, blur: p * 0.35, ..Default::default() }),
        TransitionKind::Flip => {
            if p < 0.5 {
                let q = ease(Ease::EaseIn, p * 2.0);
                Some(Mods { warp: Some(Warp::Turn { angle: 90.0 * q, pivot: 0.5 }), scale: 1.0 - 0.1 * q, ..Default::default() })
            } else {
                Some(Mods { opacity: 0.0, ..Default::default() })
            }
        }
        TransitionKind::LinearBlur => Some(Mods { motion_blur: (std::f32::consts::PI * p).sin(), ..Default::default() }),
        TransitionKind::Ripple => Some(Mods {
            warp: Some(Warp::Ripple { amount: (std::f32::consts::PI * p).sin(), phase: p * 14.0 }),
            ..Default::default()
        }),
        TransitionKind::Swap => {
            let k = (std::f32::consts::PI * p).sin();
            Some(Mods { dx: -0.42 * k, scale: 1.0 - 0.3 * k, tint: Some(([0, 0, 0], 0.3 * k)), ..Default::default() })
        }
        TransitionKind::ZoomBlur => Some(Mods { zoom_blur: (std::f32::consts::PI * p).sin(), ..Default::default() }),
        TransitionKind::ZoomInOut => Some(Mods { scale: 1.0 - 0.45 * s, ..Default::default() }),
        _ => None,
    }
}

/// Modifiers for a clip in/out animation. `q` runs 0→1 as the clip becomes
/// fully visible (for "out" animations pass the reversed progress).
pub fn anim_mods(kind: AnimKind, q: f32, is_out: bool) -> Mods {
    let q = q.clamp(0.0, 1.0);
    let e = ease(Ease::EaseOut, q);
    let dir = if is_out { -1.0 } else { 1.0 };
    let mut m = Mods::default();
    match kind {
        AnimKind::Fade => m.opacity = q,
        AnimKind::ZoomIn => {
            m.scale = 0.5 + 0.5 * e;
            m.opacity = q;
        }
        AnimKind::ZoomOut => {
            m.scale = 1.6 - 0.6 * e;
            m.opacity = q;
        }
        AnimKind::SlideLeft => {
            m.dx = (1.0 - e) * 0.6 * dir;
            m.opacity = q.min(1.0) * 0.5 + 0.5 * e;
        }
        AnimKind::SlideRight => {
            m.dx = -(1.0 - e) * 0.6 * dir;
            m.opacity = 0.5 + 0.5 * e;
        }
        AnimKind::SlideUp => {
            m.dy = (1.0 - e) * 0.6 * dir;
            m.opacity = 0.5 + 0.5 * e;
        }
        AnimKind::SlideDown => {
            m.dy = -(1.0 - e) * 0.6 * dir;
            m.opacity = 0.5 + 0.5 * e;
        }
        AnimKind::Spin => {
            m.rotation = (1.0 - e) * -360.0 * dir;
            m.scale = e.max(0.01);
            m.opacity = q;
        }
        AnimKind::Pop => {
            m.scale = ease_out_back(q).max(0.0);
            m.opacity = (q * 2.0).min(1.0);
        }
        AnimKind::Typewriter => m.text_reveal = q,
        AnimKind::Bounce => {
            m.scale = ease_out_bounce(q).max(0.01);
            m.opacity = (q * 3.0).min(1.0);
        }
        AnimKind::Drop => {
            m.dy = -(1.0 - ease_out_bounce(q)) * 0.6;
            m.opacity = (q * 3.0).min(1.0);
        }
        AnimKind::BlurIn => {
            m.blur = (1.0 - e) * 0.9;
            m.opacity = q;
        }
        AnimKind::GlitchIn => {
            let flick = q < 1.0 && hash01((q * 14.0) as u32, 31) < 0.35;
            m.opacity = if flick { 0.25 } else { (q * 2.0).min(1.0) };
            m.glitch = (1.0 - q) * 0.9;
        }
        AnimKind::Wipe => {
            m.mask = Some(if is_out { Mask::RevealLeft(e) } else { Mask::RevealRight(e) });
        }
        AnimKind::LettersRise => m.chars = Some((CharAnim::Rise, q)),
        AnimKind::LettersFade => m.chars = Some((CharAnim::Fade, q)),
        AnimKind::LettersPop => m.chars = Some((CharAnim::Pop, q)),
    }
    m
}

/// Modifiers for a looping animation at clip-local time `lt`.
pub fn loop_mods(l: &LoopAnim, lt: f64) -> Mods {
    use std::f32::consts::TAU;
    let t = lt as f32 * l.speed.max(0.01);
    let a = l.amount.max(0.0);
    let mut m = Mods::default();
    match l.kind {
        LoopKind::Pulse => m.scale = 1.0 + 0.06 * a * (TAU * t).sin(),
        LoopKind::Heartbeat => {
            let ph = (t * 1.1).fract();
            let beat = (-((ph * 14.0).powi(2))).exp() + 0.6 * (-(((ph - 0.2) * 14.0).powi(2))).exp();
            m.scale = 1.0 + 0.1 * a * beat;
        }
        LoopKind::Float => m.dy = 0.015 * a * (TAU * t * 0.5).sin(),
        LoopKind::Wiggle => m.rotation = 6.0 * a * (TAU * t * 1.5).sin(),
        LoopKind::Shake => {
            m.dx = 0.006 * a * ((t * 37.0).sin() + 0.6 * (t * 53.0 + 1.0).sin());
            m.dy = 0.006 * a * ((t * 41.0 + 2.0).sin() + 0.6 * (t * 59.0).sin());
        }
        LoopKind::Blink => m.opacity = 1.0 - a.min(1.0) * 0.75 * (0.5 - 0.5 * (TAU * t * 1.2).cos()),
        LoopKind::Spin => m.rotation = 360.0 * (t * 0.25).fract(),
        LoopKind::Wave => {
            m.wave = Some((TAU * t * 1.2, 0.12 * a));
            m.dy = 0.0;
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyframes_interpolate() {
        let mut p = Param::new(0.0);
        p.keys.push(Keyframe { t: 0.0, v: 0.0, ease: Ease::Linear });
        p.keys.push(Keyframe { t: 2.0, v: 10.0, ease: Ease::Linear });
        assert!((eval_param(&p, 1.0) - 5.0).abs() < 1e-5);
        assert_eq!(eval_param(&p, -1.0), 0.0);
        assert_eq!(eval_param(&p, 3.0), 10.0);
    }

    #[test]
    fn set_param_respects_animation() {
        let mut p = Param::new(1.0);
        set_param_at(&mut p, 0.5, 2.0);
        assert_eq!(p.value, 2.0);
        set_key(&mut p, 0.0, 1.0);
        set_param_at(&mut p, 1.0, 3.0);
        assert_eq!(p.keys.len(), 2);
    }
}
