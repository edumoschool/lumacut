//! Keyframes on any animatable clip property ("the CapCut way").
//!
//! Transform properties keep their keyframes in `Clip::transform` (as
//! before); every other animatable property (colour adjustments, filter and
//! LUT strength, volume, effect intensity) stores its keyframes in
//! `Clip::key_tracks`, while its static value stays in the usual clip field.
//! When a property has keyframes, the keyframes win.

use crate::anim::{ease, eval_param};
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Two keyframes closer than this (seconds) are the same keyframe.
pub const KEY_EPS: f64 = 1e-3;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AnimProp {
    X,
    Y,
    Scale,
    Rotation,
    Opacity,
    Brightness,
    Contrast,
    Saturation,
    Exposure,
    Temperature,
    Tint,
    Highlights,
    Shadows,
    Vignette,
    FilterStrength,
    LutStrength,
    Volume,
    /// Intensity of `effects[i]`.
    EffectIntensity(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyGroup {
    Transform,
    Color,
    Audio,
    Effects,
}

impl KeyGroup {
    pub fn label(self) -> &'static str {
        match self {
            KeyGroup::Transform => "Transform",
            KeyGroup::Color => "Colour",
            KeyGroup::Audio => "Audio",
            KeyGroup::Effects => "Effects",
        }
    }
}

impl AnimProp {
    pub const TRANSFORM: [AnimProp; 5] = [AnimProp::X, AnimProp::Y, AnimProp::Scale, AnimProp::Rotation, AnimProp::Opacity];
    pub const COLOR: [AnimProp; 9] = [
        AnimProp::Brightness,
        AnimProp::Contrast,
        AnimProp::Saturation,
        AnimProp::Exposure,
        AnimProp::Temperature,
        AnimProp::Tint,
        AnimProp::Highlights,
        AnimProp::Shadows,
        AnimProp::Vignette,
    ];

    pub fn transform(p: TransformProp) -> Self {
        match p {
            TransformProp::X => AnimProp::X,
            TransformProp::Y => AnimProp::Y,
            TransformProp::Scale => AnimProp::Scale,
            TransformProp::Rotation => AnimProp::Rotation,
            TransformProp::Opacity => AnimProp::Opacity,
        }
    }

    pub fn as_transform(self) -> Option<TransformProp> {
        Some(match self {
            AnimProp::X => TransformProp::X,
            AnimProp::Y => TransformProp::Y,
            AnimProp::Scale => TransformProp::Scale,
            AnimProp::Rotation => TransformProp::Rotation,
            AnimProp::Opacity => TransformProp::Opacity,
            _ => return None,
        })
    }

    pub fn group(self) -> KeyGroup {
        match self {
            AnimProp::X | AnimProp::Y | AnimProp::Scale | AnimProp::Rotation | AnimProp::Opacity => KeyGroup::Transform,
            AnimProp::Volume => KeyGroup::Audio,
            AnimProp::EffectIntensity(_) => KeyGroup::Effects,
            _ => KeyGroup::Color,
        }
    }

    /// Human label; effect intensities are named after the effect.
    pub fn label(self, clip: &Clip) -> String {
        match self {
            AnimProp::X => "Position X".into(),
            AnimProp::Y => "Position Y".into(),
            AnimProp::Scale => "Scale".into(),
            AnimProp::Rotation => "Rotation".into(),
            AnimProp::Opacity => "Opacity".into(),
            AnimProp::Brightness => "Brightness".into(),
            AnimProp::Contrast => "Contrast".into(),
            AnimProp::Saturation => "Saturation".into(),
            AnimProp::Exposure => "Exposure".into(),
            AnimProp::Temperature => "Temperature".into(),
            AnimProp::Tint => "Tint".into(),
            AnimProp::Highlights => "Highlights".into(),
            AnimProp::Shadows => "Shadows".into(),
            AnimProp::Vignette => "Vignette".into(),
            AnimProp::FilterStrength => "Filter strength".into(),
            AnimProp::LutStrength => "LUT strength".into(),
            AnimProp::Volume => "Volume".into(),
            AnimProp::EffectIntensity(i) => match clip.effects.get(i as usize) {
                Some(e) => format!("{} intensity", e.kind.label()),
                None => format!("Effect {} intensity", i + 1),
            },
        }
    }

    /// Stable id for scripts / MCP (`brightness`, `effect_intensity:0`).
    pub fn id(self) -> String {
        match self {
            AnimProp::EffectIntensity(i) => format!("effect_intensity:{i}"),
            other => {
                let s = format!("{other:?}");
                let mut out = String::new();
                for (i, ch) in s.chars().enumerate() {
                    if ch.is_uppercase() && i > 0 {
                        out.push('_');
                    }
                    out.extend(ch.to_lowercase());
                }
                out
            }
        }
    }

    /// Value range (stored units).
    pub fn range(self) -> (f32, f32) {
        match self {
            AnimProp::X | AnimProp::Y => (-1.0, 1.0),
            AnimProp::Scale => (0.05, 5.0),
            AnimProp::Rotation => (-180.0, 180.0),
            AnimProp::Opacity | AnimProp::FilterStrength | AnimProp::LutStrength | AnimProp::EffectIntensity(_) => (0.0, 1.0),
            AnimProp::Volume => (0.0, 4.0),
            _ => (-1.0, 1.0),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct KeyTrack {
    pub prop: AnimProp,
    pub keys: Vec<Keyframe>,
}

// ---------------------------------------------------------------------------
// Curves
// ---------------------------------------------------------------------------

/// CSS-style cubic-bezier(x1, y1, x2, y2) evaluated at `x` (0..1).
pub fn cubic_bezier(c: [f32; 4], x: f32) -> f32 {
    let [x1, y1, x2, y2] = c;
    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);
    let x = x.clamp(0.0, 1.0);
    let bx = |s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * x1 + 3.0 * (1.0 - s) * s * s * x2 + s * s * s;
    let by = |s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * y1 + 3.0 * (1.0 - s) * s * s * y2 + s * s * s;
    let dbx = |s: f32| 3.0 * (1.0 - s) * (1.0 - s) * x1 + 6.0 * (1.0 - s) * s * (x2 - x1) + 3.0 * s * s * (1.0 - x2);
    // Newton steps, then bisection as a fallback.
    let mut s = x;
    for _ in 0..8 {
        let d = dbx(s);
        if d.abs() < 1e-6 {
            break;
        }
        let ns = s - (bx(s) - x) / d;
        if !(0.0..=1.0).contains(&ns) {
            break;
        }
        s = ns;
    }
    if (bx(s) - x).abs() > 1e-4 {
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..30 {
            s = (lo + hi) / 2.0;
            if bx(s) < x {
                lo = s;
            } else {
                hi = s;
            }
        }
    }
    by(s)
}

/// Shape of the segment that starts at keyframe `k`, at progress `x`.
pub fn key_curve(k: &Keyframe, x: f32) -> f32 {
    match k.curve {
        Some(c) => cubic_bezier(c, x),
        None => ease(k.ease, x),
    }
}

/// Interpolate keyframes at `t`; `fallback` when there are none.
pub fn eval_keys(keys: &[Keyframe], t: f64, fallback: f32) -> f32 {
    match keys.len() {
        0 => fallback,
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
            let (a, b) = (keys[i - 1], keys[i]);
            let x = ((t - a.t) / (b.t - a.t).max(1e-9)) as f32;
            a.v + (b.v - a.v) * key_curve(&a, x)
        }
    }
}

fn upsert(keys: &mut Vec<Keyframe>, t: f64, v: f32) {
    if let Some(k) = keys.iter_mut().find(|k| (k.t - t).abs() < KEY_EPS) {
        k.v = v;
    } else {
        // A new key inherits the curve of the segment it splits.
        let i = keys.partition_point(|k| k.t < t);
        let (ease, curve) = match i.checked_sub(1).and_then(|j| keys.get(j)) {
            Some(prev) => (prev.ease, prev.curve),
            None => (Ease::EaseInOut, None),
        };
        keys.insert(i, Keyframe { t, v, ease, curve });
    }
}

// ---------------------------------------------------------------------------
// Clip API
// ---------------------------------------------------------------------------

impl Clip {
    /// Keyframes of a property (empty if not animated).
    pub fn keys(&self, p: AnimProp) -> &[Keyframe] {
        match p.as_transform() {
            Some(tp) => &self.transform.get(tp).keys,
            None => self.key_tracks.iter().find(|k| k.prop == p).map(|k| k.keys.as_slice()).unwrap_or(&[]),
        }
    }

    /// Mutable keyframes, creating an empty track if needed (call
    /// [`Clip::prune_keys`] after removing keyframes).
    pub fn keys_mut(&mut self, p: AnimProp) -> &mut Vec<Keyframe> {
        if let Some(tp) = p.as_transform() {
            return &mut self.transform.get_mut(tp).keys;
        }
        let i = match self.key_tracks.iter().position(|k| k.prop == p) {
            Some(i) => i,
            None => {
                self.key_tracks.push(KeyTrack { prop: p, keys: Vec::new() });
                self.key_tracks.len() - 1
            }
        };
        &mut self.key_tracks[i].keys
    }

    pub fn is_prop_animated(&self, p: AnimProp) -> bool {
        !self.keys(p).is_empty()
    }

    /// The property's value when it has no keyframes.
    pub fn static_value(&self, p: AnimProp) -> f32 {
        let c = &self.color;
        match p {
            AnimProp::X | AnimProp::Y | AnimProp::Scale | AnimProp::Rotation | AnimProp::Opacity => {
                self.transform.get(p.as_transform().expect("transform")).value
            }
            AnimProp::Brightness => c.brightness,
            AnimProp::Contrast => c.contrast,
            AnimProp::Saturation => c.saturation,
            AnimProp::Exposure => c.exposure,
            AnimProp::Temperature => c.temperature,
            AnimProp::Tint => c.tint,
            AnimProp::Highlights => c.highlights,
            AnimProp::Shadows => c.shadows,
            AnimProp::Vignette => c.vignette,
            AnimProp::FilterStrength => self.filter_strength,
            AnimProp::LutStrength => self.lut_strength,
            AnimProp::Volume => self.volume,
            AnimProp::EffectIntensity(i) => self.effects.get(i as usize).map(|e| e.intensity).unwrap_or(0.0),
        }
    }

    pub fn set_static(&mut self, p: AnimProp, v: f32) {
        let c = &mut self.color;
        match p {
            AnimProp::X | AnimProp::Y | AnimProp::Scale | AnimProp::Rotation | AnimProp::Opacity => {
                self.transform.get_mut(p.as_transform().expect("transform")).value = v
            }
            AnimProp::Brightness => c.brightness = v,
            AnimProp::Contrast => c.contrast = v,
            AnimProp::Saturation => c.saturation = v,
            AnimProp::Exposure => c.exposure = v,
            AnimProp::Temperature => c.temperature = v,
            AnimProp::Tint => c.tint = v,
            AnimProp::Highlights => c.highlights = v,
            AnimProp::Shadows => c.shadows = v,
            AnimProp::Vignette => c.vignette = v,
            AnimProp::FilterStrength => self.filter_strength = v,
            AnimProp::LutStrength => self.lut_strength = v,
            AnimProp::Volume => self.volume = v,
            AnimProp::EffectIntensity(i) => {
                if let Some(e) = self.effects.get_mut(i as usize) {
                    e.intensity = v;
                }
            }
        }
    }

    /// Value at clip-local time `lt`.
    pub fn value_at(&self, p: AnimProp, lt: f64) -> f32 {
        match p.as_transform() {
            Some(tp) => eval_param(self.transform.get(tp), lt),
            None => eval_keys(self.keys(p), lt, self.static_value(p)),
        }
    }

    /// Edit a value at the playhead: an animated property gets (or updates)
    /// a keyframe there, a static one just changes.
    pub fn set_value_at(&mut self, p: AnimProp, lt: f64, v: f32) {
        if self.is_prop_animated(p) {
            upsert(self.keys_mut(p), lt, v);
        } else {
            self.set_static(p, v);
        }
    }

    pub fn has_key(&self, p: AnimProp, lt: f64) -> bool {
        self.keys(p).iter().any(|k| (k.t - lt).abs() < KEY_EPS)
    }

    /// Add a keyframe holding the current value.
    pub fn add_key(&mut self, p: AnimProp, lt: f64) {
        let v = self.value_at(p, lt);
        upsert(self.keys_mut(p), lt, v);
    }

    /// Add a keyframe with an explicit value (the first keyframe also sets
    /// the static value, so removing every keyframe leaves it in place).
    pub fn set_key(&mut self, p: AnimProp, lt: f64, v: f32) {
        if !self.is_prop_animated(p) {
            self.set_static(p, v);
        }
        upsert(self.keys_mut(p), lt, v);
    }

    /// Remove the keyframe at `lt`; the last one removed leaves the
    /// property at its current value.
    pub fn remove_key(&mut self, p: AnimProp, lt: f64) {
        let v = self.value_at(p, lt);
        let keys = self.keys_mut(p);
        keys.retain(|k| (k.t - lt).abs() >= KEY_EPS);
        if keys.is_empty() {
            self.set_static(p, v);
        }
        self.prune_keys();
    }

    pub fn toggle_key(&mut self, p: AnimProp, lt: f64) {
        if self.has_key(p, lt) {
            self.remove_key(p, lt);
        } else {
            self.add_key(p, lt);
        }
    }

    /// Remove every keyframe of a property, keeping its value at `lt`.
    pub fn clear_keys(&mut self, p: AnimProp, lt: f64) {
        let v = self.value_at(p, lt);
        self.keys_mut(p).clear();
        self.set_static(p, v);
        self.prune_keys();
    }

    pub fn prune_keys(&mut self) {
        let n = self.effects.len();
        self.key_tracks.retain(|k| !k.keys.is_empty() && !matches!(k.prop, AnimProp::EffectIntensity(i) if i as usize >= n));
    }

    /// Every property that has keyframes, transform first.
    pub fn animated_props(&self) -> Vec<AnimProp> {
        let mut out: Vec<AnimProp> = AnimProp::TRANSFORM.into_iter().filter(|p| self.is_prop_animated(*p)).collect();
        out.extend(self.key_tracks.iter().filter(|k| !k.keys.is_empty()).map(|k| k.prop));
        out
    }

    /// Sorted, de-duplicated keyframe times over all properties.
    pub fn key_times(&self) -> Vec<f64> {
        let mut ts: Vec<f64> = Vec::new();
        self.for_each_keys(|_, keys| ts.extend(keys.iter().map(|k| k.t)));
        ts.sort_by(|a, b| a.total_cmp(b));
        ts.dedup_by(|a, b| (*a - *b).abs() < KEY_EPS);
        ts
    }

    pub fn prev_key_time(&self, lt: f64) -> Option<f64> {
        self.key_times().into_iter().rev().find(|t| *t < lt - KEY_EPS)
    }

    pub fn next_key_time(&self, lt: f64) -> Option<f64> {
        self.key_times().into_iter().find(|t| *t > lt + KEY_EPS)
    }

    pub fn for_each_keys(&self, mut f: impl FnMut(AnimProp, &[Keyframe])) {
        for p in AnimProp::TRANSFORM {
            f(p, self.keys(p));
        }
        for k in &self.key_tracks {
            f(k.prop, &k.keys);
        }
    }

    pub fn for_each_keys_mut(&mut self, mut f: impl FnMut(AnimProp, &mut Vec<Keyframe>)) {
        for tp in TransformProp::ALL {
            f(AnimProp::transform(tp), &mut self.transform.get_mut(tp).keys);
        }
        for k in &mut self.key_tracks {
            f(k.prop, &mut k.keys);
        }
    }

    /// Move every keyframe at `from` to `to` (clamped to the clip), replacing
    /// keyframes already there. Returns the time actually used.
    pub fn move_keys(&mut self, from: f64, to: f64) -> f64 {
        let to = to.clamp(0.0, self.duration);
        self.for_each_keys_mut(|_, keys| {
            if let Some(i) = keys.iter().position(|k| (k.t - from).abs() < KEY_EPS) {
                let mut k = keys.remove(i);
                keys.retain(|o| (o.t - to).abs() >= KEY_EPS);
                k.t = to;
                let j = keys.partition_point(|o| o.t < to);
                keys.insert(j, k);
            }
        });
        to
    }

    /// Delete every keyframe at `lt` (all properties).
    pub fn delete_keys_at(&mut self, lt: f64) {
        let props: Vec<AnimProp> = self.animated_props().into_iter().filter(|p| self.has_key(*p, lt)).collect();
        for p in props {
            self.remove_key(p, lt);
        }
    }

    /// Set the curve of the segments starting at `lt` (all properties).
    pub fn set_curve_at(&mut self, lt: f64, ease: Ease, curve: Option<[f32; 4]>) {
        self.for_each_keys_mut(|_, keys| {
            for k in keys.iter_mut().filter(|k| (k.t - lt).abs() < KEY_EPS) {
                k.ease = ease;
                k.curve = curve;
            }
        });
    }

    /// Curve of the first keyframe at `lt`, if any.
    pub fn curve_at(&self, lt: f64) -> Option<(Ease, Option<[f32; 4]>)> {
        let mut out = None;
        self.for_each_keys(|_, keys| {
            if out.is_none() {
                out = keys.iter().find(|k| (k.t - lt).abs() < KEY_EPS).map(|k| (k.ease, k.curve));
            }
        });
        out
    }

    /// Shift every keyframe by `dt` seconds (after trimming the clip's head).
    pub fn shift_keys(&mut self, dt: f64) {
        self.for_each_keys_mut(|_, keys| {
            for k in keys.iter_mut() {
                k.t += dt;
            }
        });
    }

    /// Scale keyframe times (after a speed change).
    pub fn scale_key_times(&mut self, k: f64) {
        self.for_each_keys_mut(|_, keys| {
            for key in keys.iter_mut() {
                key.t *= k;
            }
        });
    }

    /// Keep only the keyframes inside `[from, to]` (clip-local), adding
    /// boundary keyframes so the motion is unchanged, and re-base them so
    /// `from` becomes 0. Used when splitting a clip.
    pub fn crop_keys(&mut self, from: f64, to: f64) {
        self.for_each_keys_mut(|_, keys| {
            if keys.is_empty() {
                return;
            }
            let span = to - from;
            if keys.len() == 1 {
                keys[0].t = (keys[0].t - from).clamp(0.0, span.max(0.0));
                return;
            }
            let vf = eval_keys(keys, from, 0.0);
            let vt = eval_keys(keys, to, 0.0);
            let seg = |t: f64| keys.iter().rev().find(|k| k.t <= t).map(|k| (k.ease, k.curve)).unwrap_or((Ease::Linear, None));
            // A boundary needs a key only when it cuts through a segment.
            let cuts = |t: f64| keys.iter().any(|k| k.t < t - KEY_EPS) && keys.iter().any(|k| k.t > t + KEY_EPS);
            let (cut_from, cut_to) = (cuts(from), to.is_finite() && cuts(to));
            let (seg_from, seg_to) = (seg(from), seg(to));
            let mut out: Vec<Keyframe> = keys.iter().filter(|k| k.t >= from - KEY_EPS && k.t <= to + KEY_EPS).copied().collect();
            if cut_from && out.first().map(|k| k.t > from + KEY_EPS).unwrap_or(true) {
                out.insert(0, Keyframe { t: from, v: vf, ease: seg_from.0, curve: seg_from.1 });
            }
            if cut_to && out.last().map(|k| k.t < to - KEY_EPS).unwrap_or(true) {
                out.push(Keyframe { t: to, v: vt, ease: seg_to.0, curve: seg_to.1 });
            }
            if out.is_empty() {
                // Range lies entirely before or after every key: hold that value.
                let v = if keys[0].t >= to { keys[0].v } else { keys[keys.len() - 1].v };
                out.push(Keyframe { t: from, v, ease: Ease::Linear, curve: None });
            }
            for k in &mut out {
                k.t -= from;
            }
            *keys = out;
        });
        self.prune_keys();
    }

    /// Freeze every property at `lt` and drop all keyframes.
    pub fn bake_keys(&mut self, lt: f64) {
        for p in self.animated_props() {
            let v = self.value_at(p, lt);
            self.keys_mut(p).clear();
            self.set_static(p, v);
        }
        self.prune_keys();
    }

    /// Keep effect-intensity keyframes attached to the right effect.
    pub fn remove_effect_at(&mut self, i: usize) {
        if i >= self.effects.len() {
            return;
        }
        self.effects.remove(i);
        self.key_tracks.retain(|k| k.prop != AnimProp::EffectIntensity(i as u8));
        for k in &mut self.key_tracks {
            if let AnimProp::EffectIntensity(j) = k.prop {
                if j as usize > i {
                    k.prop = AnimProp::EffectIntensity(j - 1);
                }
            }
        }
    }

    pub fn swap_effects(&mut self, i: usize, j: usize) {
        if i >= self.effects.len() || j >= self.effects.len() {
            return;
        }
        self.effects.swap(i, j);
        for k in &mut self.key_tracks {
            if k.prop == AnimProp::EffectIntensity(i as u8) {
                k.prop = AnimProp::EffectIntensity(j as u8);
            } else if k.prop == AnimProp::EffectIntensity(j as u8) {
                k.prop = AnimProp::EffectIntensity(i as u8);
            }
        }
    }

    /// The clip with every non-transform keyframed property evaluated at
    /// `lt` into its static field (borrowed when nothing is animated).
    pub fn resolved(&self, lt: f64) -> Cow<'_, Clip> {
        if self.key_tracks.iter().all(|k| k.keys.is_empty()) {
            return Cow::Borrowed(self);
        }
        let mut c = self.clone();
        for k in &self.key_tracks {
            if !k.keys.is_empty() {
                c.set_static(k.prop, eval_keys(&k.keys, lt, 0.0));
            }
        }
        Cow::Owned(c)
    }
}

impl Keyframe {
    pub fn new(t: f64, v: f32) -> Self {
        Self { t, v, ease: Ease::EaseInOut, curve: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Clip {
        Clip::new(1, "c", 0.0, 4.0, ClipContent::Solid { color: [0, 0, 0, 255] })
    }

    #[test]
    fn bezier_matches_endpoints_and_linear() {
        for x in [0.0, 0.25, 0.5, 0.9, 1.0] {
            assert!((cubic_bezier([0.0, 0.0, 1.0, 1.0], x) - x).abs() < 1e-3);
        }
        let ease_in_out = [0.42, 0.0, 0.58, 1.0];
        assert!(cubic_bezier(ease_in_out, 0.25) < 0.25);
        assert!((cubic_bezier(ease_in_out, 0.5) - 0.5).abs() < 1e-3);
        // Overshoot allowed.
        assert!(cubic_bezier([0.3, 1.6, 0.6, 1.0], 0.6) > 1.0);
    }

    #[test]
    fn keyframes_on_any_property() {
        let mut c = clip();
        c.set_key(AnimProp::Brightness, 0.0, -0.5);
        c.set_key(AnimProp::Brightness, 2.0, 0.5);
        c.set_curve_at(0.0, Ease::Linear, None);
        assert!((c.value_at(AnimProp::Brightness, 1.0) - 0.0).abs() < 1e-4);
        assert_eq!(c.resolved(1.5).color.brightness, 0.25);
        // Editing at the playhead adds a key once animated.
        c.set_value_at(AnimProp::Brightness, 3.0, 0.9);
        assert_eq!(c.keys(AnimProp::Brightness).len(), 3);
        // Transform keys go into the transform params.
        c.set_key(AnimProp::Scale, 1.0, 1.5);
        assert_eq!(c.transform.scale.keys.len(), 1);
        assert_eq!(c.key_times(), vec![0.0, 1.0, 2.0, 3.0]);
        assert_eq!(c.next_key_time(1.0), Some(2.0));
        assert_eq!(c.prev_key_time(1.0), Some(0.0));
        // Removing the last key keeps the current value.
        c.remove_key(AnimProp::Scale, 1.0);
        assert_eq!(c.transform.scale.value, 1.5);
        assert!(c.transform.scale.keys.is_empty());
    }

    #[test]
    fn move_delete_and_curves_apply_to_all_props() {
        let mut c = clip();
        for p in [AnimProp::X, AnimProp::Opacity, AnimProp::Volume] {
            c.set_key(p, 1.0, 0.2);
            c.set_key(p, 3.0, 0.8);
        }
        assert_eq!(c.move_keys(1.0, 0.5), 0.5);
        assert!(c.has_key(AnimProp::Volume, 0.5) && c.has_key(AnimProp::X, 0.5));
        c.set_curve_at(0.5, Ease::Bounce, None);
        assert_eq!(c.keys(AnimProp::Opacity)[0].ease, Ease::Bounce);
        c.delete_keys_at(3.0);
        assert_eq!(c.key_times(), vec![0.5]);
    }

    #[test]
    fn crop_keeps_motion() {
        let mut c = clip();
        c.set_key(AnimProp::X, 0.0, 0.0);
        c.set_key(AnimProp::X, 4.0, 1.0);
        c.set_curve_at(0.0, Ease::Linear, None);
        let mut right = c.clone();
        let mut left = c.clone();
        left.crop_keys(0.0, 2.0);
        right.crop_keys(2.0, f64::INFINITY);
        assert!((left.value_at(AnimProp::X, 1.0) - 0.25).abs() < 1e-4);
        assert!((left.value_at(AnimProp::X, 2.0) - 0.5).abs() < 1e-4);
        assert!((right.value_at(AnimProp::X, 0.0) - 0.5).abs() < 1e-4);
        assert!((right.value_at(AnimProp::X, 1.0) - 0.75).abs() < 1e-4);
    }

    #[test]
    fn effect_keys_follow_their_effect() {
        let mut c = clip();
        c.effects = vec![crate::effects::Effect::new(crate::effects::EffectKind::Blur), crate::effects::Effect::new(crate::effects::EffectKind::Glow)];
        c.set_key(AnimProp::EffectIntensity(1), 0.0, 0.1);
        c.swap_effects(0, 1);
        assert!(c.is_prop_animated(AnimProp::EffectIntensity(0)));
        c.remove_effect_at(1);
        assert!(c.is_prop_animated(AnimProp::EffectIntensity(0)));
        c.remove_effect_at(0);
        assert!(c.key_tracks.is_empty());
    }

    #[test]
    fn old_projects_still_load() {
        let json = r#"{"t":1.0,"v":2.0}"#;
        let k: Keyframe = serde_json::from_str(json).unwrap();
        assert_eq!(k.curve, None);
    }
}
