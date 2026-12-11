//! CPU compositor shared by preview and export.

use crate::anim::Mask;
use crate::color::{apply_chroma_key, ColorPipeline};
use crate::model::*;
use crate::plan::{self, LayerSource, VisualLayer};
use crate::text::{FontRegistry, TextCache};
use rayon::prelude::*;
use std::sync::Arc;

/// Straight-alpha RGBA8 image.
#[derive(Clone, Debug, PartialEq)]
pub struct RgbaImage {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

impl RgbaImage {
    pub fn new(w: u32, h: u32) -> Self {
        Self { w, h, data: vec![0; (w * h * 4) as usize] }
    }
    pub fn filled(w: u32, h: u32, rgba: [u8; 4]) -> Self {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            data.extend_from_slice(&rgba);
        }
        Self { w, h, data }
    }
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }
}

/// Supplies decoded media frames (implemented by `lumacut-media`).
pub trait FrameSource {
    /// Frame of `media` at `src_time` seconds, decoded at roughly `w`x`h`.
    fn frame(&mut self, media: &MediaAsset, clip_id: Id, src_time: f64, speed: f64, w: u32, h: u32)
        -> Option<Arc<RgbaImage>>;
}

/// Largest size with `aspect` fitting inside `cw`x`ch`.
pub fn fit_size(aspect: f32, cw: f32, ch: f32) -> (f32, f32) {
    if cw / ch > aspect {
        (ch * aspect, ch)
    } else {
        (cw, cw / aspect)
    }
}

/// Decode size for a media asset rendered into a `cw`x`ch` canvas (even dims).
pub fn decode_size(media: &MediaAsset, cw: u32, ch: u32) -> (u32, u32) {
    let (w, h) = fit_size(media.aspect(), cw as f32, ch as f32);
    let ev = |v: f32| ((v / 2.0).round() as u32 * 2).max(2);
    (ev(w), ev(h))
}

/// Screen-space quad of a drawn layer (canvas pixels), for UI gizmos.
#[derive(Clone, Copy, Debug)]
pub struct LayerQuad {
    pub clip_id: Id,
    pub corners: [[f32; 2]; 4],
}

pub struct Compositor {
    pub text: TextCache,
}

impl Compositor {
    pub fn new(fonts: FontRegistry) -> Self {
        Self { text: TextCache::new(fonts) }
    }

    /// Render the timeline at `t` into a `w`x`h` opaque image.
    pub fn render(&mut self, project: &Project, t: f64, w: u32, h: u32, src: &mut dyn FrameSource) -> RgbaImage {
        self.render_with_quads(project, t, w, h, src).0
    }

    pub fn render_with_quads(
        &mut self,
        project: &Project,
        t: f64,
        w: u32,
        h: u32,
        src: &mut dyn FrameSource,
    ) -> (RgbaImage, Vec<LayerQuad>) {
        let bg = project.settings.background;
        let mut canvas = RgbaImage::filled(w, h, [bg[0], bg[1], bg[2], 255]);
        let mut quads = Vec::new();
        for layer in plan::visual_layers(project, t) {
            if let Some(q) = self.draw_layer(project, &layer, &mut canvas, src) {
                quads.push(q);
            }
        }
        (canvas, quads)
    }

    fn draw_layer(
        &mut self,
        project: &Project,
        l: &VisualLayer,
        canvas: &mut RgbaImage,
        src: &mut dyn FrameSource,
    ) -> Option<LayerQuad> {
        let (cw, ch) = (canvas.w, canvas.h);
        let (img, base_w, base_h) = match &l.source {
            LayerSource::Media { media_id, src_time, speed } => {
                let m = project.media(*media_id)?;
                let (fw, fh) = fit_size(m.aspect(), cw as f32, ch as f32);
                // Decode a bit larger when zoomed in, for sharper output.
                let q = l.scale.clamp(1.0, 2.0);
                let (dw, dh) = decode_size(m, (cw as f32 * q) as u32, (ch as f32 * q) as u32);
                let img = src.frame(m, l.clip_id, *src_time, *speed, dw, dh)?;
                (img, fw, fh)
            }
            LayerSource::Text { content, reveal } => {
                let img = self.text.get(l.clip_id, content, *reveal, ch)?;
                let (w, h) = (img.w as f32, img.h as f32);
                (img, w, h)
            }
            LayerSource::Solid { color } => (Arc::new(RgbaImage::filled(2, 2, *color)), cw as f32, ch as f32),
        };

        let pipeline = ColorPipeline::new(&l.color, l.filter, l.filter_strength);
        let img = if pipeline.is_some() || l.chroma.is_some() {
            let mut c = (*img).clone();
            if let Some(k) = &l.chroma {
                apply_chroma_key(&mut c, k);
            }
            if let Some(p) = &pipeline {
                p.apply(&mut c);
            }
            Arc::new(c)
        } else {
            img
        };

        let dw = base_w * l.scale;
        let dh = base_h * l.scale;
        if dw < 0.5 || dh < 0.5 {
            return None;
        }
        let cx = cw as f32 / 2.0 + l.x * cw as f32;
        let cy = ch as f32 / 2.0 + l.y * ch as f32;
        let th = l.rotation.to_radians();
        let (sn, cs) = th.sin_cos();

        let corner = |u: f32, v: f32| {
            let lx = (u - 0.5) * dw;
            let ly = (v - 0.5) * dh;
            [cx + lx * cs - ly * sn, cy + lx * sn + ly * cs]
        };
        let quad = LayerQuad { clip_id: l.clip_id, corners: [corner(0., 0.), corner(1., 0.), corner(1., 1.), corner(0., 1.)] };
        let minx = quad.corners.iter().map(|p| p[0]).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
        let maxx = quad.corners.iter().map(|p| p[0]).fold(f32::MIN, f32::max).ceil().min(cw as f32) as i32;
        let miny = quad.corners.iter().map(|p| p[1]).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
        let maxy = quad.corners.iter().map(|p| p[1]).fold(f32::MIN, f32::max).ceil().min(ch as f32) as i32;
        if minx >= maxx || miny >= maxy {
            return Some(quad);
        }

        let iw = img.w as f32;
        let ih = img.h as f32;
        let crop = l.crop;
        let (u0, u1) = (crop.left.clamp(0.0, 0.49), 1.0 - crop.right.clamp(0.0, 0.49));
        let (v0, v1) = (crop.top.clamp(0.0, 0.49), 1.0 - crop.bottom.clamp(0.0, 0.49));
        // Exact 1:1 mapping → nearest sampling (fast and lossless).
        let exact = th.abs() < 1e-4
            && (dw - iw).abs() < 0.01
            && (dh - ih).abs() < 0.01
            && ((cx - dw / 2.0).fract().abs() < 1e-3)
            && ((cy - dh / 2.0).fract().abs() < 1e-3);
        let opacity = l.opacity;
        let tint = l.tint.map(|(c, a)| ([c[0] as f32, c[1] as f32, c[2] as f32], a.clamp(0.0, 1.0)));
        let mask = l.mask;
        let blend = l.blend;
        let flip_h = l.flip_h;
        let flip_v = l.flip_v;
        let half_diag = ((cw as f32 / 2.0).powi(2) + (ch as f32 / 2.0).powi(2)).sqrt();
        let (fcw, fch) = (cw as f32, ch as f32);
        let row_bytes = (cw * 4) as usize;
        let img_ref = &*img;

        canvas.data.par_chunks_mut(row_bytes).enumerate().for_each(|(y, row)| {
            let y = y as i32;
            if y < miny || y >= maxy {
                return;
            }
            let py = y as f32 + 0.5;
            let mask_row = |px: f32| -> f32 {
                match mask {
                    None => 1.0,
                    Some(Mask::RevealRight(p)) => (p * fcw - px + 0.5).clamp(0.0, 1.0),
                    Some(Mask::RevealLeft(p)) => (px - (1.0 - p) * fcw + 0.5).clamp(0.0, 1.0),
                    Some(Mask::RevealDown(p)) => (p * fch - py + 0.5).clamp(0.0, 1.0),
                    Some(Mask::RevealUp(p)) => (py - (1.0 - p) * fch + 0.5).clamp(0.0, 1.0),
                    Some(Mask::Circle(r)) => {
                        let d = ((px - fcw / 2.0).powi(2) + (py - fch / 2.0).powi(2)).sqrt();
                        (r * half_diag - d + 0.5).clamp(0.0, 1.0)
                    }
                }
            };
            for x in minx..maxx {
                let px = x as f32 + 0.5;
                // Inverse rotate into layer space.
                let ddx = px - cx;
                let ddy = py - cy;
                let lx = ddx * cs + ddy * sn;
                let ly = -ddx * sn + ddy * cs;
                let u = lx / dw + 0.5;
                let v = ly / dh + 0.5;
                // Edge coverage (in destination pixels) for anti-aliasing.
                let eu = ((u - u0).min(u1 - u)) * dw + 0.5;
                let ev = ((v - v0).min(v1 - v)) * dh + 0.5;
                let edge = eu.min(ev).clamp(0.0, 1.0);
                if edge <= 0.0 {
                    continue;
                }
                let mcov = mask_row(px);
                if mcov <= 0.0 {
                    continue;
                }
                let su = if flip_h { 1.0 - u } else { u };
                let sv = if flip_v { 1.0 - v } else { v };
                let (sr, sg, sb, sa) = if exact {
                    let ix = ((su * iw) as i32).clamp(0, img_ref.w as i32 - 1) as usize;
                    let iy = ((sv * ih) as i32).clamp(0, img_ref.h as i32 - 1) as usize;
                    let i = (iy * img_ref.w as usize + ix) * 4;
                    let d = &img_ref.data;
                    let a = d[i + 3] as f32 / 255.0;
                    (d[i] as f32 * a, d[i + 1] as f32 * a, d[i + 2] as f32 * a, a)
                } else {
                    sample_bilinear_premul(img_ref, su * iw - 0.5, sv * ih - 0.5)
                };
                let a = sa * opacity * edge * mcov;
                if a <= 0.0005 {
                    continue;
                }
                // Un-premultiply for tint / blend math.
                let inv = if sa > 0.0 { 1.0 / sa } else { 0.0 };
                let (mut r, mut g, mut b) = (sr * inv, sg * inv, sb * inv);
                if let Some((tc, ta)) = tint {
                    r += (tc[0] - r) * ta;
                    g += (tc[1] - g) * ta;
                    b += (tc[2] - b) * ta;
                }
                let o = (x as usize) * 4;
                let d = &mut row[o..o + 4];
                let (dr, dg, db) = (d[0] as f32, d[1] as f32, d[2] as f32);
                let (br, bg, bb) = match blend {
                    BlendMode::Normal => (r, g, b),
                    _ => (blend_ch(blend, dr, r), blend_ch(blend, dg, g), blend_ch(blend, db, b)),
                };
                d[0] = (dr + (br - dr) * a).clamp(0.0, 255.0) as u8;
                d[1] = (dg + (bg - dg) * a).clamp(0.0, 255.0) as u8;
                d[2] = (db + (bb - db) * a).clamp(0.0, 255.0) as u8;
            }
        });
        Some(quad)
    }
}

#[inline]
fn blend_ch(mode: BlendMode, d: f32, s: f32) -> f32 {
    let (d, s) = (d / 255.0, s / 255.0);
    let v = match mode {
        BlendMode::Normal => s,
        BlendMode::Add => (d + s).min(1.0),
        BlendMode::Screen => 1.0 - (1.0 - d) * (1.0 - s),
        BlendMode::Multiply => d * s,
        BlendMode::Overlay => {
            if d < 0.5 {
                2.0 * d * s
            } else {
                1.0 - 2.0 * (1.0 - d) * (1.0 - s)
            }
        }
        BlendMode::Darken => d.min(s),
        BlendMode::Lighten => d.max(s),
    };
    v * 255.0
}

/// Bilinear sample in premultiplied space. Returns (r*a, g*a, b*a, a).
#[inline]
fn sample_bilinear_premul(img: &RgbaImage, x: f32, y: f32) -> (f32, f32, f32, f32) {
    let w = img.w as i32;
    let h = img.h as i32;
    let x0f = x.floor();
    let y0f = y.floor();
    let fx = x - x0f;
    let fy = y - y0f;
    let x0 = (x0f as i32).clamp(0, w - 1);
    let y0 = (y0f as i32).clamp(0, h - 1);
    let x1 = (x0f as i32 + 1).clamp(0, w - 1);
    let y1 = (y0f as i32 + 1).clamp(0, h - 1);
    let d = &img.data;
    let px = |xx: i32, yy: i32| {
        let i = ((yy * w + xx) * 4) as usize;
        let a = d[i + 3] as f32 / 255.0;
        (d[i] as f32 * a, d[i + 1] as f32 * a, d[i + 2] as f32 * a, a)
    };
    let p00 = px(x0, y0);
    let p10 = px(x1, y0);
    let p01 = px(x0, y1);
    let p11 = px(x1, y1);
    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;
    (
        p00.0 * w00 + p10.0 * w10 + p01.0 * w01 + p11.0 * w11,
        p00.1 * w00 + p10.1 * w10 + p01.1 * w01 + p11.1 * w11,
        p00.2 * w00 + p10.2 * w10 + p01.2 * w01 + p11.2 * w11,
        p00.3 * w00 + p10.3 * w10 + p01.3 * w01 + p11.3 * w11,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit;

    struct Solid(RgbaImage);
    impl FrameSource for Solid {
        fn frame(&mut self, _: &MediaAsset, _: Id, _: f64, _: f64, w: u32, h: u32) -> Option<Arc<RgbaImage>> {
            let mut img = self.0.clone();
            if img.w != w || img.h != h {
                img = RgbaImage::filled(w, h, img.pixel(0, 0));
            }
            Some(Arc::new(img))
        }
    }

    fn project() -> (Project, Id) {
        let mut p = Project::new("t", ProjectSettings { width: 64, height: 36, ..Default::default() });
        let id = p.alloc_id();
        p.media.push(MediaAsset {
            id,
            path: "x".into(),
            name: "x".into(),
            kind: MediaKind::Video,
            duration: 10.0,
            width: 64,
            height: 36,
            fps: 30.0,
            has_audio: false,
            has_video: true,
            proxy_path: None,
        });
        (p, id)
    }

    #[test]
    fn renders_full_frame_layer() {
        let (mut p, m) = project();
        edit::append_media(&mut p, m);
        let mut c = Compositor::new(FontRegistry::default());
        let mut src = Solid(RgbaImage::filled(64, 36, [200, 10, 10, 255]));
        let img = c.render(&p, 1.0, 64, 36, &mut src);
        assert_eq!(img.pixel(32, 18), [200, 10, 10, 255]);
        assert_eq!(img.pixel(0, 0), [200, 10, 10, 255]);
    }

    #[test]
    fn opacity_and_background() {
        let (mut p, m) = project();
        let id = edit::append_media(&mut p, m).unwrap();
        p.clip_mut(id).unwrap().transform.opacity.value = 0.5;
        p.settings.background = [0, 0, 0];
        let mut c = Compositor::new(FontRegistry::default());
        let mut src = Solid(RgbaImage::filled(64, 36, [200, 200, 200, 255]));
        let img = c.render(&p, 1.0, 64, 36, &mut src);
        let v = img.pixel(10, 10)[0];
        assert!((99..=101).contains(&v), "{v}");
        // Before / after the clip only background shows.
        let img = c.render(&p, 20.0, 64, 36, &mut src);
        assert_eq!(img.pixel(10, 10), [0, 0, 0, 255]);
    }

    #[test]
    fn dissolve_transition_blends() {
        let (mut p, m) = project();
        let _a = edit::append_media(&mut p, m).unwrap();
        let b = edit::append_media(&mut p, m).unwrap();
        p.clip_mut(b).unwrap().transition_in = Some(Transition { kind: TransitionKind::Dissolve, duration: 1.0 });
        p.clip_mut(b).unwrap().color.brightness = 1.0; // B is brighter than A
        let mut c = Compositor::new(FontRegistry::default());
        let mut src = Solid(RgbaImage::filled(64, 36, [100, 100, 100, 255]));
        let mid = c.render(&p, 9.5, 64, 36, &mut src).pixel(5, 5)[0];
        let before = c.render(&p, 8.0, 64, 36, &mut src).pixel(5, 5)[0];
        let after = c.render(&p, 10.5, 64, 36, &mut src).pixel(5, 5)[0];
        assert!(before < mid && mid < after, "{before} {mid} {after}");
    }
}
