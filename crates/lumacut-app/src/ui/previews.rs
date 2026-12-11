//! Live thumbnails for the library: effects and transitions are rendered with
//! the real compositor on two small procedural scenes (animated while the
//! tile is hovered), text styles with the real text renderer.

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use lumacut_core::effects;
use lumacut_core::presets::TextStyle;
use lumacut_core::text::{render_text, FontRegistry, TextFx};
use lumacut_core::*;
use std::collections::HashMap;
use std::sync::Arc;

const W: u32 = 128;
const H: u32 = 72;
/// Seconds per animation loop of a hovered transition tile.
const TRANSITION_LOOP: f64 = 1.6;

pub struct Previews {
    scene_a: Arc<RgbaImage>,
    scene_b: Arc<RgbaImage>,
    comp: Compositor,
    fonts: FontRegistry,
    effects: HashMap<EffectKind, (TextureHandle, bool)>,
    transitions: HashMap<TransitionKind, (TextureHandle, bool)>,
    text: HashMap<&'static str, TextureHandle>,
    luts: HashMap<LutLook, TextureHandle>,
    elements: HashMap<ElementKind, (TextureHandle, bool)>,
    element_cache: lumacut_core::elements::ElementCache,
}

/// Elements are drawn larger than other tiles so their text stays legible.
const EW: u32 = 256;
const EH: u32 = 144;

struct Scenes<'a>(&'a Arc<RgbaImage>, &'a Arc<RgbaImage>);

impl FrameSource for Scenes<'_> {
    fn frame(&mut self, media: &MediaAsset, _: Id, _: f64, _: f64, _: u32, _: u32) -> Option<Arc<RgbaImage>> {
        Some(if media.id == 1 { self.0.clone() } else { self.1.clone() })
    }
}

impl Previews {
    pub fn new(fonts: FontRegistry) -> Self {
        Self {
            scene_a: Arc::new(sunset_scene()),
            scene_b: Arc::new(ocean_scene()),
            comp: Compositor::new(fonts.clone()),
            fonts,
            effects: HashMap::new(),
            transitions: HashMap::new(),
            text: HashMap::new(),
            luts: HashMap::new(),
            elements: HashMap::new(),
            element_cache: Default::default(),
        }
    }

    /// Thumbnail for an effect. `animate` re-renders at the current time.
    pub fn effect(&mut self, ctx: &Context, kind: EffectKind, animate: bool) -> &TextureHandle {
        let fresh = !self.effects.contains_key(&kind);
        let was_animating = self.effects.get(&kind).map(|e| e.1).unwrap_or(false);
        if fresh || animate || was_animating {
            let t = if animate { ctx.input(|i| i.time) } else { 0.6 };
            let mut img = (*self.scene_a).clone();
            let e = Effect { kind, intensity: kind.default_intensity().max(0.7), speed: 1.0, enabled: true };
            if kind.is_motion() {
                // Exaggerate camera motion so it reads at thumbnail size.
                let (dx, dy, s, r) = effects::motion(&e, t);
                effects::warp_affine(&mut img, dx * 2.0, dy * 2.0, s, r * 2.0);
            } else {
                effects::apply(&mut img, &e, t);
            }
            let image = to_color_image(&img);
            match self.effects.get_mut(&kind) {
                Some((tex, anim)) => {
                    tex.set(image, TextureOptions::LINEAR);
                    *anim = animate;
                }
                None => {
                    let tex = ctx.load_texture(format!("fx-{kind:?}"), image, TextureOptions::LINEAR);
                    self.effects.insert(kind, (tex, animate));
                }
            }
        }
        &self.effects[&kind].0
    }

    /// Thumbnail for a transition (mid-point, or animated when hovered).
    pub fn transition(&mut self, ctx: &Context, kind: TransitionKind, animate: bool) -> &TextureHandle {
        let fresh = !self.transitions.contains_key(&kind);
        let was_animating = self.transitions.get(&kind).map(|e| e.1).unwrap_or(false);
        if fresh || animate || was_animating {
            let p = if animate {
                // Hold on each side a little so the motion reads clearly.
                let ph = (ctx.input(|i| i.time) / TRANSITION_LOOP).fract();
                ((ph - 0.15) / 0.7).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let img = self.render_transition(kind, p);
            let image = to_color_image(&img);
            match self.transitions.get_mut(&kind) {
                Some((tex, anim)) => {
                    tex.set(image, TextureOptions::LINEAR);
                    *anim = animate;
                }
                None => {
                    let tex = ctx.load_texture(format!("tr-{kind:?}"), image, TextureOptions::LINEAR);
                    self.transitions.insert(kind, (tex, animate));
                }
            }
        }
        &self.transitions[&kind].0
    }

    fn render_transition(&mut self, kind: TransitionKind, p: f64) -> RgbaImage {
        let mut proj = Project::new("preview", ProjectSettings { width: W, height: H, ..Default::default() });
        for id in [1u64, 2] {
            proj.media.push(MediaAsset {
                id,
                path: String::new(),
                name: String::new(),
                kind: MediaKind::Image,
                duration: 10.0,
                width: W,
                height: H,
                fps: 30.0,
                has_audio: false,
                has_video: true,
                proxy_path: None,
            });
        }
        proj.next_id = 10;
        let track = &mut proj.tracks[0];
        let a = Clip::new(3, "a", 0.0, 2.0, ClipContent::Media { media_id: 1, in_point: 0.0 });
        let mut b = Clip::new(4, "b", 2.0, 2.0, ClipContent::Media { media_id: 2, in_point: 0.0 });
        b.transition_in = Some(Transition { kind, duration: 1.0 });
        track.clips = vec![a, b];
        let t = 1.0 + p.clamp(0.0, 0.999);
        let (sa, sb) = (self.scene_a.clone(), self.scene_b.clone());
        self.comp.render(&proj, t, W, H, &mut Scenes(&sa, &sb))
    }

    /// The sunset scene graded with a built-in LUT.
    pub fn lut(&mut self, ctx: &Context, look: LutLook) -> &TextureHandle {
        if !self.luts.contains_key(&look) {
            let mut img = (*self.scene_a).clone();
            lumacut_core::lut::builtin(look).apply(&mut img, 1.0);
            let tex = ctx.load_texture(format!("lut-{look:?}"), to_color_image(&img), TextureOptions::LINEAR);
            self.luts.insert(look, tex);
        }
        &self.luts[&look]
    }

    /// An element over a dimmed scene (animated while hovered).
    pub fn element(&mut self, ctx: &Context, kind: ElementKind, animate: bool) -> &TextureHandle {
        let fresh = !self.elements.contains_key(&kind);
        let was_animating = self.elements.get(&kind).map(|e| e.1).unwrap_or(false);
        if fresh || animate || was_animating {
            let dur = 4.0;
            // Still: a moment where entrances have finished.
            let t = if animate { (ctx.input(|i| i.time) % dur).min(dur - 0.5) } else { 2.4 };
            let e = ElementContent::new(kind);
            // Render large, then crop to the drawn area so small overlays read at tile size.
            let big = lumacut_core::elements::render(&e, t, dur, EW * 2, EH * 2, &mut self.fonts, &mut self.element_cache);
            let el = if kind.is_background() { downscale(&big, 0, 0, big.w, big.h, EW, EH) } else { crop_to_content(&big, EW, EH) };
            // Plain dark backdrop so the element itself reads clearly.
            let mut img = RgbaImage::new(EW, EH);
            for (k, p) in img.data.chunks_mut(4).enumerate() {
                let fy = (k as u32 / EW) as f32 / EH as f32;
                let v = (52.0 - 22.0 * fy) as u8;
                p.copy_from_slice(&[v, v.saturating_add(4), v.saturating_add(12), 255]);
            }
            for (d, s) in img.data.chunks_mut(4).zip(el.data.chunks(4)) {
                let a = s[3] as f32 / 255.0;
                for c in 0..3 {
                    d[c] = (s[c] as f32 * a + d[c] as f32 * (1.0 - a)) as u8;
                }
            }
            let image = to_color_image(&img);
            match self.elements.get_mut(&kind) {
                Some((tex, anim)) => {
                    tex.set(image, TextureOptions::LINEAR);
                    *anim = animate;
                }
                None => {
                    let tex = ctx.load_texture(format!("el-{kind:?}"), image, TextureOptions::LINEAR);
                    self.elements.insert(kind, (tex, animate));
                }
            }
        }
        &self.elements[&kind].0
    }

    /// Thumbnail of a text style, rendered with its real font and styling.
    pub fn text_style(&mut self, ctx: &Context, style: &TextStyle) -> &TextureHandle {
        if !self.text.contains_key(style.id) {
            let mut tc = style.content.clone();
            // First line, short, sized so the tile reads well.
            tc.text = tc.text.lines().next().unwrap_or("Aa").chars().take(14).collect();
            let target_px = 30.0;
            let canvas_h = ((1080.0 * target_px / tc.size.max(1.0)) as u32).clamp(60, 2000);
            let img = match self.fonts.get(&tc.font) {
                Some(font) => render_text(&font, &tc, &TextFx::STATIC, canvas_h),
                None => RgbaImage::new(2, 2),
            };
            let tex = ctx.load_texture(format!("txt-{}", style.id), to_color_image(&img), TextureOptions::LINEAR);
            self.text.insert(style.id, tex);
        }
        &self.text[style.id]
    }
}

/// Crop `img` to its non-transparent area (16:9, with margin, at least half
/// the frame so animation has room) and scale to `w`x`h`.
fn crop_to_content(img: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let (mut x0, mut y0, mut x1, mut y1) = (img.w, img.h, 0, 0);
    for y in 0..img.h {
        for x in 0..img.w {
            if img.data[((y * img.w + x) * 4 + 3) as usize] > 8 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return downscale(img, 0, 0, img.w, img.h, w, h);
    }
    let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
    let aspect = img.w as f32 / img.h as f32;
    let mut cw = ((x1 - x0) as f32 * 1.25).max((y1 - y0) as f32 * 1.25 * aspect).max(img.w as f32 * 0.5);
    cw = cw.min(img.w as f32);
    let ch = cw / aspect;
    let sx = (cx - cw / 2.0).clamp(0.0, img.w as f32 - cw) as u32;
    let sy = (cy - ch / 2.0).clamp(0.0, img.h as f32 - ch) as u32;
    downscale(img, sx, sy, cw as u32, ch as u32, w, h)
}

/// Box-filtered resample of a sub-rectangle.
fn downscale(img: &RgbaImage, sx: u32, sy: u32, sw: u32, sh: u32, w: u32, h: u32) -> RgbaImage {
    let mut out = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (ax, bx) = (sx + x * sw / w, (sx + (x + 1) * sw / w).max(sx + x * sw / w + 1).min(img.w));
            let (ay, by) = (sy + y * sh / h, (sy + (y + 1) * sh / h).max(sy + y * sh / h + 1).min(img.h));
            let mut acc = [0f32; 4];
            let mut n = 0.0f32;
            for yy in ay..by {
                for xx in ax..bx {
                    let i = ((yy * img.w + xx) * 4) as usize;
                    let a = img.data[i + 3] as f32;
                    for c in 0..3 {
                        acc[c] += img.data[i + c] as f32 * a;
                    }
                    acc[3] += a;
                    n += 1.0;
                }
            }
            let o = ((y * w + x) * 4) as usize;
            if acc[3] > 0.0 {
                for c in 0..3 {
                    out.data[o + c] = (acc[c] / acc[3]) as u8;
                }
            }
            out.data[o + 3] = (acc[3] / n.max(1.0)) as u8;
        }
    }
    out
}

fn to_color_image(img: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.w as usize, img.h as usize], &img.data)
}

/// Warm sunset: sky gradient, sun, mountains and a lake.
fn sunset_scene() -> RgbaImage {
    let mut img = RgbaImage::new(W, H);
    for y in 0..H {
        for x in 0..W {
            let (fx, fy) = (x as f32 / W as f32, y as f32 / H as f32);
            let mut c = if fy < 0.62 {
                let g = fy / 0.62;
                [255.0 - 60.0 * g, 150.0 - 60.0 * g, 90.0 + 70.0 * g]
            } else {
                let g = (fy - 0.62) / 0.38;
                [70.0 - 30.0 * g, 60.0 - 20.0 * g, 120.0 - 40.0 * g]
            };
            // Sun with soft glow.
            let d = ((fx - 0.68) * 1.78).hypot(fy - 0.42);
            if d < 0.13 {
                c = [255.0, 236.0, 150.0];
            } else if d < 0.3 {
                let a = (0.3 - d) / 0.17 * 0.5;
                c = [c[0] + (255.0 - c[0]) * a, c[1] + (210.0 - c[1]) * a, c[2] + (140.0 - c[2]) * a];
            }
            // Mountains.
            let ridge = 0.55 - 0.13 * (fx * 7.0).sin().abs() - 0.06 * (fx * 17.0 + 1.0).sin();
            if fy > ridge && fy < 0.62 {
                c = [60.0, 35.0, 70.0];
            }
            // Sun reflection on the water.
            if fy > 0.62 && (fx - 0.68).abs() < 0.08 * (1.0 - (fy - 0.62) * 1.5) && ((fy * 60.0) as i32) % 2 == 0 {
                c = [255.0, 200.0, 130.0];
            }
            let i = ((y * W + x) * 4) as usize;
            img.data[i..i + 4].copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    img
}

/// Cool ocean: teal gradient with waves and bubbles.
fn ocean_scene() -> RgbaImage {
    let mut img = RgbaImage::new(W, H);
    for y in 0..H {
        for x in 0..W {
            let (fx, fy) = (x as f32 / W as f32, y as f32 / H as f32);
            let wave = 0.5 + 0.06 * (fx * 12.0).sin();
            let mut c = if fy < wave { [40.0 + 80.0 * fy, 180.0 + 40.0 * fy, 230.0] } else { [10.0, 90.0 - 40.0 * fy, 140.0 - 40.0 * fy] };
            for (bx, by, r) in [(0.2, 0.7, 0.05), (0.32, 0.82, 0.03), (0.8, 0.75, 0.06), (0.7, 0.25, 0.08)] {
                let d = ((fx - bx) * 1.78).hypot(fy - by);
                if d < r && d > r * 0.7 {
                    c = [230.0, 250.0, 255.0];
                }
            }
            let i = ((y * W + x) * 4) as usize;
            img.data[i..i + 4].copy_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    img
}
