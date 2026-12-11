//! Additional effects (colour, shadow & glow, distortions, weather, test
//! pattern) and the geometric warps used by 3D / organic transitions.
//!
//! Same rules as `effects`: sizes are fractions of the image height, noise is
//! hashed from frame numbers (deterministic), work is parallelised with rayon.

use crate::anim::Warp;
use crate::effects::{blur, clamp8, for_each_px, frame, hash3, luma, rnd, sample, EffectKind};
use crate::render::RgbaImage;
use rayon::prelude::*;
use std::f32::consts::TAU;

pub(crate) fn apply(img: &mut RgbaImage, k: EffectKind, i: f32, ts: f64) {
    match k {
        EffectKind::Invert => invert(img, i),
        EffectKind::ThermalVision => thermal(img, i),
        EffectKind::GradientTint => gradient_tint(img, i),
        EffectKind::ZoomBlur => zoom_blur(img, i),
        EffectKind::TiltShift => tilt_shift(img, i),
        EffectKind::DropShadow => drop_shadow(img, i),
        EffectKind::LongShadow => long_shadow(img, i),
        EffectKind::Glow => glow(img, i),
        EffectKind::Outline => outline(img, i),
        EffectKind::Shine => shine(img, i, ts),
        EffectKind::Wave => wave(img, i, ts),
        EffectKind::Twirl => twirl(img, i),
        EffectKind::Magnify => magnify(img, i),
        EffectKind::Tile => tile(img, i),
        EffectKind::Emboss => emboss(img, i),
        EffectKind::Paper => paper(img, i),
        EffectKind::Scanlines => scanlines(img, i),
        EffectKind::TvSignalOff => tv_signal_off(img, i, ts),
        EffectKind::Rain => rain(img, i, ts),
        EffectKind::Lightning => lightning(img, i, ts),
        EffectKind::Starburst => starburst(img, i, ts),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Smooth value noise in 0..1 (lattice spacing 1).
pub(crate) fn vnoise(x: f32, y: f32, seed: u32) -> f32 {
    let (xf, yf) = (x.floor(), y.floor());
    let (xi, yi) = (xf as i32, yf as i32);
    let (fx, fy) = (x - xf, y - yf);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let v = |a: i32, b: i32| hash3(a as u32, b as u32, seed) as f32 / u32::MAX as f32;
    let top = mix(v(xi, yi), v(xi + 1, yi), sx);
    let bot = mix(v(xi, yi + 1), v(xi + 1, yi + 1), sx);
    mix(top, bot, sy)
}

/// Three-octave fractal noise in 0..1.
pub(crate) fn fbm(x: f32, y: f32, seed: u32) -> f32 {
    (vnoise(x, y, seed) * 0.57 + vnoise(x * 2.1, y * 2.1, seed + 1) * 0.29 + vnoise(x * 4.3, y * 4.3, seed + 2) * 0.14).clamp(0.0, 1.0)
}

/// Bilinear sample with transparent outside the image.
fn sample_clear(img: &RgbaImage, x: f32, y: f32) -> [u8; 4] {
    let (w, h) = (img.w as f32, img.h as f32);
    if x < -0.5 || y < -0.5 || x > w - 0.5 || y > h - 0.5 {
        return [0, 0, 0, 0];
    }
    sample(img, x, y)
}

/// Rebuild `img` by sampling the original at `f(x, y)` (pixel centres);
/// `None` leaves the pixel transparent.
fn resample(img: &mut RgbaImage, clear: bool, f: impl Fn(f32, f32) -> Option<(f32, f32)> + Sync) {
    let src = img.clone();
    let w = img.w as usize;
    img.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        let py = y as f32 + 0.5;
        for x in 0..w {
            let px = x as f32 + 0.5;
            let s = match f(px, py) {
                Some((sx, sy)) => {
                    if clear {
                        sample_clear(&src, sx - 0.5, sy - 0.5)
                    } else {
                        sample(&src, sx - 0.5, sy - 0.5)
                    }
                }
                None => [0, 0, 0, 0],
            };
            row[x * 4..x * 4 + 4].copy_from_slice(&s);
        }
    });
}

/// Source-over: `top` over `bottom` (straight alpha), in place in `top`.
fn over(top: &mut [u8], bottom: [f32; 4]) {
    let ta = top[3] as f32 / 255.0;
    let ba = bottom[3];
    let oa = ta + ba * (1.0 - ta);
    if oa <= 1e-5 {
        top.copy_from_slice(&[0, 0, 0, 0]);
        return;
    }
    for c in 0..3 {
        let v = (top[c] as f32 * ta + bottom[c] * ba * (1.0 - ta)) / oa;
        top[c] = clamp8(v);
    }
    top[3] = clamp8(oa * 255.0);
}

fn alpha_of(img: &RgbaImage) -> Vec<u8> {
    img.data.chunks(4).map(|p| p[3]).collect()
}

/// Max-filter (dilate) an alpha map with a square of radius r (two passes).
fn dilate(a: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    let mut tmp = vec![0u8; a.len()];
    tmp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let src = &a[y * w..(y + 1) * w];
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(r), (x + r).min(w - 1));
            row[x] = *src[x0..=x1].iter().max().unwrap_or(&0);
        }
    });
    let mut out = vec![0u8; a.len()];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let (y0, y1) = (y.saturating_sub(r), (y + r).min(h - 1));
        for x in 0..w {
            let mut m = 0;
            for yy in y0..=y1 {
                m = m.max(tmp[yy * w + x]);
            }
            row[x] = m;
        }
    });
    out
}

// ---------------------------------------------------------------------------
// Colour
// ---------------------------------------------------------------------------

fn invert(img: &mut RgbaImage, i: f32) {
    for_each_px(img, |_, _, p| {
        for c in 0..3 {
            p[c] = clamp8(mix(p[c] as f32, 255.0 - p[c] as f32, i));
        }
    });
}

fn thermal(img: &mut RgbaImage, i: f32) {
    const STOPS: [[f32; 3]; 6] = [[0.0, 0.0, 40.0], [70.0, 0.0, 140.0], [210.0, 0.0, 110.0], [255.0, 90.0, 0.0], [255.0, 215.0, 0.0], [255.0, 255.0, 235.0]];
    for_each_px(img, |_, _, p| {
        let l = (luma(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0).clamp(0.0, 1.0) * 5.0;
        let k = (l.floor() as usize).min(4);
        let f = l - k as f32;
        for c in 0..3 {
            let v = mix(STOPS[k][c], STOPS[k + 1][c], f);
            p[c] = clamp8(mix(p[c] as f32, v, i));
        }
    });
}

fn gradient_tint(img: &mut RgbaImage, i: f32) {
    let h = img.h as f32;
    let (top, bottom) = ([255.0, 70.0, 170.0], [255.0, 175.0, 60.0]);
    for_each_px(img, |_, y, p| {
        let t = y as f32 / h;
        for c in 0..3 {
            let a = p[c] as f32 / 255.0;
            let b = mix(top[c], bottom[c], t) / 255.0;
            // Soft light.
            let s = (1.0 - 2.0 * b) * a * a + 2.0 * b * a;
            p[c] = clamp8(mix(a, s, i) * 255.0);
        }
    });
}

// ---------------------------------------------------------------------------
// Blur
// ---------------------------------------------------------------------------

fn zoom_blur(img: &mut RgbaImage, i: f32) {
    const N: usize = 14;
    let src = img.clone();
    let (cx, cy) = (img.w as f32 / 2.0, img.h as f32 / 2.0);
    let w = img.w as usize;
    let reach = 0.22 * i;
    img.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        let py = y as f32 + 0.5;
        for x in 0..w {
            let px = x as f32 + 0.5;
            let mut acc = [0f32; 4];
            for k in 0..N {
                let s = 1.0 - reach * k as f32 / (N - 1) as f32;
                let q = sample(&src, cx + (px - cx) * s - 0.5, cy + (py - cy) * s - 0.5);
                let a = q[3] as f32;
                for c in 0..3 {
                    acc[c] += q[c] as f32 * a;
                }
                acc[3] += a;
            }
            let o = &mut row[x * 4..x * 4 + 4];
            if acc[3] > 0.0 {
                for c in 0..3 {
                    o[c] = clamp8(acc[c] / acc[3]);
                }
            }
            o[3] = clamp8(acc[3] / N as f32);
        }
    });
}

fn tilt_shift(img: &mut RgbaImage, i: f32) {
    let h = img.h as f32;
    let mut soft = img.clone();
    blur(&mut soft, (i * h * 0.022).max(1.0), true, true);
    let w = img.w as usize;
    img.data.par_chunks_mut(w * 4).zip(soft.data.par_chunks(w * 4)).enumerate().for_each(|(y, (row, srow))| {
        let m = smoothstep(0.1, 0.36, (y as f32 / h - 0.5).abs());
        for x in 0..w {
            let o = &mut row[x * 4..x * 4 + 4];
            let l = luma(o[0] as f32, o[1] as f32, o[2] as f32);
            for c in 0..4 {
                let mut v = mix(o[c] as f32, srow[x * 4 + c] as f32, m);
                if c < 3 {
                    v = l + (v - l) * (1.0 + 0.25 * i); // toy-like saturation
                }
                o[c] = clamp8(v);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Shadow & glow (most visible on layers with transparency: text, stickers)
// ---------------------------------------------------------------------------

fn drop_shadow(img: &mut RgbaImage, i: f32) {
    let h = img.h as f32;
    let (w, hh) = (img.w as usize, img.h as usize);
    let mut sh = RgbaImage::new(img.w, img.h);
    for (d, s) in sh.data.chunks_mut(4).zip(img.data.chunks(4)) {
        d[3] = s[3];
    }
    blur(&mut sh, (h * 0.02 * i).max(1.0), true, true);
    let off = (h * 0.025 * i).round() as isize;
    img.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let (sx, sy) = (x as isize - off, y as isize - off);
            let a = if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < hh {
                sh.data[(sy as usize * w + sx as usize) * 4 + 3] as f32 / 255.0 * 0.7
            } else {
                0.0
            };
            over(&mut row[x * 4..x * 4 + 4], [0.0, 0.0, 0.0, a]);
        }
    });
}

fn long_shadow(img: &mut RgbaImage, i: f32) {
    let (w, h) = (img.w as usize, img.h as usize);
    let len = (img.h as f32 * 0.14 * i).max(1.0);
    let a = alpha_of(img);
    // Distance (in diagonal steps) to the nearest opaque pixel up-left.
    let mut d = vec![f32::MAX; w * h];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if x > 0 && y > 0 {
                let p = (y - 1) * w + x - 1;
                d[idx] = if a[p] > 127 { 1.0 } else { d[p] + 1.0 };
            }
        }
    }
    img.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let dd = d[y * w + x];
            if dd <= len {
                let k = 0.55 * (1.0 - dd / len).powf(0.6);
                over(&mut row[x * 4..x * 4 + 4], [0.0, 0.0, 0.0, k]);
            }
        }
    });
}

fn glow(img: &mut RgbaImage, i: f32) {
    let h = img.h as f32;
    let mut bright = img.clone();
    for p in bright.data.chunks_mut(4) {
        let l = luma(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0;
        let k = smoothstep(0.45, 0.9, l).max(if p[3] < 250 { 0.8 } else { 0.0 });
        for c in 0..3 {
            p[c] = clamp8(p[c] as f32 * k);
        }
    }
    blur(&mut bright, (h * 0.035 * i).max(1.0), true, true);
    let k = 0.9 * i;
    for (o, b) in img.data.chunks_mut(4).zip(bright.data.chunks(4)) {
        let ba = b[3] as f32 / 255.0 * k;
        for c in 0..3 {
            // Screen blend of the halo.
            let (x, y) = (o[c] as f32 / 255.0, b[c] as f32 / 255.0 * ba);
            o[c] = clamp8((1.0 - (1.0 - x) * (1.0 - y)) * 255.0);
        }
        o[3] = o[3].max(clamp8(ba * 255.0));
    }
}

fn outline(img: &mut RgbaImage, i: f32) {
    let (w, h) = (img.w as usize, img.h as usize);
    let r = (img.h as f32 * 0.012 * i).round().max(1.0) as usize;
    let dil = dilate(&alpha_of(img), w, h, r);
    for (o, a) in img.data.chunks_mut(4).zip(dil) {
        over(o, [255.0, 255.0, 255.0, a as f32 / 255.0]);
    }
}

fn shine(img: &mut RgbaImage, i: f32, ts: f64) {
    let (w, h) = (img.w as f32, img.h as f32);
    let phase = ((ts / 2.2).fract() as f32) * 1.7 - 0.35;
    for_each_px(img, |x, y, p| {
        let v = (x as f32 / w + (y as f32 / h) * 0.35) / 1.35;
        let d = (v - phase) / 0.055;
        let band = (-d * d).exp() * 0.6 * i;
        if band > 0.002 {
            for c in 0..3 {
                p[c] = clamp8(p[c] as f32 + (255.0 - p[c] as f32) * band);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Distort
// ---------------------------------------------------------------------------

fn wave(img: &mut RgbaImage, i: f32, ts: f64) {
    let (w, h) = (img.w as f32, img.h as f32);
    let t = ts as f32;
    resample(img, false, |x, y| {
        Some((
            x + (y / h * TAU * 2.5 + t * 3.0).sin() * i * w * 0.022,
            y + (x / w * TAU * 1.5 + t * 2.0).sin() * i * h * 0.015,
        ))
    });
}

fn twirl(img: &mut RgbaImage, i: f32) {
    let (cx, cy) = (img.w as f32 / 2.0, img.h as f32 / 2.0);
    let rad = cx.min(cy) * 1.25;
    resample(img, false, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let r = (dx * dx + dy * dy).sqrt();
        if r >= rad {
            return Some((x, y));
        }
        let a = i * 3.2 * (1.0 - r / rad).powi(2);
        let (s, c) = a.sin_cos();
        Some((cx + dx * c - dy * s, cy + dx * s + dy * c))
    });
}

fn magnify(img: &mut RgbaImage, i: f32) {
    let (cx, cy) = (img.w as f32 / 2.0, img.h as f32 / 2.0);
    let rad = img.h as f32 * 0.3;
    let z = 1.0 + 1.3 * i;
    resample(img, false, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let r = (dx * dx + dy * dy).sqrt();
        if r >= rad {
            return Some((x, y));
        }
        // Spherical lens: strongest in the middle, seamless at the rim.
        let k = 1.0 / z + (1.0 - 1.0 / z) * (r / rad).powi(3);
        Some((cx + dx * k, cy + dy * k))
    });
    // Glass rim.
    let ring = (img.h as f32 * 0.006).max(1.0);
    for_each_px(img, |x, y, p| {
        let r = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
        let k = (1.0 - ((r - rad) / ring).abs()).clamp(0.0, 1.0) * 0.75;
        if k > 0.0 {
            for c in 0..3 {
                p[c] = clamp8(mix(p[c] as f32, 255.0, k));
            }
        }
    });
}

fn tile(img: &mut RgbaImage, i: f32) {
    let n = 2.0 + (i * 2.99).floor();
    let (w, h) = (img.w as f32, img.h as f32);
    resample(img, false, |x, y| Some(((x * n).rem_euclid(w), (y * n).rem_euclid(h))));
}

// ---------------------------------------------------------------------------
// Stylize / retro
// ---------------------------------------------------------------------------

fn emboss(img: &mut RgbaImage, i: f32) {
    let src = img.clone();
    let (w, h) = (img.w as i32, img.h as i32);
    let l = |x: i32, y: i32| {
        let o = ((y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) * 4) as usize;
        luma(src.data[o] as f32, src.data[o + 1] as f32, src.data[o + 2] as f32)
    };
    for_each_px(img, |x, y, p| {
        let (x, y) = (x as i32, y as i32);
        let g = (128.0 + (l(x + 1, y + 1) - l(x - 1, y - 1)) * 2.2).clamp(0.0, 255.0);
        let tint = [g * 1.02, g, g * 0.96];
        for c in 0..3 {
            p[c] = clamp8(mix(p[c] as f32, tint[c], i));
        }
    });
}

fn paper(img: &mut RgbaImage, i: f32) {
    let h = img.h as f32;
    let sc = 1.0 / (h * 0.006).max(1.0);
    for_each_px(img, |x, y, p| {
        let (fx, fy) = (x as f32 * sc, y as f32 * sc);
        // Horizontal fibres + blotches + fine tooth.
        let fibre = vnoise(fx * 0.35, fy * 3.0, 11);
        let blot = fbm(fx * 0.05, fy * 0.05, 12);
        let tooth = rnd(x as u32, y as u32, 13);
        let tone = 0.86 + 0.07 * fibre + 0.05 * blot + 0.03 * tooth;
        let paper = [250.0 * tone, 243.0 * tone, 228.0 * tone];
        let l = luma(p[0] as f32, p[1] as f32, p[2] as f32);
        for c in 0..3 {
            // Ink sits in the paper: multiply, slightly desaturated.
            let ink = mix(p[c] as f32, l, 0.25) / 255.0;
            p[c] = clamp8(mix(p[c] as f32, ink * paper[c], i));
        }
    });
}

fn scanlines(img: &mut RgbaImage, i: f32) {
    let period = ((img.h as f32 / 200.0).round() as usize).max(2);
    for_each_px(img, |_, y, p| {
        let k = if (y / period) % 2 == 1 { 1.0 - 0.45 * i } else { 1.0 + 0.06 * i };
        for c in 0..3 {
            p[c] = clamp8(p[c] as f32 * k);
        }
    });
}

fn tv_signal_off(img: &mut RgbaImage, i: f32, ts: f64) {
    const BARS: [[f32; 3]; 7] =
        [[192.0, 192.0, 192.0], [192.0, 192.0, 0.0], [0.0, 192.0, 192.0], [0.0, 192.0, 0.0], [192.0, 0.0, 192.0], [192.0, 0.0, 0.0], [0.0, 0.0, 192.0]];
    let (w, h) = (img.w as f32, img.h as f32);
    let f = frame(ts, 30.0);
    let roll = ((ts * 0.7).fract() as f32) * h;
    for_each_px(img, |x, y, p| {
        let (fx, fy) = (x as f32 / w, y as f32 / h);
        let mut c = if fy < 0.68 {
            BARS[((fx * 7.0) as usize).min(6)]
        } else if fy < 0.76 {
            let k = ((fx * 7.0) as usize).min(6);
            if k % 2 == 0 { BARS[6 - k] } else { [16.0, 16.0, 16.0] }
        } else {
            let g = rnd(x as u32, y as u32, f) * 255.0;
            [g, g, g]
        };
        // Rolling interference band and light static everywhere.
        let band = (-(((y as f32 - roll) / (h * 0.03)).powi(2))).exp() * 60.0;
        let n = (rnd(x as u32 / 2, y as u32, f + 3) - 0.5) * 40.0;
        for v in c.iter_mut() {
            *v += band + n;
        }
        for k in 0..3 {
            p[k] = clamp8(mix(p[k] as f32, c[k], i));
        }
        if i > 0.5 {
            p[3] = 255;
        }
    });
}

// ---------------------------------------------------------------------------
// Light & weather
// ---------------------------------------------------------------------------

fn add_line(buf: &mut [f32], w: usize, h: usize, a: (f32, f32), b: (f32, f32), radius: f32, strength: f32) {
    let (minx, maxx) = (a.0.min(b.0) - radius, a.0.max(b.0) + radius);
    let (miny, maxy) = (a.1.min(b.1) - radius, a.1.max(b.1) + radius);
    let (x0, x1) = (minx.floor().max(0.0) as usize, (maxx.ceil() as usize).min(w));
    let (y0, y1) = (miny.floor().max(0.0) as usize, (maxy.ceil() as usize).min(h));
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (vx * vx + vy * vy).max(1e-6);
    for y in y0..y1 {
        for x in x0..x1 {
            let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
            let t = ((px * vx + py * vy) / len2).clamp(0.0, 1.0);
            let (dx, dy) = (px - vx * t, py - vy * t);
            let d = (dx * dx + dy * dy).sqrt();
            if d < radius {
                let k = (1.0 - d / radius).powi(2) * strength;
                let o = &mut buf[y * w + x];
                *o = o.max(k);
            }
        }
    }
}

fn add_light(img: &mut RgbaImage, buf: &[f32], color: [f32; 3]) {
    img.data.par_chunks_mut(4).zip(buf.par_iter()).for_each(|(p, &k)| {
        if k > 0.0 {
            for c in 0..3 {
                p[c] = clamp8(p[c] as f32 + color[c] * k);
            }
            p[3] = p[3].max(clamp8(k * 255.0));
        }
    });
}

fn rain(img: &mut RgbaImage, i: f32, ts: f64) {
    let (w, h) = (img.w as usize, img.h as usize);
    let (fw, fh) = (w as f32, h as f32);
    // Slightly darker, cooler scene.
    for_each_px(img, |_, _, p| {
        p[0] = clamp8(p[0] as f32 * (1.0 - 0.15 * i));
        p[1] = clamp8(p[1] as f32 * (1.0 - 0.1 * i));
        p[2] = clamp8(p[2] as f32 * (1.0 - 0.04 * i));
    });
    let mut buf = vec![0f32; w * h];
    let n = (60.0 + 340.0 * i) as u32;
    let t = ts as f32;
    for k in 0..n {
        let depth = 0.4 + 0.6 * rnd(k, 1, 91);
        let len = fh * 0.07 * depth;
        let speed = fh * 2.6 * depth;
        let x = rnd(k, 2, 91) * fw * 1.2 - fw * 0.1;
        let y = (rnd(k, 3, 91) * fh * 1.3 + t * speed).rem_euclid(fh * 1.3) - fh * 0.15;
        let slant = len * 0.18;
        add_line(&mut buf, w, h, (x, y), (x - slant, y + len), (fh * 0.0025 * depth).max(0.8), 0.45 * depth);
    }
    add_light(img, &buf, [200.0, 215.0, 235.0]);
}

fn lightning(img: &mut RgbaImage, i: f32, ts: f64) {
    let (w, h) = (img.w as usize, img.h as usize);
    let (fw, fh) = (w as f32, h as f32);
    let period = 1.8;
    let cycle = (ts / period).floor() as u32;
    let local = (ts / period).fract() as f32 * period as f32;
    // A strike lasts ~0.35 s with a double flicker; skip some cycles.
    if local > 0.4 || rnd(cycle, 0, 71) < 0.25 {
        return;
    }
    let flash = (-local * 9.0).exp() + if local > 0.12 { (-(local - 0.12) * 14.0).exp() * 0.7 } else { 0.0 };
    // Bolt by midpoint displacement.
    let mut pts = vec![(fw * (0.25 + 0.5 * rnd(cycle, 1, 71)), -fh * 0.02), (fw * (0.2 + 0.6 * rnd(cycle, 2, 71)), fh * (0.65 + 0.25 * rnd(cycle, 3, 71)))];
    let mut disp = fw * 0.12;
    for lvl in 0..6 {
        let mut next = Vec::with_capacity(pts.len() * 2);
        for (k, win) in pts.windows(2).enumerate() {
            let (a, b) = (win[0], win[1]);
            let m = ((a.0 + b.0) / 2.0 + (rnd(cycle, (lvl * 64 + k) as u32, 72) - 0.5) * disp, (a.1 + b.1) / 2.0);
            next.push(a);
            next.push(m);
        }
        next.push(*pts.last().unwrap());
        pts = next;
        disp *= 0.55;
    }
    let mut buf = vec![0f32; w * h];
    let core = (fh * 0.004).max(1.0);
    for win in pts.windows(2) {
        add_line(&mut buf, w, h, win[0], win[1], core * 6.0, 0.35 * flash);
        add_line(&mut buf, w, h, win[0], win[1], core, 1.0 * flash);
    }
    // A fork from a third of the way down.
    let start = pts[pts.len() / 3];
    let mut prev = start;
    for k in 1..12 {
        let p = (prev.0 + (rnd(cycle, 200 + k, 73) - 0.3) * fw * 0.04, prev.1 + fh * 0.025);
        add_line(&mut buf, w, h, prev, p, core * 0.7, 0.8 * flash * (1.0 - k as f32 / 12.0));
        prev = p;
    }
    let sky = 0.35 * flash * i;
    for (p, k) in img.data.chunks_mut(4).zip(buf.iter()) {
        for c in 0..3 {
            let lit = p[c] as f32 + (255.0 - p[c] as f32) * sky;
            p[c] = clamp8(lit + [210.0, 220.0, 255.0][c] * k * i);
        }
    }
}

fn starburst(img: &mut RgbaImage, i: f32, ts: f64) {
    let (cx, cy) = (img.w as f32 / 2.0, img.h as f32 / 2.0);
    let h = img.h as f32;
    let rot = ts as f32 * 0.25;
    for_each_px(img, |x, y, p| {
        let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
        let a = dy.atan2(dx);
        let r = (dx * dx + dy * dy).sqrt();
        let v = 0.5 + 0.5 * (12.0 * (a - rot)).cos();
        let ray = smoothstep(0.55, 1.0, v) * (-r / (h * 0.9)).exp();
        let core = (-r / (h * 0.12)).exp() * 0.5;
        let k = (ray * 0.5 + core) * i;
        let col = [255.0, 238.0, 200.0];
        for c in 0..3 {
            let (b, s) = (p[c] as f32 / 255.0, col[c] / 255.0 * k);
            p[c] = clamp8((1.0 - (1.0 - b) * (1.0 - s)) * 255.0);
        }
    });
}

// ---------------------------------------------------------------------------
// Transition warps
// ---------------------------------------------------------------------------

/// Apply a geometric warp to a layer image (its own pixel space).
pub fn apply_warp(img: &mut RgbaImage, warp: &Warp) {
    if img.w < 2 || img.h < 2 {
        return;
    }
    let (w, h) = (img.w as f32, img.h as f32);
    match *warp {
        Warp::Turn { angle, pivot } => {
            let th = angle.to_radians();
            let (s, c) = th.sin_cos();
            if c < 0.02 {
                img.data.fill(0);
                return;
            }
            let f = w * 2.2; // focal length: mild perspective
            let px = pivot * w;
            let cy = h / 2.0;
            resample(img, true, |x, y| {
                let dx = x - px;
                let den = c * f - dx * s;
                if den <= 1e-3 {
                    return None;
                }
                let u = dx * f / den;
                let k = f / (f + u * s);
                if k <= 0.0 {
                    return None;
                }
                Some((px + u, cy + (y - cy) / k))
            });
            // Faces darken as they turn away from the light.
            let shade = 1.0 - 0.35 * s.abs();
            for_each_px(img, |_, _, p| {
                for ch in 0..3 {
                    p[ch] = clamp8(p[ch] as f32 * shade);
                }
            });
        }
        Warp::Ripple { amount, phase } => {
            if amount < 1e-3 {
                return;
            }
            let (cx, cy) = (w / 2.0, h / 2.0);
            let wl = h * 0.045;
            let amp = amount * h * 0.022;
            resample(img, false, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let r = (dx * dx + dy * dy).sqrt().max(1e-3);
                let off = amp * (r / wl - phase).sin();
                Some((x + dx / r * off, y + dy / r * off))
            });
        }
        Warp::Stretch { sx, anchor } => {
            if (sx - 1.0).abs() < 1e-3 {
                return;
            }
            let ax = anchor * w;
            let inv = 1.0 / sx.max(0.01);
            resample(img, true, |x, y| Some((ax + (x - ax) * inv, y)));
        }
        Warp::Burn(p) => {
            let t = p * 1.25 - 0.12;
            let sc = 1.0 / (h * 0.16);
            const EDGE: f32 = 0.035;
            const CHAR: f32 = 0.03;
            for_each_px(img, |x, y, px| {
                let n = fbm(x as f32 * sc, y as f32 * sc, 404);
                let d = t - n;
                if d < 0.0 {
                    px.copy_from_slice(&[0, 0, 0, 0]);
                } else if d < EDGE {
                    // Glowing ember edge.
                    let k = 1.0 - d / EDGE;
                    let glow = [255.0, 150.0 + 80.0 * k, 40.0 + 80.0 * k * k];
                    for c in 0..3 {
                        px[c] = clamp8(mix(px[c] as f32 * 0.3, glow[c], k.sqrt()));
                    }
                    px[3] = clamp8(255.0 * (0.6 + 0.4 * (1.0 - k)));
                } else if d < EDGE + CHAR {
                    let k = 0.35 + 0.65 * (d - EDGE) / CHAR;
                    for c in 0..3 {
                        px[c] = clamp8(px[c] as f32 * k);
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{apply as fx_apply, Effect};

    fn test_image() -> RgbaImage {
        let mut img = RgbaImage::new(64, 36);
        for (k, p) in img.data.chunks_mut(4).enumerate() {
            let (x, y) = ((k % 64) as u8, (k / 64) as u8);
            p.copy_from_slice(&[x * 4, y * 7, 128, 255]);
        }
        img
    }

    #[test]
    fn new_effects_change_pixels() {
        // Shadow/outline need transparency: give the test image a transparent border.
        let mut cut = test_image();
        for (k, p) in cut.data.chunks_mut(4).enumerate() {
            let (x, y) = (k % 64, k / 64);
            if !(16..48).contains(&x) || !(8..28).contains(&y) {
                p[3] = 0;
            }
        }
        for kind in [
            EffectKind::Invert, EffectKind::ThermalVision, EffectKind::GradientTint, EffectKind::ZoomBlur, EffectKind::TiltShift,
            EffectKind::Glow, EffectKind::Wave, EffectKind::Twirl, EffectKind::Magnify, EffectKind::Tile, EffectKind::Emboss,
            EffectKind::Paper, EffectKind::Scanlines, EffectKind::TvSignalOff, EffectKind::Rain, EffectKind::Starburst,
            EffectKind::DropShadow, EffectKind::LongShadow, EffectKind::Outline, EffectKind::Shine,
        ] {
            let mut img = if matches!(kind, EffectKind::DropShadow | EffectKind::LongShadow | EffectKind::Outline) { cut.clone() } else { test_image() };
            let before = img.clone();
            let e = Effect { kind, intensity: 1.0, speed: 1.0, enabled: true };
            // Shine sweeps periodically: sample when the band crosses the image.
            fx_apply(&mut img, &e, if kind == EffectKind::Shine { 1.0 } else { 0.4 });
            assert_ne!(img.data, before.data, "{kind:?} did nothing");
        }
        // Lightning strikes in some cycles only: at least one frame must flash.
        let mut any = false;
        for k in 0..12 {
            let mut img = test_image();
            fx_apply(&mut img, &Effect { kind: EffectKind::Lightning, intensity: 1.0, speed: 1.0, enabled: true }, k as f64 * 1.8 + 0.05);
            any |= img.data != test_image().data;
        }
        assert!(any, "lightning never struck");
    }

    #[test]
    fn warps_behave() {
        // Edge-on turn hides the layer; a flat turn leaves it intact-ish.
        let mut img = test_image();
        apply_warp(&mut img, &Warp::Turn { angle: 90.0, pivot: 0.5 });
        assert!(img.data.chunks(4).all(|p| p[3] == 0));
        let mut img = test_image();
        apply_warp(&mut img, &Warp::Turn { angle: 0.0, pivot: 0.5 });
        assert_eq!(img.pixel(32, 18)[3], 255);
        // Burn: 0 hides everything, 1 shows everything.
        let mut img = test_image();
        apply_warp(&mut img, &Warp::Burn(0.0));
        assert!(img.data.chunks(4).all(|p| p[3] == 0));
        let mut img = test_image();
        apply_warp(&mut img, &Warp::Burn(1.0));
        assert!(img.data.chunks(4).all(|p| p[3] == 255));
        // Half-turned page is narrower than the original.
        let mut img = test_image();
        apply_warp(&mut img, &Warp::Turn { angle: 60.0, pivot: 0.0 });
        assert_eq!(img.pixel(63, 18)[3], 0);
        assert_eq!(img.pixel(1, 18)[3], 255);
    }
}
