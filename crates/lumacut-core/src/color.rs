//! Color grading: per-channel tone LUTs + a 3x4 color matrix, filter presets
//! and chroma keying. Built once per layer per frame (cheap) and applied in a
//! single parallel pass over the source pixels.

use crate::model::{ChromaKey, ColorAdjust, FilterPreset};
use crate::render::RgbaImage;
use rayon::prelude::*;

/// Extra, filter-only parameters on top of [`ColorAdjust`].
#[derive(Clone, Copy, Default)]
struct Extras {
    sepia: f32,
    lift: f32,
    split_tone: f32,
    invert: bool,
}

fn preset(f: FilterPreset) -> (ColorAdjust, Extras) {
    let mut a = ColorAdjust::default();
    let mut e = Extras::default();
    match f {
        FilterPreset::None => {}
        FilterPreset::BlackWhite => {
            a.saturation = -1.0;
            a.contrast = 0.1;
        }
        FilterPreset::Sepia => {
            e.sepia = 1.0;
        }
        FilterPreset::Vintage => {
            e.sepia = 0.35;
            a.contrast = -0.1;
            e.lift = 0.08;
            a.vignette = 0.35;
        }
        FilterPreset::Warm => {
            a.temperature = 0.35;
            a.saturation = 0.1;
        }
        FilterPreset::Cool => {
            a.temperature = -0.35;
        }
        FilterPreset::Vivid => {
            a.saturation = 0.45;
            a.contrast = 0.15;
        }
        FilterPreset::Cinematic => {
            a.contrast = 0.2;
            a.saturation = -0.15;
            e.split_tone = 0.5;
            a.vignette = 0.25;
        }
        FilterPreset::Fade => {
            e.lift = 0.15;
            a.contrast = -0.2;
            a.saturation = -0.2;
        }
        FilterPreset::Noir => {
            a.saturation = -1.0;
            a.contrast = 0.45;
            a.vignette = 0.45;
        }
        FilterPreset::Teal => {
            e.split_tone = 1.0;
            a.saturation = 0.15;
        }
        FilterPreset::Invert => {
            e.invert = true;
        }
    }
    (a, e)
}

pub struct ColorPipeline {
    lut: [[u8; 256]; 3],
    /// Row-major 3x3 matrix + offset column (0..255 space).
    m: [[f32; 4]; 3],
    matrix_identity: bool,
    vignette: f32,
}

impl ColorPipeline {
    /// Returns `None` when the combination is a no-op.
    pub fn new(user: &ColorAdjust, filter: FilterPreset, strength: f32) -> Option<Self> {
        let (fa, fe) = preset(filter);
        let s = strength.clamp(0.0, 1.0);
        let a = ColorAdjust {
            brightness: user.brightness + fa.brightness * s,
            contrast: user.contrast + fa.contrast * s,
            saturation: user.saturation + fa.saturation * s,
            exposure: user.exposure + fa.exposure * s,
            temperature: user.temperature + fa.temperature * s,
            tint: user.tint + fa.tint * s,
            highlights: user.highlights + fa.highlights * s,
            shadows: user.shadows + fa.shadows * s,
            vignette: user.vignette + fa.vignette * s,
        };
        let e = Extras { sepia: fe.sepia * s, lift: fe.lift * s, split_tone: fe.split_tone * s, invert: fe.invert && s > 0.5 };
        if a.is_neutral() && e.sepia == 0.0 && e.lift == 0.0 && e.split_tone == 0.0 && !e.invert {
            return None;
        }

        let exp = 2f32.powf(a.exposure * 2.0);
        let gains = [1.0 + 0.2 * a.temperature, 1.0 - 0.15 * a.tint, 1.0 - 0.2 * a.temperature];
        let mut lut = [[0u8; 256]; 3];
        for (c, table) in lut.iter_mut().enumerate() {
            for (x, out) in table.iter_mut().enumerate() {
                let mut v = x as f32 / 255.0;
                v *= exp * gains[c];
                v += a.brightness * 0.3;
                v = (v - 0.5) * (1.0 + a.contrast) + 0.5;
                if v > 0.5 {
                    let k = (v - 0.5) * 2.0;
                    v += a.highlights * 0.25 * k * k;
                } else {
                    let k = (0.5 - v) * 2.0;
                    v += a.shadows * 0.25 * k * k;
                }
                if e.split_tone > 0.0 {
                    // Teal shadows, orange highlights.
                    let sh = (1.0 - v).clamp(0.0, 1.0).powi(2);
                    let hi = v.clamp(0.0, 1.0).powi(2);
                    let d = match c {
                        0 => -0.06 * sh + 0.08 * hi,
                        1 => 0.02 * sh + 0.02 * hi,
                        _ => 0.08 * sh - 0.08 * hi,
                    };
                    v += d * e.split_tone;
                }
                v = e.lift + v * (1.0 - e.lift);
                *out = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }

        // Saturation matrix (Rec.709 luma).
        let (lr, lg, lb) = (0.2126f32, 0.7152f32, 0.0722f32);
        let sat = (1.0 + a.saturation).max(0.0);
        let sm = [
            [lr * (1.0 - sat) + sat, lg * (1.0 - sat), lb * (1.0 - sat)],
            [lr * (1.0 - sat), lg * (1.0 - sat) + sat, lb * (1.0 - sat)],
            [lr * (1.0 - sat), lg * (1.0 - sat), lb * (1.0 - sat) + sat],
        ];
        let sepia = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut se = [[0.0f32; 3]; 3];
        for r in 0..3 {
            for c in 0..3 {
                se[r][c] = id[r][c] * (1.0 - e.sepia) + sepia[r][c] * e.sepia;
            }
        }
        // m = se * sm
        let mut m3 = [[0.0f32; 3]; 3];
        for r in 0..3 {
            for c in 0..3 {
                m3[r][c] = (0..3).map(|k| se[r][k] * sm[k][c]).sum();
            }
        }
        let mut m = [[0.0f32; 4]; 3];
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] = if e.invert { -m3[r][c] } else { m3[r][c] };
            }
            m[r][3] = if e.invert { 255.0 } else { 0.0 };
        }
        let matrix_identity = !e.invert && (0..3).all(|r| (0..3).all(|c| (m[r][c] - id[r][c]).abs() < 1e-4));
        Some(Self { lut, m, matrix_identity, vignette: a.vignette.clamp(-1.0, 1.0) })
    }

    pub fn apply(&self, img: &mut RgbaImage) {
        let w = img.w as usize;
        let h = img.h as usize;
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let inv_r = 1.0 / (cx * cx + cy * cy).sqrt().max(1.0);
        img.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            let dy = (y as f32 - cy) * inv_r;
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let mut r = self.lut[0][px[0] as usize] as f32;
                let mut g = self.lut[1][px[1] as usize] as f32;
                let mut b = self.lut[2][px[2] as usize] as f32;
                if !self.matrix_identity {
                    let m = &self.m;
                    let nr = m[0][0] * r + m[0][1] * g + m[0][2] * b + m[0][3];
                    let ng = m[1][0] * r + m[1][1] * g + m[1][2] * b + m[1][3];
                    let nb = m[2][0] * r + m[2][1] * g + m[2][2] * b + m[2][3];
                    r = nr;
                    g = ng;
                    b = nb;
                }
                if self.vignette != 0.0 {
                    let dx = (x as f32 - cx) * inv_r;
                    let d2 = dx * dx + dy * dy; // 0 center .. 1 corner
                    let f = 1.0 - self.vignette * smoothstep(0.25, 1.0, d2);
                    r *= f;
                    g *= f;
                    b *= f;
                }
                px[0] = r.clamp(0.0, 255.0) as u8;
                px[1] = g.clamp(0.0, 255.0) as u8;
                px[2] = b.clamp(0.0, 255.0) as u8;
            }
        });
    }
}

#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn chroma_of(r: f32, g: f32, b: f32) -> (f32, f32) {
    // BT.601 CbCr in 0..1 units centred on 0.
    let cb = -0.168_736 * r - 0.331_264 * g + 0.5 * b;
    let cr = 0.5 * r - 0.418_688 * g - 0.081_312 * b;
    (cb, cr)
}

/// Remove a key color, writing into the alpha channel.
pub fn apply_chroma_key(img: &mut RgbaImage, key: &ChromaKey) {
    let (kcb, kcr) = chroma_of(key.color[0] as f32 / 255.0, key.color[1] as f32 / 255.0, key.color[2] as f32 / 255.0);
    let sim = key.similarity.clamp(0.0, 1.0) * 0.6;
    let smooth = key.smoothness.clamp(0.0, 1.0) * 0.4 + 0.001;
    let spill = key.spill.clamp(0.0, 1.0);
    let w = img.w as usize;
    img.data.par_chunks_mut(w * 4).for_each(|row| {
        for px in row.as_chunks_mut::<4>().0 {
            let (r, g, b) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
            let (cb, cr) = chroma_of(r, g, b);
            let d = ((cb - kcb).powi(2) + (cr - kcr).powi(2)).sqrt();
            let a = smoothstep(sim, sim + smooth, d);
            px[3] = (px[3] as f32 * a) as u8;
            if spill > 0.0 && a > 0.0 {
                let amt = spill * (1.0 - smoothstep(sim, sim + smooth + 0.15, d));
                let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                px[0] = ((r + (l - r) * amt) * 255.0) as u8;
                px[1] = ((g + (l - g) * amt) * 255.0) as u8;
                px[2] = ((b + (l - b) * amt) * 255.0) as u8;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_is_none() {
        assert!(ColorPipeline::new(&ColorAdjust::default(), FilterPreset::None, 1.0).is_none());
    }

    #[test]
    fn black_white_desaturates() {
        let p = ColorPipeline::new(&ColorAdjust::default(), FilterPreset::BlackWhite, 1.0).unwrap();
        let mut img = RgbaImage { w: 1, h: 1, data: vec![255, 0, 0, 255] };
        p.apply(&mut img);
        assert!((img.data[0] as i32 - img.data[1] as i32).abs() <= 1);
        assert!((img.data[1] as i32 - img.data[2] as i32).abs() <= 1);
    }

    #[test]
    fn chroma_removes_green() {
        let mut img = RgbaImage { w: 2, h: 1, data: vec![0, 255, 0, 255, 255, 0, 0, 255] };
        apply_chroma_key(&mut img, &ChromaKey::default());
        assert_eq!(img.data[3], 0);
        assert_eq!(img.data[7], 255);
    }
}
