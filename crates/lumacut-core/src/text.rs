//! Text rasterization with ab_glyph: fill, outline (disc dilation), drop
//! shadow, background box and typewriter reveal. Output is straight-alpha RGBA.

use crate::model::{TextAlign, TextContent};
use crate::render::RgbaImage;
use ab_glyph::{point, Font, FontArc, PxScale, ScaleFont};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

const WINDOWS_FONTS: &[(&str, &str)] = &[
    ("Arial", "arial.ttf"),
    ("Arial Bold", "arialbd.ttf"),
    ("Arial Black", "ariblk.ttf"),
    ("Bahnschrift", "bahnschrift.ttf"),
    ("Calibri", "calibri.ttf"),
    ("Calibri Bold", "calibrib.ttf"),
    ("Candara", "Candara.ttf"),
    ("Comic Sans MS", "comic.ttf"),
    ("Comic Sans MS Bold", "comicbd.ttf"),
    ("Consolas", "consola.ttf"),
    ("Courier New", "cour.ttf"),
    ("Gabriola", "Gabriola.ttf"),
    ("Georgia", "georgia.ttf"),
    ("Georgia Bold", "georgiab.ttf"),
    ("Impact", "impact.ttf"),
    ("Ink Free", "Inkfree.ttf"),
    ("Lucida Console", "lucon.ttf"),
    ("Segoe Print", "segoepr.ttf"),
    ("Segoe Script", "segoesc.ttf"),
    ("Segoe UI", "segoeui.ttf"),
    ("Segoe UI Bold", "segoeuib.ttf"),
    ("Segoe UI Black", "seguibl.ttf"),
    ("Tahoma", "tahoma.ttf"),
    ("Times New Roman", "times.ttf"),
    ("Times New Roman Bold", "timesbd.ttf"),
    ("Trebuchet MS", "trebuc.ttf"),
    ("Verdana", "verdana.ttf"),
    ("Verdana Bold", "verdanab.ttf"),
];

/// Lazily-loading font table. Cheap to clone (fonts are shared).
#[derive(Clone, Default)]
pub struct FontRegistry {
    entries: Vec<(String, PathBuf)>,
    cache: HashMap<String, FontArc>,
    fallback: Option<FontArc>,
}

impl FontRegistry {
    /// Discover installed system fonts.
    pub fn system() -> Self {
        let dir = std::env::var_os("WINDIR")
            .map(|w| PathBuf::from(w).join("Fonts"))
            .unwrap_or_else(|| PathBuf::from("C:\\Windows\\Fonts"));
        let mut entries = Vec::new();
        for (name, file) in WINDOWS_FONTS {
            let p = dir.join(file);
            if p.exists() {
                entries.push((name.to_string(), p));
            }
        }
        // Non-Windows fallbacks (useful for development on other OSes).
        for (name, p) in [
            ("DejaVu Sans", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
            ("DejaVu Sans Bold", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
        ] {
            let p = PathBuf::from(p);
            if p.exists() {
                entries.push((name.to_string(), p));
            }
        }
        Self { entries, cache: HashMap::new(), fallback: None }
    }

    /// Font used when the requested family is unavailable.
    pub fn set_fallback(&mut self, bytes: Vec<u8>) {
        self.fallback = FontArc::try_from_vec(bytes).ok();
    }

    pub fn names(&self) -> Vec<String> {
        self.entries.iter().map(|(n, _)| n.clone()).collect()
    }

    pub fn path_of(&self, name: &str) -> Option<&PathBuf> {
        self.entries.iter().find(|(n, _)| n == name).map(|(_, p)| p)
    }

    pub fn get(&mut self, name: &str) -> Option<FontArc> {
        if let Some(f) = self.cache.get(name) {
            return Some(f.clone());
        }
        let loaded = self
            .path_of(name)
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| FontArc::try_from_vec(b).ok());
        match loaded {
            Some(f) => {
                self.cache.insert(name.to_string(), f.clone());
                Some(f)
            }
            None => {
                // Fallback: first available system font, then the embedded one.
                if let Some(first) = self.entries.first().map(|(n, _)| n.clone()) {
                    if first != name {
                        return self.get(&first);
                    }
                }
                self.fallback.clone()
            }
        }
    }
}

#[inline]
fn over(dst: &mut [u8], rgb: [u8; 3], a: f32) {
    if a <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let oa = a + da * (1.0 - a);
    if oa <= 0.0 {
        return;
    }
    for c in 0..3 {
        let v = (rgb[c] as f32 * a + dst[c] as f32 * da * (1.0 - a)) / oa;
        dst[c] = v.clamp(0.0, 255.0) as u8;
    }
    dst[3] = (oa * 255.0).clamp(0.0, 255.0) as u8;
}

fn dilate(cov: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let ri = r.ceil() as i32;
    let mut offs = Vec::new();
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            let d = ((dx * dx + dy * dy) as f32).sqrt();
            let wgt = (r + 0.5 - d).clamp(0.0, 1.0);
            if wgt > 0.0 {
                offs.push((dx, dy, wgt));
            }
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = cov[y * w + x];
            if c <= 0.0 {
                continue;
            }
            for &(dx, dy, wgt) in &offs {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let o = &mut out[ny as usize * w + nx as usize];
                let v = c * wgt;
                if v > *o {
                    *o = v;
                }
            }
        }
    }
    out
}

/// Rasterize text for a canvas of height `canvas_h`. `reveal` (0..1) shows a
/// prefix of the characters while keeping the final layout stable.
pub fn render_text(font: &FontArc, tc: &TextContent, reveal: f32, canvas_h: u32) -> RgbaImage {
    let k = canvas_h as f32 / 1080.0;
    let px = (tc.size * k).max(4.0);
    let sf = font.as_scaled(PxScale::from(px));
    let ascent = sf.ascent();
    let descent = sf.descent();
    let line_h = (ascent - descent + sf.line_gap()) * tc.line_spacing.max(0.5);

    let text = if tc.text.is_empty() { " " } else { tc.text.as_str() };
    let lines: Vec<&str> = text.split('\n').collect();
    let total_chars: usize = lines.iter().map(|l| l.chars().count()).sum();
    let reveal_n = ((reveal.clamp(0.0, 1.0) * total_chars as f32).ceil() as usize).min(total_chars);

    // Measure.
    let widths: Vec<f32> = lines
        .iter()
        .map(|l| {
            let mut w = 0.0;
            let mut prev = None;
            for ch in l.chars() {
                let id = sf.glyph_id(ch);
                if let Some(p) = prev {
                    w += sf.kern(p, id);
                }
                w += sf.h_advance(id);
                prev = Some(id);
            }
            w
        })
        .collect();
    let max_w = widths.iter().cloned().fold(1.0, f32::max);
    let text_h = (ascent - descent) + (lines.len().saturating_sub(1)) as f32 * line_h;

    let outline = tc.outline_width.max(0.0) * k;
    let shadow_off = if tc.shadow { (px * 0.05).max(2.0) } else { 0.0 };
    let bg_pad = if tc.background.is_some() { px * 0.3 } else { 0.0 };
    let pad = (outline + shadow_off + bg_pad + 2.0).ceil();
    let w = (max_w + pad * 2.0).ceil().max(1.0) as usize;
    let h = (text_h + pad * 2.0).ceil().max(1.0) as usize;

    // Coverage.
    let mut cov = vec![0f32; w * h];
    let mut gi = 0usize;
    for (li, line) in lines.iter().enumerate() {
        let lw = widths[li];
        let x0 = pad
            + match tc.align {
                TextAlign::Left => 0.0,
                TextAlign::Center => (max_w - lw) / 2.0,
                TextAlign::Right => max_w - lw,
            };
        let baseline = pad + ascent + li as f32 * line_h;
        let mut x = x0;
        let mut prev = None;
        for ch in line.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            if gi < reveal_n {
                let g = id.with_scale_and_position(PxScale::from(px), point(x, baseline));
                if let Some(og) = font.outline_glyph(g) {
                    let b = og.px_bounds();
                    og.draw(|gx, gy, c| {
                        let xx = b.min.x as i32 + gx as i32;
                        let yy = b.min.y as i32 + gy as i32;
                        if xx >= 0 && yy >= 0 && (xx as usize) < w && (yy as usize) < h {
                            let o = &mut cov[yy as usize * w + xx as usize];
                            *o = o.max(c);
                        }
                    });
                }
            }
            x += sf.h_advance(id);
            prev = Some(id);
            gi += 1;
        }
    }

    let mut img = RgbaImage { w: w as u32, h: h as u32, data: vec![0u8; w * h * 4] };

    if let Some(bg) = tc.background {
        let x0 = (pad - bg_pad).max(0.0) as usize;
        let y0 = (pad - bg_pad).max(0.0) as usize;
        let x1 = ((pad + max_w + bg_pad) as usize).min(w);
        let y1 = ((pad + text_h + bg_pad) as usize).min(h);
        let rad = bg_pad * 0.6;
        for y in y0..y1 {
            for x in x0..x1 {
                // Rounded corners.
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5;
                let cx = fx.clamp(x0 as f32 + rad, x1 as f32 - rad);
                let cy = fy.clamp(y0 as f32 + rad, y1 as f32 - rad);
                let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                let a = (rad - d + 0.5).clamp(0.0, 1.0);
                let i = (y * w + x) * 4;
                over(&mut img.data[i..i + 4], [bg[0], bg[1], bg[2]], a * bg[3] as f32 / 255.0);
            }
        }
    }

    let body = if outline > 0.0 { dilate(&cov, w, h, outline) } else { cov.clone() };

    if tc.shadow {
        let off = shadow_off.round() as usize;
        let sa = tc.shadow_color[3] as f32 / 255.0;
        let sc = [tc.shadow_color[0], tc.shadow_color[1], tc.shadow_color[2]];
        // Soften the shadow a little.
        let soft = dilate(&body, w, h, (px * 0.02).max(1.0));
        for y in off..h {
            for x in off..w {
                let c = soft[(y - off) * w + (x - off)] * 0.85;
                if c > 0.0 {
                    let i = (y * w + x) * 4;
                    over(&mut img.data[i..i + 4], sc, c * sa);
                }
            }
        }
    }

    if outline > 0.0 {
        let oa = tc.outline_color[3] as f32 / 255.0;
        let oc = [tc.outline_color[0], tc.outline_color[1], tc.outline_color[2]];
        for (i, &c) in body.iter().enumerate() {
            if c > 0.0 {
                over(&mut img.data[i * 4..i * 4 + 4], oc, c * oa);
            }
        }
    }

    let fa = tc.color[3] as f32 / 255.0;
    let fc = [tc.color[0], tc.color[1], tc.color[2]];
    for (i, &c) in cov.iter().enumerate() {
        if c > 0.0 {
            over(&mut img.data[i * 4..i * 4 + 4], fc, c * fa);
        }
    }
    img
}

/// Caches rasterized text per clip.
#[derive(Default)]
pub struct TextCache {
    pub fonts: FontRegistry,
    cache: HashMap<u64, (String, Arc<RgbaImage>)>,
}

impl TextCache {
    pub fn new(fonts: FontRegistry) -> Self {
        Self { fonts, cache: HashMap::new() }
    }

    pub fn get(&mut self, clip_id: u64, tc: &TextContent, reveal: f32, canvas_h: u32) -> Option<Arc<RgbaImage>> {
        let total = tc.text.chars().filter(|c| *c != '\n').count().max(1);
        let n = (reveal.clamp(0.0, 1.0) * total as f32).ceil() as usize;
        let key = format!("{tc:?}|{n}|{canvas_h}");
        if let Some((k, img)) = self.cache.get(&clip_id) {
            if *k == key {
                return Some(img.clone());
            }
        }
        let font = self.fonts.get(&tc.font)?;
        let img = Arc::new(render_text(&font, tc, reveal, canvas_h));
        self.cache.insert(clip_id, (key, img.clone()));
        Some(img)
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }
}
