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

fn ease_out_back(x: f32) -> f32 {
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
}

impl Default for Mods {
    fn default() -> Self {
        Self { opacity: 1.0, scale: 1.0, dx: 0.0, dy: 0.0, rotation: 0.0, tint: None, mask: None, text_reveal: 1.0 }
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
    }
    m
}

/// Modifiers for the outgoing clip (A) of a transition at progress `p`.
pub fn transition_out_mods(kind: TransitionKind, p: f32) -> Option<Mods> {
    let s = ease(Ease::EaseInOut, p.clamp(0.0, 1.0));
    match kind {
        TransitionKind::PushLeft => Some(Mods { dx: -s, ..Default::default() }),
        TransitionKind::PushRight => Some(Mods { dx: s, ..Default::default() }),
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
