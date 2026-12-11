//! Resolve "what is visible at time t" into a flat list of layers.

use crate::anim::{self, Mask, Mods};
use crate::model::*;

#[derive(Clone, Debug)]
pub enum LayerSource {
    Media { media_id: Id, src_time: f64, speed: f64 },
    Text { content: TextContent, reveal: f32 },
    Solid { color: [u8; 4] },
}

#[derive(Clone, Debug)]
pub struct VisualLayer {
    pub clip_id: Id,
    pub source: LayerSource,
    /// Center offset in canvas fractions.
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub rotation: f32,
    pub opacity: f32,
    pub crop: Crop,
    pub flip_h: bool,
    pub flip_v: bool,
    pub color: ColorAdjust,
    pub filter: FilterPreset,
    pub filter_strength: f32,
    pub chroma: Option<ChromaKey>,
    pub blend: BlendMode,
    pub tint: Option<([u8; 3], f32)>,
    pub mask: Option<Mask>,
}

/// Timeline window in which a clip draws (includes transition pre-roll).
pub fn visible_range(clip: &Clip) -> (f64, f64) {
    let pre = clip.transition_in.map(|t| t.duration).unwrap_or(0.0);
    (clip.start - pre, clip.end())
}

/// Compute the static + animated transform of a clip at timeline time `t`
/// (without transitions / in-out animations).
pub fn base_transform(clip: &Clip, t: f64) -> (f32, f32, f32, f32, f32) {
    let lt = t - clip.start;
    let tr = &clip.transform;
    (
        anim::eval_param(&tr.x, lt),
        anim::eval_param(&tr.y, lt),
        anim::eval_param(&tr.scale, lt),
        anim::eval_param(&tr.rotation, lt),
        anim::eval_param(&tr.opacity, lt),
    )
}

fn clip_mods(clip: &Clip, t: f64) -> Mods {
    let mut m = Mods::default();
    if let Some(a) = clip.anim_in {
        if a.duration > 0.0 && t < clip.start + a.duration {
            let q = ((t - clip.start) / a.duration).clamp(0.0, 1.0) as f32;
            m = m.combine(anim::anim_mods(a.kind, q, false));
        }
    }
    if let Some(a) = clip.anim_out {
        if a.duration > 0.0 && t > clip.end() - a.duration {
            let q = ((clip.end() - t) / a.duration).clamp(0.0, 1.0) as f32;
            m = m.combine(anim::anim_mods(a.kind, q, true));
        }
    }
    if let Some(tr) = clip.transition_in {
        let s = clip.start - tr.duration;
        if t < clip.start && tr.duration > 0.0 {
            let p = ((t - s) / tr.duration).clamp(0.0, 1.0) as f32;
            m = m.combine(anim::transition_in_mods(tr.kind, p));
        }
    }
    m
}

pub fn visual_layers(project: &Project, t: f64) -> Vec<VisualLayer> {
    let mut out = Vec::new();
    for track in project.tracks.iter().filter(|tr| tr.kind == TrackKind::Video && !tr.hidden) {
        for (ci, clip) in track.clips.iter().enumerate() {
            let (vs, ve) = visible_range(clip);
            if t < vs || t >= ve {
                continue;
            }
            let mut mods = clip_mods(clip, t);
            // Outgoing modifiers when the next clip pushes this one away.
            if let Some(next) = track.clips.get(ci + 1) {
                if let Some(tr) = next.transition_in {
                    let s = next.start - tr.duration;
                    if t >= s && t < next.start && (next.start - clip.end()).abs() < 0.05 {
                        let p = ((t - s) / tr.duration.max(1e-6)) as f32;
                        if let Some(om) = anim::transition_out_mods(tr.kind, p) {
                            mods = mods.combine(om);
                        }
                    }
                }
            }
            let source = match &clip.content {
                ClipContent::Media { media_id, .. } => {
                    let Some(m) = project.media(*media_id) else { continue };
                    if !m.has_video {
                        continue;
                    }
                    let src = if m.kind == MediaKind::Image {
                        0.0
                    } else {
                        clip.source_time(t).clamp(0.0, (m.duration - 1.0 / m.fps.max(1.0)).max(0.0))
                    };
                    LayerSource::Media { media_id: *media_id, src_time: src, speed: clip.speed }
                }
                ClipContent::Text(tc) => LayerSource::Text { content: tc.clone(), reveal: mods.text_reveal },
                ClipContent::Solid { color } => LayerSource::Solid { color: *color },
            };
            let (x, y, scale, rotation, opacity) = base_transform(clip, t);
            let opacity = (opacity * mods.opacity).clamp(0.0, 1.0);
            if opacity <= 0.001 {
                continue;
            }
            out.push(VisualLayer {
                clip_id: clip.id,
                source,
                x: x + mods.dx,
                y: y + mods.dy,
                scale: (scale * mods.scale).max(0.0),
                rotation: rotation + mods.rotation,
                opacity,
                crop: clip.crop,
                flip_h: clip.flip_h,
                flip_v: clip.flip_v,
                color: clip.color,
                filter: clip.filter,
                filter_strength: clip.filter_strength,
                chroma: clip.chroma_key,
                blend: clip.blend,
                tint: mods.tint,
                mask: mods.mask,
            });
        }
    }
    out
}

/// A clip that contributes audio.
#[derive(Clone, Debug)]
pub struct AudioSegment {
    pub clip_id: Id,
    pub media_id: Id,
    pub path: String,
    pub start: f64,
    pub end: f64,
    pub in_point: f64,
    pub speed: f64,
    pub volume: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    pub denoise: bool,
}

impl AudioSegment {
    /// Gain at timeline time `t` (fades + volume).
    pub fn gain_at(&self, t: f64) -> f32 {
        let mut g = self.volume;
        if self.fade_in > 0.0 && t < self.start + self.fade_in {
            g *= ((t - self.start) / self.fade_in).clamp(0.0, 1.0) as f32;
        }
        if self.fade_out > 0.0 && t > self.end - self.fade_out {
            g *= ((self.end - t) / self.fade_out).clamp(0.0, 1.0) as f32;
        }
        g
    }
}

pub fn audio_segments(project: &Project) -> Vec<AudioSegment> {
    let mut out = Vec::new();
    for track in &project.tracks {
        if track.muted {
            continue;
        }
        for c in &track.clips {
            if c.freeze || c.volume <= 0.0 {
                continue;
            }
            let ClipContent::Media { media_id, in_point } = &c.content else { continue };
            let Some(m) = project.media(*media_id) else { continue };
            if !m.has_audio {
                continue;
            }
            // Video tracks that are hidden still play audio only if not muted.
            out.push(AudioSegment {
                clip_id: c.id,
                media_id: m.id,
                path: m.path.clone(),
                start: c.start,
                end: c.end(),
                in_point: *in_point,
                speed: c.speed,
                volume: c.volume,
                fade_in: c.audio_fade_in,
                fade_out: c.audio_fade_out,
                denoise: c.denoise,
            });
        }
    }
    out
}
