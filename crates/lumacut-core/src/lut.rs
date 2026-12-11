//! 3D colour look-up tables: twelve built-in looks (generated from colour
//! functions, so no third-party files are bundled) and user `.cube` files.

use crate::render::RgbaImage;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum LutLook {
    Warm,
    Cool,
    TealOrange,
    Film,
    Matte,
    HighContrast,
    BlackWhite,
    Sepia,
    BleachBypass,
    DayForNight,
    Vintage,
    Moody,
}

impl LutLook {
    pub const ALL: [LutLook; 12] = [
        LutLook::Warm,
        LutLook::Cool,
        LutLook::TealOrange,
        LutLook::Film,
        LutLook::Matte,
        LutLook::HighContrast,
        LutLook::BlackWhite,
        LutLook::Sepia,
        LutLook::BleachBypass,
        LutLook::DayForNight,
        LutLook::Vintage,
        LutLook::Moody,
    ];
    pub fn label(self) -> &'static str {
        match self {
            LutLook::Warm => "Warm",
            LutLook::Cool => "Cool",
            LutLook::TealOrange => "Teal & Orange",
            LutLook::Film => "Film",
            LutLook::Matte => "Matte",
            LutLook::HighContrast => "High Contrast",
            LutLook::BlackWhite => "Black & White",
            LutLook::Sepia => "Sepia",
            LutLook::BleachBypass => "Bleach Bypass",
            LutLook::DayForNight => "Day for Night",
            LutLook::Vintage => "Vintage",
            LutLook::Moody => "Moody",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            LutLook::Warm => "Golden, sunny colour cast",
            LutLook::Cool => "Crisp blue colour cast",
            LutLook::TealOrange => "Blockbuster grade: teal shadows, orange skin and highlights",
            LutLook::Film => "Soft film-stock curve with lifted blacks",
            LutLook::Matte => "Faded blacks and gentle contrast",
            LutLook::HighContrast => "Punchy contrast and saturation",
            LutLook::BlackWhite => "Contrasty monochrome",
            LutLook::Sepia => "Antique brown tone",
            LutLook::BleachBypass => "Desaturated, gritty, high contrast",
            LutLook::DayForNight => "Turns daylight into moonlit night",
            LutLook::Vintage => "Washed-out 70s print",
            LutLook::Moody => "Dark, desaturated, atmospheric",
        }
    }

    /// The look as a colour function on 0..1 RGB.
    fn map(self, c: [f32; 3]) -> [f32; 3] {
        let [r, g, b] = c;
        let l = luma(c);
        let out = match self {
            LutLook::Warm => [r * 1.07 + 0.03, g * 1.02 + 0.01, b * 0.86],
            LutLook::Cool => [r * 0.88, g * 0.99 + 0.01, b * 1.08 + 0.04],
            LutLook::TealOrange => {
                let c = sat(curve(c, 0.15), 1.15);
                let l = luma(c);
                let sh = (1.0 - 2.0 * l).max(0.0);
                let hi = (2.0 * l - 1.0).max(0.0);
                // Push warm hues orange, the rest teal.
                let warmth = ((c[0] - c[2]) * 2.0).clamp(0.0, 1.0);
                let o = [0.10, 0.03, -0.08];
                let t = [-0.08, 0.03, 0.07];
                let mut v = c;
                for i in 0..3 {
                    v[i] += t[i] * sh * 1.2 + o[i] * (hi * 0.8 + warmth * 0.35) + t[i] * (1.0 - warmth) * 0.25;
                }
                v
            }
            LutLook::Film => {
                let c = sat(curve(c, 0.12), 0.88);
                let lift = |v: f32| 0.05 + v * 0.92;
                [lift(c[0]) + 0.01 * (1.0 - l), lift(c[1]) + 0.015 * (1.0 - l), lift(c[2]) - 0.01]
            }
            LutLook::Matte => {
                let c = sat(c, 0.85);
                let m = |v: f32| 0.11 + 0.82 * smooth(v);
                [m(c[0]), m(c[1]), m(c[2]) + 0.01]
            }
            LutLook::HighContrast => sat(curve(c, 0.35), 1.25),
            LutLook::BlackWhite => {
                let v = curve([l, l, l], 0.25)[0];
                [v, v, v]
            }
            LutLook::Sepia => {
                let v = curve([l, l, l], 0.1)[0];
                [v * 1.07 + 0.04, v * 0.92 + 0.02, v * 0.72]
            }
            LutLook::BleachBypass => {
                let c = curve(c, 0.3);
                let l = luma(c);
                let ov = if l < 0.5 { 2.0 * l * l } else { 1.0 - 2.0 * (1.0 - l) * (1.0 - l) };
                [mix(c[0], ov, 0.55), mix(c[1], ov, 0.55), mix(c[2], ov, 0.55)]
            }
            LutLook::DayForNight => {
                let c = sat(c, 0.45);
                let d = |v: f32| (v * 0.5).powf(1.15);
                [d(c[0]) * 0.8, d(c[1]) * 0.95, d(c[2]) * 1.25 + 0.03]
            }
            LutLook::Vintage => {
                let c = sat(c, 0.7);
                let m = |v: f32| 0.08 + 0.8 * v;
                [m(c[0]) + 0.05, m(c[1]) + 0.04, m(c[2]) - 0.02]
            }
            LutLook::Moody => {
                let c = sat(curve(c, 0.2), 0.65);
                let sh = (1.0 - l).powi(2);
                [c[0] * 0.85 - 0.02 * sh, c[1] * 0.9 + 0.01 * sh, c[2] * 0.92 + 0.04 * sh]
            }
        };
        [out[0].clamp(0.0, 1.0), out[1].clamp(0.0, 1.0), out[2].clamp(0.0, 1.0)]
    }
}

/// Which LUT a clip uses.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum LutChoice {
    Builtin(LutLook),
    /// Path of a `.cube` file.
    File(String),
}

impl LutChoice {
    pub fn label(&self) -> String {
        match self {
            LutChoice::Builtin(l) => l.label().to_string(),
            LutChoice::File(p) => std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone()),
        }
    }
    /// The table, if it can be loaded.
    pub fn resolve(&self) -> Option<Arc<Lut3D>> {
        match self {
            LutChoice::Builtin(l) => Some(builtin(*l)),
            LutChoice::File(p) => load_cube_cached(p),
        }
    }
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn smooth(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}
/// S-curve contrast of strength k (0 = none).
fn curve(c: [f32; 3], k: f32) -> [f32; 3] {
    c.map(|v| mix(v, smooth(v), k * 2.0).clamp(0.0, 1.0))
}
fn sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let l = luma(c);
    c.map(|v| l + (v - l) * s)
}

/// A 3D LUT; `data[r + g*n + b*n*n]`, red fastest (the .cube order).
#[derive(Clone, Debug)]
pub struct Lut3D {
    pub size: usize,
    pub data: Vec<[f32; 3]>,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
}

impl Lut3D {
    pub fn from_fn(n: usize, f: impl Fn([f32; 3]) -> [f32; 3]) -> Self {
        let mut data = Vec::with_capacity(n * n * n);
        let s = (n - 1) as f32;
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    data.push(f([r as f32 / s, g as f32 / s, b as f32 / s]));
                }
            }
        }
        Self { size: n, data, domain_min: [0.0; 3], domain_max: [1.0; 3] }
    }

    /// Parse an Adobe/Resolve `.cube` file (3D LUTs only).
    pub fn parse_cube(text: &str) -> anyhow::Result<Self> {
        let mut size = 0usize;
        let mut dmin = [0.0f32; 3];
        let mut dmax = [1.0f32; 3];
        let mut data = Vec::new();
        let triple = |rest: &str| -> anyhow::Result<[f32; 3]> {
            let v: Vec<f32> = rest.split_whitespace().map(|s| s.parse::<f32>()).collect::<Result<_, _>>()?;
            anyhow::ensure!(v.len() == 3, "expected three numbers");
            Ok([v[0], v[1], v[2]])
        };
        for (no, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            match key {
                "LUT_3D_SIZE" => size = rest.trim().parse()?,
                "LUT_1D_SIZE" => anyhow::bail!("1D LUTs are not supported; use a 3D .cube LUT"),
                "DOMAIN_MIN" => dmin = triple(rest)?,
                "DOMAIN_MAX" => dmax = triple(rest)?,
                "TITLE" | "LUT_3D_INPUT_RANGE" | "LUT_1D_INPUT_RANGE" => {}
                _ if key.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') => {
                    data.push(triple(line).map_err(|e| anyhow::anyhow!("line {}: {e}", no + 1))?)
                }
                _ => {} // unknown keyword: ignore, as most readers do
            }
        }
        anyhow::ensure!((2..=256).contains(&size), "missing or invalid LUT_3D_SIZE");
        anyhow::ensure!(data.len() == size * size * size, "expected {} entries, found {}", size * size * size, data.len());
        Ok(Self { size, data, domain_min: dmin, domain_max: dmax })
    }

    /// Look up one colour (0..1) with trilinear interpolation.
    #[inline]
    pub fn lookup(&self, c: [f32; 3]) -> [f32; 3] {
        let n = self.size;
        let s = (n - 1) as f32;
        let mut idx = [0usize; 3];
        let mut fr = [0f32; 3];
        for i in 0..3 {
            let span = (self.domain_max[i] - self.domain_min[i]).max(1e-6);
            let v = ((c[i] - self.domain_min[i]) / span).clamp(0.0, 1.0) * s;
            let i0 = (v.floor() as usize).min(n - 2);
            idx[i] = i0;
            fr[i] = v - i0 as f32;
        }
        let at = |r: usize, g: usize, b: usize| self.data[r + g * n + b * n * n];
        let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
        let (r, g, b) = (idx[0], idx[1], idx[2]);
        let c00 = lerp3(at(r, g, b), at(r + 1, g, b), fr[0]);
        let c10 = lerp3(at(r, g + 1, b), at(r + 1, g + 1, b), fr[0]);
        let c01 = lerp3(at(r, g, b + 1), at(r + 1, g, b + 1), fr[0]);
        let c11 = lerp3(at(r, g + 1, b + 1), at(r + 1, g + 1, b + 1), fr[0]);
        lerp3(lerp3(c00, c10, fr[1]), lerp3(c01, c11, fr[1]), fr[2])
    }

    /// Apply to an image, blended with the original by `strength` (0..1).
    pub fn apply(&self, img: &mut RgbaImage, strength: f32) {
        let k = strength.clamp(0.0, 1.0);
        if k <= 0.001 {
            return;
        }
        // Per-image 8-bit cache would be large; a direct lookup is fast enough.
        img.data.par_chunks_mut(4).for_each(|p| {
            if p[3] == 0 {
                return;
            }
            let c = [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0];
            let o = self.lookup(c);
            for i in 0..3 {
                let v = c[i] + (o[i] - c[i]) * k;
                p[i] = (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
        });
    }
}

/// Built-in look as a (cached) 33³ table.
pub fn builtin(look: LutLook) -> Arc<Lut3D> {
    static CACHE: OnceLock<Mutex<HashMap<LutLook, Arc<Lut3D>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
    g.entry(look).or_insert_with(|| Arc::new(Lut3D::from_fn(33, |c| look.map(c)))).clone()
}

/// Load a `.cube` file, cached until the file changes.
pub fn load_cube_cached(path: &str) -> Option<Arc<Lut3D>> {
    type Entry = (Option<SystemTime>, Option<Arc<Lut3D>>);
    static CACHE: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, lut)) = g.get(path) {
        if *t == mtime {
            return lut.clone();
        }
    }
    let lut = std::fs::read_to_string(path).ok().and_then(|s| Lut3D::parse_cube(&s).ok()).map(Arc::new);
    g.insert(path.to_string(), (mtime, lut.clone()));
    lut
}

/// Write a LUT as `.cube` text (to share built-in looks with other apps).
pub fn to_cube(lut: &Lut3D, title: &str) -> String {
    let mut s = format!("TITLE \"{title}\"\nLUT_3D_SIZE {}\n", lut.size);
    for c in &lut.data {
        s.push_str(&format!("{:.6} {:.6} {:.6}\n", c[0], c[1], c[2]));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_cube_roundtrip_and_lookup() {
        let id = Lut3D::from_fn(17, |c| c);
        let parsed = Lut3D::parse_cube(&to_cube(&id, "id")).unwrap();
        assert_eq!(parsed.size, 17);
        let o = parsed.lookup([0.3, 0.6, 0.9]);
        assert!((o[0] - 0.3).abs() < 1e-4 && (o[1] - 0.6).abs() < 1e-4 && (o[2] - 0.9).abs() < 1e-4);
        assert!(Lut3D::parse_cube("LUT_3D_SIZE 2\n0 0 0\n").is_err());
        assert!(Lut3D::parse_cube("LUT_1D_SIZE 2\n").is_err());
    }

    #[test]
    fn looks_change_colour_and_stay_in_range() {
        let mut probe = RgbaImage::filled(4, 4, [180, 120, 90, 255]);
        let orig = probe.clone();
        for look in LutLook::ALL {
            let mut img = orig.clone();
            builtin(look).apply(&mut img, 1.0);
            assert_ne!(img.data, orig.data, "{look:?} did nothing");
        }
        builtin(LutLook::BlackWhite).apply(&mut probe, 1.0);
        assert!(probe.data[0] == probe.data[1] && probe.data[1] == probe.data[2]);
    }
}
