//! Elements: ready-made animated building blocks drawn procedurally at render
//! time (backgrounds, charts, lower thirds, callouts, hand-drawn markers).
//! Each element renders a full-canvas RGBA layer from editable content
//! (texts, values, colours), so it stays sharp at any export size.

use crate::anim::{ease, ease_out_back};
use crate::fx_extra::{fbm, vnoise};
use crate::model::{Ease, TextAlign, TextContent};
use crate::render::RgbaImage;
use crate::text::{render_text, FontRegistry, TextFx};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ElementKind {
    // Backgrounds
    NotebookPaper,
    PaperTexture,
    RotatingStarburst,
    MovingWaves,
    MovingZigzags,
    LiquidContours,
    Gridlines,
    // Charts & data
    NumberCounter,
    BarChart,
    ColumnChart,
    PieChart,
    LineChart,
    ProgressBar,
    // Overlays
    NameLowerThird,
    LocationLowerThird,
    Callout,
    SubscribeButton,
    ChatBubbles,
    SpeedLines,
    // Hand-drawn markers
    CircleMarker,
    Underline,
    StrikeThrough,
    Highlighter,
    CrossOut,
    Arrow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementCategory {
    Backgrounds,
    Charts,
    Overlays,
    Markers,
}

impl ElementCategory {
    pub const ALL: [ElementCategory; 4] = [ElementCategory::Overlays, ElementCategory::Charts, ElementCategory::Markers, ElementCategory::Backgrounds];
    pub fn label(self) -> &'static str {
        match self {
            ElementCategory::Backgrounds => "Backgrounds",
            ElementCategory::Charts => "Charts & data",
            ElementCategory::Overlays => "Overlays",
            ElementCategory::Markers => "Hand-drawn markers",
        }
    }
}

impl ElementKind {
    pub const ALL: [ElementKind; 25] = [
        ElementKind::NameLowerThird,
        ElementKind::LocationLowerThird,
        ElementKind::Callout,
        ElementKind::SubscribeButton,
        ElementKind::ChatBubbles,
        ElementKind::SpeedLines,
        ElementKind::NumberCounter,
        ElementKind::BarChart,
        ElementKind::ColumnChart,
        ElementKind::PieChart,
        ElementKind::LineChart,
        ElementKind::ProgressBar,
        ElementKind::CircleMarker,
        ElementKind::Underline,
        ElementKind::StrikeThrough,
        ElementKind::Highlighter,
        ElementKind::CrossOut,
        ElementKind::Arrow,
        ElementKind::NotebookPaper,
        ElementKind::PaperTexture,
        ElementKind::RotatingStarburst,
        ElementKind::MovingWaves,
        ElementKind::MovingZigzags,
        ElementKind::LiquidContours,
        ElementKind::Gridlines,
    ];

    pub fn category(self) -> ElementCategory {
        use ElementKind::*;
        match self {
            NotebookPaper | PaperTexture | RotatingStarburst | MovingWaves | MovingZigzags | LiquidContours | Gridlines => ElementCategory::Backgrounds,
            NumberCounter | BarChart | ColumnChart | PieChart | LineChart | ProgressBar => ElementCategory::Charts,
            NameLowerThird | LocationLowerThird | Callout | SubscribeButton | ChatBubbles | SpeedLines => ElementCategory::Overlays,
            CircleMarker | Underline | StrikeThrough | Highlighter | CrossOut | Arrow => ElementCategory::Markers,
        }
    }

    pub fn label(self) -> &'static str {
        use ElementKind::*;
        match self {
            NotebookPaper => "Notebook Paper",
            PaperTexture => "Paper Texture",
            RotatingStarburst => "Starburst",
            MovingWaves => "Moving Waves",
            MovingZigzags => "Moving Zigzags",
            LiquidContours => "Liquid Contours",
            Gridlines => "Grid",
            NumberCounter => "Number Counter",
            BarChart => "Bar Chart",
            ColumnChart => "Column Chart",
            PieChart => "Pie Chart",
            LineChart => "Line Chart",
            ProgressBar => "Progress Bar",
            NameLowerThird => "Name Lower Third",
            LocationLowerThird => "Location Tag",
            Callout => "Callout Bubble",
            SubscribeButton => "Subscribe Button",
            ChatBubbles => "Chat Messages",
            SpeedLines => "Speed Lines",
            CircleMarker => "Circle Marker",
            Underline => "Underline",
            StrikeThrough => "Strike Through",
            Highlighter => "Highlighter",
            CrossOut => "Cross Out",
            Arrow => "Arrow",
        }
    }

    pub fn description(self) -> &'static str {
        use ElementKind::*;
        match self {
            NotebookPaper => "Lined notebook page background",
            PaperTexture => "Animated paper texture background",
            RotatingStarburst => "Slowly rotating sun-ray background",
            MovingWaves => "Seamless waves flowing upwards",
            MovingZigzags => "Seamless zigzag bands flowing upwards",
            LiquidContours => "Two-colour animated liquid contour bands",
            Gridlines => "Scrolling tech grid background",
            NumberCounter => "Counts from the first value to the second (title = caption)",
            BarChart => "Horizontal bars growing in (labels + values)",
            ColumnChart => "Vertical columns growing in (labels + values)",
            PieChart => "Pie chart sweeping in with a legend (labels + values)",
            LineChart => "Line drawing itself across the values",
            ProgressBar => "Progress bar filling to the first value (percent)",
            NameLowerThird => "Name and role introduction (title + subtitle)",
            LocationLowerThird => "Location pin with place and venue (title + subtitle)",
            Callout => "Wiggling speech bubble (title)",
            SubscribeButton => "Button that gets clicked and changes state (title / subtitle)",
            ChatBubbles => "Chat messages appearing one by one (labels = messages)",
            SpeedLines => "Anime speed lines around the subject",
            CircleMarker => "Hand-drawn circle around something",
            Underline => "Hand-drawn underline",
            StrikeThrough => "Hand-drawn strike-through line",
            Highlighter => "Highlighter-pen sweep",
            CrossOut => "Hand-drawn X",
            Arrow => "Hand-drawn curved arrow",
        }
    }

    /// Fills the whole frame (rendered under other layers).
    pub fn is_background(self) -> bool {
        self.category() == ElementCategory::Backgrounds
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ElementContent {
    pub kind: ElementKind,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub values: Vec<f32>,
    #[serde(default)]
    pub labels: Vec<String>,
    /// Main colour.
    pub color: [u8; 4],
    /// Secondary / accent colour.
    pub accent: [u8; 4],
    #[serde(default = "default_font")]
    pub font: String,
}

fn default_font() -> String {
    "Segoe UI Bold".into()
}

impl ElementContent {
    /// Element with sample content to edit.
    pub fn new(kind: ElementKind) -> Self {
        use ElementKind::*;
        let teal = [31, 209, 216, 255];
        let red = [235, 45, 45, 255];
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let (title, subtitle, values, labels, color, accent): (&str, &str, Vec<f32>, Vec<String>, [u8; 4], [u8; 4]) = match kind {
            NotebookPaper => ("", "", vec![], vec![], [250, 250, 244, 255], [120, 160, 230, 255]),
            PaperTexture => ("", "", vec![], vec![], [240, 230, 208, 255], [200, 185, 150, 255]),
            RotatingStarburst => ("", "", vec![], vec![], [255, 196, 40, 255], [255, 160, 0, 255]),
            MovingWaves => ("", "", vec![], vec![], [28, 40, 120, 255], [64, 112, 230, 255]),
            MovingZigzags => ("", "", vec![], vec![], [255, 92, 120, 255], [255, 205, 90, 255]),
            LiquidContours => ("", "", vec![], vec![], [18, 26, 60, 255], [90, 205, 225, 255]),
            Gridlines => ("", "", vec![], vec![], [10, 12, 22, 255], [40, 220, 200, 255]),
            NumberCounter => ("subscribers", "", vec![0.0, 12500.0], vec![], [255, 255, 255, 255], teal),
            BarChart => ("Weekly views", "", vec![42.0, 78.0, 61.0], s(&["Mon", "Tue", "Wed"]), [255, 255, 255, 255], teal),
            ColumnChart => ("Revenue", "", vec![35.0, 52.0, 81.0], s(&["Q1", "Q2", "Q3"]), [255, 255, 255, 255], teal),
            PieChart => ("Time spent", "", vec![45.0, 25.0, 20.0, 10.0], s(&["Video", "Audio", "Text", "Other"]), [255, 255, 255, 255], teal),
            LineChart => ("Growth", "", vec![12.0, 18.0, 15.0, 26.0, 31.0, 44.0], s(&["Jan", "Feb", "Mar", "Apr", "May", "Jun"]), [255, 255, 255, 255], teal),
            ProgressBar => ("Loading", "", vec![75.0], vec![], [255, 255, 255, 255], teal),
            NameLowerThird => ("Alex Morgan", "Host & Producer", vec![], vec![], [255, 255, 255, 245], teal),
            LocationLowerThird => ("Lisbon, Portugal", "Main stage, Hall 2", vec![], vec![], [255, 255, 255, 245], [255, 80, 80, 255]),
            Callout => ("Look at this!", "", vec![], vec![], [255, 255, 255, 255], [20, 20, 28, 255]),
            SubscribeButton => ("SUBSCRIBE", "SUBSCRIBED", vec![], vec![], [230, 30, 40, 255], [90, 90, 96, 255]),
            ChatBubbles => ("", "", vec![], s(&["Are you coming tonight?", "Yes! On my way", "See you soon"]), [235, 235, 240, 255], [10, 132, 255, 255]),
            SpeedLines => ("", "", vec![], vec![], [255, 255, 255, 255], [255, 255, 255, 255]),
            CircleMarker | Underline | StrikeThrough | CrossOut | Arrow => ("", "", vec![], vec![], red, red),
            Highlighter => ("", "", vec![], vec![], [255, 226, 0, 140], [255, 226, 0, 140]),
        };
        Self { kind, title: title.into(), subtitle: subtitle.into(), values, labels, color, accent, font: default_font() }
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// Cache of rendered text snippets (labels change rarely between frames).
#[derive(Default)]
pub struct ElementCache {
    text: HashMap<String, Arc<RgbaImage>>,
}

struct Ctx<'a> {
    fonts: &'a mut FontRegistry,
    cache: &'a mut ElementCache,
}

impl Ctx<'_> {
    /// Text rendered at `px` canvas pixels tall (em size).
    fn text(&mut self, s: &str, font: &str, px: f32, color: [u8; 4]) -> Option<Arc<RgbaImage>> {
        if s.trim().is_empty() || px < 2.0 {
            return None;
        }
        let key = format!("{font}|{:.1}|{color:?}|{s}", px);
        if let Some(img) = self.cache.text.get(&key) {
            return Some(img.clone());
        }
        let f = self.fonts.get(font).or_else(|| self.fonts.get("Segoe UI Bold")).or_else(|| self.fonts.get("Arial"))?;
        let tc = TextContent {
            text: s.to_string(),
            font: font.to_string(),
            size: px,
            color,
            align: TextAlign::Left,
            shadow: false,
            outline_width: 0.0,
            ..Default::default()
        };
        let img = Arc::new(render_text(&f, &tc, &TextFx::STATIC, 1080));
        if self.cache.text.len() > 400 {
            self.cache.text.clear();
        }
        self.cache.text.insert(key, img.clone());
        Some(img)
    }
}

#[inline]
fn blend_px(d: &mut [u8], c: [u8; 4], cov: f32) {
    let sa = c[3] as f32 / 255.0 * cov.clamp(0.0, 1.0);
    if sa <= 0.0 {
        return;
    }
    let da = d[3] as f32 / 255.0;
    let oa = sa + da * (1.0 - sa);
    for i in 0..3 {
        d[i] = ((c[i] as f32 * sa + d[i] as f32 * da * (1.0 - sa)) / oa).round().clamp(0.0, 255.0) as u8;
    }
    d[3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn with_alpha(c: [u8; 4], a: f32) -> [u8; 4] {
    [c[0], c[1], c[2], (c[3] as f32 * a.clamp(0.0, 1.0)) as u8]
}

struct Cv<'a> {
    img: &'a mut RgbaImage,
}

impl Cv<'_> {
    fn dims(&self) -> (f32, f32) {
        (self.img.w as f32, self.img.h as f32)
    }

    /// Run `cov(px, py)` over a bounding box and blend `c`.
    fn shade(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [u8; 4], cov: impl Fn(f32, f32) -> f32 + Sync) {
        let (w, h) = (self.img.w as i32, self.img.h as i32);
        let xa = (x0.floor() as i32).clamp(0, w);
        let xb = (x1.ceil() as i32).clamp(0, w);
        let ya = (y0.floor() as i32).clamp(0, h);
        let yb = (y1.ceil() as i32).clamp(0, h);
        if xa >= xb || ya >= yb {
            return;
        }
        let stride = w as usize * 4;
        self.img.data[ya as usize * stride..yb as usize * stride].par_chunks_mut(stride).enumerate().for_each(|(k, row)| {
            let py = (ya as usize + k) as f32 + 0.5;
            for x in xa..xb {
                let v = cov(x as f32 + 0.5, py);
                if v > 0.0 {
                    blend_px(&mut row[x as usize * 4..x as usize * 4 + 4], c, v);
                }
            }
        });
    }

    fn rrect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, c: [u8; 4]) {
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hx, hy) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
        let r = r.min(hx).min(hy).max(0.0);
        self.shade(x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0, c, |px, py| {
            let qx = (px - cx).abs() - (hx - r);
            let qy = (py - cy).abs() - (hy - r);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            (0.5 - d).clamp(0.0, 1.0)
        });
    }

    fn circle(&mut self, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
        self.shade(cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0, c, |px, py| (r - (px - cx).hypot(py - cy) + 0.5).clamp(0.0, 1.0));
    }

    /// Pie wedge from angle a0 to a1 (radians, clockwise from 12 o'clock).
    fn wedge(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, c: [u8; 4]) {
        if a1 <= a0 {
            return;
        }
        self.shade(cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0, c, |px, py| {
            let (dx, dy) = (px - cx, py - cy);
            let d = dx.hypot(dy);
            let rim = (r - d + 0.5).clamp(0.0, 1.0);
            if rim <= 0.0 {
                return 0.0;
            }
            let a = dx.atan2(-dy).rem_euclid(TAU);
            // Anti-alias the straight edges by arc distance.
            let e0 = (a - a0) * d.max(1.0);
            let e1 = (a1 - a) * d.max(1.0);
            rim * (e0 + 0.5).clamp(0.0, 1.0) * (e1 + 0.5).clamp(0.0, 1.0)
        });
    }

    /// Convex polygon.
    fn poly(&mut self, pts: &[(f32, f32)], c: [u8; 4]) {
        if pts.len() < 3 {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in pts {
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        // Orientation-independent signed distances.
        let area: f32 = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
        let sign = if area >= 0.0 { 1.0 } else { -1.0 };
        let edges: Vec<(f32, f32, f32)> = pts
            .iter()
            .zip(pts.iter().cycle().skip(1))
            .map(|(a, b)| {
                let (nx, ny) = (-(b.1 - a.1) * sign, (b.0 - a.0) * sign);
                let l = nx.hypot(ny).max(1e-6);
                (nx / l, ny / l, -(nx * a.0 + ny * a.1) / l)
            })
            .collect();
        self.shade(x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0, c, |px, py| {
            let mut m = f32::MAX;
            for (nx, ny, d) in &edges {
                m = m.min(nx * px + ny * py + d);
            }
            (m + 0.5).clamp(0.0, 1.0)
        });
    }

    /// Polyline with round caps, drawn up to `progress` (0..1) of its length.
    fn stroke(&mut self, pts: &[(f32, f32)], width: f32, c: [u8; 4], progress: f32) {
        if pts.len() < 2 || progress <= 0.0 {
            return;
        }
        let mut segs = Vec::new();
        let total: f32 = pts.windows(2).map(|s| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1)).sum();
        let mut left = total * progress.min(1.0);
        for s in pts.windows(2) {
            let len = (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1);
            if left <= 0.0 {
                break;
            }
            let k = (left / len.max(1e-6)).min(1.0);
            segs.push((s[0], (s[0].0 + (s[1].0 - s[0].0) * k, s[0].1 + (s[1].1 - s[0].1) * k)));
            left -= len;
        }
        let hw = width / 2.0;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (a, b) in &segs {
            x0 = x0.min(a.0).min(b.0);
            y0 = y0.min(a.1).min(b.1);
            x1 = x1.max(a.0).max(b.0);
            y1 = y1.max(a.1).max(b.1);
        }
        self.shade(x0 - hw - 1.0, y0 - hw - 1.0, x1 + hw + 1.0, y1 + hw + 1.0, c, |px, py| {
            let mut best = f32::MAX;
            for (a, b) in &segs {
                let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                let l2 = (vx * vx + vy * vy).max(1e-6);
                let t = (((px - a.0) * vx + (py - a.1) * vy) / l2).clamp(0.0, 1.0);
                best = best.min((px - a.0 - vx * t).hypot(py - a.1 - vy * t));
            }
            (hw - best + 0.5).clamp(0.0, 1.0)
        });
    }

    /// Draw an image with its top-left at (x, y).
    fn blit(&mut self, src: &RgbaImage, x: f32, y: f32, alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        let (x, y) = (x.round() as i32, y.round() as i32);
        let (w, h) = (self.img.w as i32, self.img.h as i32);
        let stride = w as usize * 4;
        let ya = y.max(0);
        let yb = (y + src.h as i32).min(h);
        if ya >= yb {
            return;
        }
        self.img.data[ya as usize * stride..yb as usize * stride].par_chunks_mut(stride).enumerate().for_each(|(k, row)| {
            let sy = (ya + k as i32 - y) as u32;
            for sx in 0..src.w as i32 {
                let dx = x + sx;
                if dx < 0 || dx >= w {
                    continue;
                }
                let o = ((sy * src.w + sx as u32) * 4) as usize;
                let c = [src.data[o], src.data[o + 1], src.data[o + 2], src.data[o + 3]];
                blend_px(&mut row[dx as usize * 4..dx as usize * 4 + 4], c, alpha);
            }
        });
    }

    /// Draw text anchored at (x, y): ax/ay = 0 left/top, 0.5 centre, 1 right/bottom.
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, ctx: &mut Ctx, s: &str, font: &str, px: f32, color: [u8; 4], x: f32, y: f32, ax: f32, ay: f32, alpha: f32) -> (f32, f32) {
        match ctx.text(s, font, px, color) {
            Some(img) => {
                let (tw, th) = (img.w as f32, img.h as f32);
                self.blit(&img, x - tw * ax, y - th * ay, alpha);
                (tw, th)
            }
            None => (0.0, 0.0),
        }
    }

    /// Full-frame per-pixel fill (backgrounds).
    fn fill_fn(&mut self, f: impl Fn(f32, f32) -> [u8; 4] + Sync) {
        let w = self.img.w as usize;
        self.img.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                row[x * 4..x * 4 + 4].copy_from_slice(&f(x as f32 + 0.5, y as f32 + 0.5));
            }
        });
    }
}

fn mixc(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    let m = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
    [m(0), m(1), m(2), m(3)]
}

/// Entrance (0→1 over `dur` from the start) times exit (1→0 over the end).
fn in_out(t: f32, d: f32, din: f32, dout: f32) -> (f32, f32) {
    let a = (t / din.max(1e-3)).clamp(0.0, 1.0);
    let b = ((d - t) / dout.max(1e-3)).clamp(0.0, 1.0);
    (a, b)
}

fn fmt_number(v: f32) -> String {
    let n = v.round() as i64;
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

fn palette(k: usize, accent: [u8; 4]) -> [u8; 4] {
    const P: [[u8; 4]; 6] = [[255, 170, 40, 255], [255, 90, 120, 255], [150, 110, 255, 255], [120, 220, 120, 255], [255, 220, 80, 255], [90, 160, 255, 255]];
    if k == 0 {
        accent
    } else {
        P[(k - 1) % P.len()]
    }
}

/// Wobbly hand-drawn path helper: offset by smooth noise.
fn wobble(i: usize, seed: u32, amp: f32) -> f32 {
    (vnoise(i as f32 * 0.35, 0.5, seed) - 0.5) * 2.0 * amp
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

/// Render an element at local time `t` of a clip lasting `dur` into a
/// transparent (or, for backgrounds, opaque) `w`x`h` image.
pub fn render(e: &ElementContent, t: f64, dur: f64, w: u32, h: u32, fonts: &mut FontRegistry, cache: &mut ElementCache) -> RgbaImage {
    let mut img = RgbaImage::new(w.max(2), h.max(2));
    let mut cv = Cv { img: &mut img };
    let mut ctx = Ctx { fonts, cache };
    let (t, d) = (t.max(0.0) as f32, dur.max(0.1) as f32);
    use ElementKind::*;
    match e.kind {
        NotebookPaper => notebook(&mut cv, e),
        PaperTexture => paper_bg(&mut cv, e, t),
        RotatingStarburst => starburst_bg(&mut cv, e, t),
        MovingWaves => bands(&mut cv, e, t, false),
        MovingZigzags => bands(&mut cv, e, t, true),
        LiquidContours => liquid(&mut cv, e, t),
        Gridlines => grid(&mut cv, e, t),
        NumberCounter => counter(&mut cv, &mut ctx, e, t, d),
        BarChart => bars(&mut cv, &mut ctx, e, t, d, true),
        ColumnChart => bars(&mut cv, &mut ctx, e, t, d, false),
        PieChart => pie(&mut cv, &mut ctx, e, t, d),
        LineChart => line_chart(&mut cv, &mut ctx, e, t, d),
        ProgressBar => progress(&mut cv, &mut ctx, e, t, d),
        NameLowerThird => lower_third(&mut cv, &mut ctx, e, t, d, false),
        LocationLowerThird => lower_third(&mut cv, &mut ctx, e, t, d, true),
        Callout => callout(&mut cv, &mut ctx, e, t, d),
        SubscribeButton => subscribe(&mut cv, &mut ctx, e, t, d),
        ChatBubbles => chat(&mut cv, &mut ctx, e, t, d),
        SpeedLines => speed_lines(&mut cv, e, t),
        CircleMarker | Underline | StrikeThrough | Highlighter | CrossOut | Arrow => marker(&mut cv, e, t, d),
    }
    img
}

// ---- backgrounds -------------------------------------------------------------

fn notebook(cv: &mut Cv, e: &ElementContent) {
    let (_, h) = cv.dims();
    let u = h / 1080.0;
    let (paper, line) = (e.color, e.accent);
    let margin = [230, 90, 90, 255];
    cv.fill_fn(|x, y| {
        let mut c = paper;
        let gap = 54.0 * u;
        let ly = (y - 140.0 * u).rem_euclid(gap);
        if y > 140.0 * u - 1.0 {
            let k = (1.6 * u - (ly - gap / 2.0).abs().min(ly.min(gap - ly))).clamp(0.0, 1.0);
            let k = (1.2 * u.max(1.0) - ly.min(gap - ly)).clamp(0.0, 1.0).max(k * 0.0);
            c = mixc(c, line, k * 0.8);
        }
        let k = (1.5 * u.max(1.0) - (x - 170.0 * u).abs()).clamp(0.0, 1.0);
        mixc(c, margin, k * 0.8)
    });
}

fn paper_bg(cv: &mut Cv, e: &ElementContent, t: f32) {
    let (_, h) = cv.dims();
    let sc = 1.0 / (h * 0.004).max(1.0);
    // The fibres re-seed four times a second, like stop-motion paper.
    let seed = 500 + (t * 4.0) as u32 % 3;
    let (a, b) = (e.color, e.accent);
    cv.fill_fn(|x, y| {
        let n = fbm(x * sc * 0.08, y * sc * 0.08, seed) * 0.7 + vnoise(x * sc * 0.4, y * sc * 3.0, seed + 9) * 0.3;
        let q = (n * 6.0).floor() / 6.0; // posterised
        mixc(a, b, (q - 0.3) * 1.2)
    });
}

fn starburst_bg(cv: &mut Cv, e: &ElementContent, t: f32) {
    let (w, h) = cv.dims();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let rot = t * 0.15;
    let (a, b) = (e.color, e.accent);
    cv.fill_fn(|x, y| {
        let ang = (y - cy).atan2(x - cx) + rot;
        let s = (ang * 8.0 / PI).rem_euclid(2.0);
        let r = (x - cx).hypot(y - cy);
        // Anti-aliased ray edges.
        let edge = ((s - 1.0).abs() - 0.5) * r * PI / 8.0;
        let k = (edge + 0.5).clamp(0.0, 1.0);
        let c = mixc(a, b, k);
        let vig = 1.0 - 0.35 * (r / w.hypot(h) * 2.0).powi(2);
        [(c[0] as f32 * vig) as u8, (c[1] as f32 * vig) as u8, (c[2] as f32 * vig) as u8, 255]
    });
}

fn bands(cv: &mut Cv, e: &ElementContent, t: f32, zig: bool) {
    let (w, h) = cv.dims();
    let period = h / 7.0;
    let (a, b) = (e.color, e.accent);
    let shift = t * period * 0.5;
    cv.fill_fn(|x, y| {
        let fx = x / w;
        let wave = if zig {
            let p = (fx * 6.0).rem_euclid(1.0);
            (if p < 0.5 { p } else { 1.0 - p }) * 2.0 - 0.5
        } else {
            (fx * TAU * 1.5).sin() * 0.5
        };
        let v = (y + shift + wave * period * 0.6) / period;
        let f = v.rem_euclid(2.0);
        // Distance to the nearest band edge in pixels.
        let edge = ((f - 1.0).abs() - 0.5) * period;
        mixc(a, b, (edge + 0.5).clamp(0.0, 1.0))
    });
}

fn liquid(cv: &mut Cv, e: &ElementContent, t: f32) {
    let (_, h) = cv.dims();
    let sc = 2.2 / h;
    let (a, b) = (e.color, e.accent);
    cv.fill_fn(|x, y| {
        let n = fbm(x * sc + t * 0.06, y * sc - t * 0.04, 777) * 0.75 + fbm(x * sc * 0.5 - t * 0.03, y * sc * 0.5, 778) * 0.25;
        let v = n * 9.0;
        let f = v.rem_euclid(2.0);
        let soft = ((f - 1.0).abs() - 0.5) * 18.0; // steep but smooth edges
        mixc(a, b, soft.clamp(-0.5, 0.5) + 0.5)
    });
}

fn grid(cv: &mut Cv, e: &ElementContent, t: f32) {
    let (w, h) = cv.dims();
    let gap = h / 9.0;
    let lw = (h / 540.0).max(1.0);
    let (bg, line) = (e.color, e.accent);
    let off = t * gap * 0.25;
    cv.fill_fn(|x, y| {
        let gx = (x + off).rem_euclid(gap);
        let gy = (y + off * 0.6).rem_euclid(gap);
        let d = gx.min(gap - gx).min(gy.min(gap - gy));
        let k = (lw - d + 0.5).clamp(0.0, 1.0) * 0.55;
        let glow = (1.0 - ((x - w / 2.0).hypot(y - h / 2.0) / (w * 0.6))).clamp(0.0, 1.0) * 0.25;
        mixc(mixc(bg, line, glow * 0.3), line, k * (0.5 + glow * 2.0))
    });
}

// ---- charts ----------------------------------------------------------------------

fn counter(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let from = e.values.first().copied().unwrap_or(0.0);
    let to = e.values.get(1).copied().unwrap_or(from);
    let p = ease(Ease::EaseOut, (t / (d * 0.7).max(0.1)).clamp(0.0, 1.0));
    let (fade_in, fade_out) = in_out(t, d, 0.25, 0.35);
    let alpha = fade_in.min(fade_out);
    let pop = 0.85 + 0.15 * ease_out_back(fade_in);
    let v = from + (to - from) * p;
    let mut text = fmt_number(v);
    if !e.subtitle.is_empty() {
        text = format!("{}{}", e.subtitle, text); // prefix such as "$"
    }
    cv.text(ctx, &text, &e.font, 230.0 * u * pop, e.color, w / 2.0, h * 0.47, 0.5, 0.5, alpha);
    cv.text(ctx, &e.title, &e.font, 64.0 * u, e.accent, w / 2.0, h * 0.62, 0.5, 0.5, alpha);
}

fn chart_frame(e: &ElementContent, t: f32, d: f32) -> (f32, usize) {
    let (fi, fo) = in_out(t, d, 0.3, 0.35);
    (fi.min(fo), e.values.len().min(e.labels.len().max(e.values.len())).max(1))
}

fn bars(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32, horizontal: bool) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let (alpha, n) = chart_frame(e, t, d);
    let max = e.values.iter().cloned().fold(1e-6f32, f32::max);
    cv.text(ctx, &e.title, &e.font, 64.0 * u, e.color, w / 2.0, h * 0.16, 0.5, 0.5, alpha);
    let (x0, x1, y0, y1) = (w * 0.24, w * 0.8, h * 0.26, h * 0.82);
    for i in 0..n {
        let v = e.values.get(i).copied().unwrap_or(0.0);
        let label = e.labels.get(i).cloned().unwrap_or_default();
        let grow = ease(Ease::EaseOut, ((t - 0.25 - i as f32 * 0.18) / 0.8).clamp(0.0, 1.0));
        let col = with_alpha(palette(i, e.accent), alpha);
        let shown = fmt_number(v * grow);
        if horizontal {
            let slot = (y1 - y0) / n as f32;
            let (by0, by1) = (y0 + slot * i as f32 + slot * 0.18, y0 + slot * (i as f32 + 1.0) - slot * 0.18);
            let len = (x1 - x0) * (v / max) * grow;
            cv.rrect(x0, by0, x0 + len.max(1.0), by1, (by1 - by0) * 0.18, col);
            cv.text(ctx, &label, &e.font, 46.0 * u, e.color, x0 - 24.0 * u, (by0 + by1) / 2.0, 1.0, 0.5, alpha);
            cv.text(ctx, &shown, &e.font, 44.0 * u, e.color, x0 + len + 18.0 * u, (by0 + by1) / 2.0, 0.0, 0.5, alpha * grow);
        } else {
            let (x0, x1) = (w * 0.2, w * 0.8);
            let slot = (x1 - x0) / n as f32;
            let (bx0, bx1) = (x0 + slot * i as f32 + slot * 0.2, x0 + slot * (i as f32 + 1.0) - slot * 0.2);
            let len = (y1 - y0 - 60.0 * u) * (v / max) * grow;
            cv.rrect(bx0, y1 - len.max(1.0), bx1, y1, (bx1 - bx0) * 0.08, col);
            cv.text(ctx, &label, &e.font, 44.0 * u, e.color, (bx0 + bx1) / 2.0, y1 + 16.0 * u, 0.5, 0.0, alpha);
            cv.text(ctx, &shown, &e.font, 44.0 * u, e.color, (bx0 + bx1) / 2.0, y1 - len - 12.0 * u, 0.5, 1.0, alpha * grow);
        }
    }
    // Baseline.
    let line = with_alpha(e.color, alpha * 0.7);
    if horizontal {
        cv.rrect(x0 - 2.0 * u, y0, x0 + 2.0 * u, y1, 0.0, line);
    } else {
        cv.rrect(w * 0.18, y1, w * 0.82, y1 + 3.0 * u, 0.0, line);
    }
}

fn pie(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let (alpha, n) = chart_frame(e, t, d);
    let total: f32 = e.values.iter().map(|v| v.max(0.0)).sum::<f32>().max(1e-6);
    let sweep = ease(Ease::EaseInOut, ((t - 0.2) / 1.2).clamp(0.0, 1.0)) * TAU;
    let (cx, cy, r) = (w * 0.38, h * 0.53, h * 0.3);
    cv.text(ctx, &e.title, &e.font, 64.0 * u, e.color, w / 2.0, h * 0.13, 0.5, 0.5, alpha);
    let mut a = 0.0;
    for i in 0..n {
        let v = e.values.get(i).copied().unwrap_or(0.0).max(0.0);
        let span = v / total * TAU;
        let (a0, a1) = (a, (a + span).min(sweep));
        cv.wedge(cx, cy, r, a0, a1, with_alpha(palette(i, e.accent), alpha));
        a += span;
        // Legend.
        let ly = h * 0.36 + i as f32 * 70.0 * u;
        let lx = w * 0.62;
        let shown = ((t - 0.3 - i as f32 * 0.15) / 0.4).clamp(0.0, 1.0);
        cv.rrect(lx, ly - 18.0 * u, lx + 36.0 * u, ly + 18.0 * u, 8.0 * u, with_alpha(palette(i, e.accent), alpha * shown));
        let label = format!("{}  {:.0}%", e.labels.get(i).cloned().unwrap_or_default(), v / total * 100.0);
        cv.text(ctx, &label, &e.font, 42.0 * u, e.color, lx + 56.0 * u, ly, 0.0, 0.5, alpha * shown);
    }
    // Donut hole for a modern look.
    cv.circle(cx, cy, r * 0.45, [0, 0, 0, 0]);
    let hole = r * 0.45;
    let w_ = cv.img.w;
    let stride = w_ as usize * 4;
    for y in ((cy - hole) as usize)..((cy + hole) as usize + 1).min(cv.img.h as usize) {
        for x in ((cx - hole) as usize)..((cx + hole) as usize + 1).min(w_ as usize) {
            let dd = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
            let k = (hole - dd + 0.5).clamp(0.0, 1.0);
            let o = y * stride + x * 4 + 3;
            cv.img.data[o] = (cv.img.data[o] as f32 * (1.0 - k)) as u8;
        }
    }
}

fn line_chart(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let (alpha, _) = chart_frame(e, t, d);
    let n = e.values.len();
    if n < 2 {
        return;
    }
    let max = e.values.iter().cloned().fold(f32::MIN, f32::max);
    let min = e.values.iter().cloned().fold(f32::MAX, f32::min).min(0.0);
    let (x0, x1, y0, y1) = (w * 0.16, w * 0.86, h * 0.26, h * 0.78);
    cv.text(ctx, &e.title, &e.font, 64.0 * u, e.color, w / 2.0, h * 0.14, 0.5, 0.5, alpha);
    let grid = with_alpha(e.color, alpha * 0.18);
    for k in 0..=4 {
        let y = y0 + (y1 - y0) * k as f32 / 4.0;
        cv.rrect(x0, y - 1.0 * u, x1, y + 1.0 * u, 0.0, grid);
    }
    let pts: Vec<(f32, f32)> = e
        .values
        .iter()
        .enumerate()
        .map(|(i, v)| (x0 + (x1 - x0) * i as f32 / (n - 1) as f32, y1 - (y1 - y0) * (v - min) / (max - min).max(1e-6)))
        .collect();
    let p = ease(Ease::EaseInOut, ((t - 0.2) / 1.6).clamp(0.0, 1.0));
    cv.stroke(&pts, 9.0 * u, with_alpha(e.accent, alpha), p);
    for (i, pt) in pts.iter().enumerate() {
        let at = i as f32 / (n - 1) as f32;
        if at <= p + 1e-3 {
            cv.circle(pt.0, pt.1, 13.0 * u, with_alpha(e.color, alpha));
            cv.circle(pt.0, pt.1, 7.0 * u, with_alpha(e.accent, alpha));
        }
        if let Some(l) = e.labels.get(i) {
            cv.text(ctx, l, &e.font, 38.0 * u, e.color, pt.0, y1 + 20.0 * u, 0.5, 0.0, alpha * 0.85);
        }
    }
    if p >= 0.999 {
        let last = pts[n - 1];
        cv.text(ctx, &fmt_number(e.values[n - 1]), &e.font, 48.0 * u, e.accent, last.0, last.1 - 24.0 * u, 0.5, 1.0, alpha);
    }
}

fn progress(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let (fi, fo) = in_out(t, d, 0.3, 0.3);
    let alpha = fi.min(fo);
    let target = e.values.first().copied().unwrap_or(100.0).clamp(0.0, 100.0) / 100.0;
    let p = ease(Ease::EaseInOut, ((t - 0.2) / (d * 0.75 - 0.2).max(0.2)).clamp(0.0, 1.0)) * target;
    let (x0, x1, yc, th) = (w * 0.22, w * 0.78, h * 0.55, 46.0 * u);
    cv.text(ctx, &e.title, &e.font, 56.0 * u, e.color, x0, yc - th - 18.0 * u, 0.0, 1.0, alpha);
    cv.text(ctx, &format!("{:.0}%", p * 100.0), &e.font, 56.0 * u, e.color, x1, yc - th - 18.0 * u, 1.0, 1.0, alpha);
    cv.rrect(x0, yc - th / 2.0, x1, yc + th / 2.0, th / 2.0, with_alpha(e.color, alpha * 0.22));
    if p > 0.0 {
        cv.rrect(x0, yc - th / 2.0, x0 + (x1 - x0) * p.max(0.04), yc + th / 2.0, th / 2.0, with_alpha(e.accent, alpha));
    }
}

// ---- overlays ----------------------------------------------------------------------

fn lower_third(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32, location: bool) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let (fi, fo) = in_out(t, d, 0.7, 0.45);
    let k = ease(Ease::EaseOut, fi.min(fo));
    let x0 = w * 0.07;
    let yb = h * 0.84;
    let dark = [20, 20, 26, 255];
    let title_px = 62.0 * u;
    let sub_px = 40.0 * u;
    let tw = ctx.text(&e.title, &e.font, title_px, dark).map(|i| i.w as f32).unwrap_or(300.0 * u);
    let sw = ctx.text(&e.subtitle, &e.font, sub_px, e.color).map(|i| i.w as f32).unwrap_or(0.0);
    let icon = if location { 70.0 * u } else { 0.0 };
    let pw = tw.max(sw) + 70.0 * u + icon;
    // Accent bar leads, panel wipes open behind it.
    let bar_h = 150.0 * u;
    let bar_k = ease(Ease::EaseOut, (k * 1.6).min(1.0));
    cv.rrect(x0, yb - bar_h * bar_k, x0 + 12.0 * u, yb, 4.0 * u, e.accent);
    let open = ease(Ease::EaseOut, ((k - 0.2) / 0.8).clamp(0.0, 1.0));
    if open > 0.0 {
        let px1 = x0 + 12.0 * u + pw * open;
        cv.rrect(x0 + 12.0 * u, yb - 150.0 * u, px1, yb - 62.0 * u, 0.0, e.color);
        cv.rrect(x0 + 12.0 * u, yb - 62.0 * u, (x0 + 12.0 * u + (sw + 50.0 * u + icon) * open).min(px1), yb, 0.0, with_alpha(dark, 0.85 * e.color[3] as f32 / 255.0));
        let ta = ((open - 0.5) * 2.0).clamp(0.0, 1.0);
        let tx = x0 + 40.0 * u + icon;
        if location {
            // Map pin.
            let (pcx, pcy) = (x0 + 58.0 * u, yb - 112.0 * u);
            cv.circle(pcx, pcy, 22.0 * u, with_alpha(e.accent, ta));
            cv.poly(&[(pcx - 19.0 * u, pcy + 10.0 * u), (pcx + 19.0 * u, pcy + 10.0 * u), (pcx, pcy + 44.0 * u)], with_alpha(e.accent, ta));
            cv.circle(pcx, pcy, 8.0 * u, with_alpha(e.color, ta));
        }
        cv.text(ctx, &e.title, &e.font, title_px, dark, tx, yb - 106.0 * u, 0.0, 0.5, ta);
        cv.text(ctx, &e.subtitle, &e.font, sub_px, e.color, tx, yb - 31.0 * u, 0.0, 0.5, ta);
    }
}

fn callout(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let (fi, fo) = in_out(t, d, 0.45, 0.3);
    let s = ease_out_back(fi) * fo;
    if s <= 0.01 {
        return;
    }
    let px = 64.0 * u * s;
    let (tw, th) = ctx.text(&e.title, &e.font, px, e.accent).map(|i| (i.w as f32, i.h as f32)).unwrap_or((300.0 * u, 80.0 * u));
    // Wiggle: a little bob and sway on a loop.
    let bob = (t * 5.0).sin() * 8.0 * u * s;
    let sway = (t * 3.3).sin() * 10.0 * u * s;
    let (cx, cy) = (w * 0.5 + sway, h * 0.42 + bob);
    let (bw, bh) = (tw + 80.0 * u * s, th + 50.0 * u * s);
    let shadow = [0, 0, 0, 70];
    cv.rrect(cx - bw / 2.0 + 8.0 * u, cy - bh / 2.0 + 10.0 * u, cx + bw / 2.0 + 8.0 * u, cy + bh / 2.0 + 10.0 * u, 30.0 * u * s, shadow);
    cv.rrect(cx - bw / 2.0, cy - bh / 2.0, cx + bw / 2.0, cy + bh / 2.0, 30.0 * u * s, e.color);
    let tail = [(cx - 40.0 * u * s, cy + bh / 2.0 - 2.0), (cx + 10.0 * u * s, cy + bh / 2.0 - 2.0), (cx - 60.0 * u * s, cy + bh / 2.0 + 70.0 * u * s)];
    cv.poly(&tail, e.color);
    cv.text(ctx, &e.title, &e.font, px, e.accent, cx, cy, 0.5, 0.5, 1.0);
}

fn subscribe(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let (fi, fo) = in_out(t, d, 0.4, 0.35);
    let s = ease_out_back(fi) * fo;
    if s <= 0.01 {
        return;
    }
    let click_at = (d * 0.45).max(0.8);
    let clicked = t >= click_at;
    // Press: quick squash at the click.
    let press = if (t - click_at).abs() < 0.12 { 0.92 } else { 1.0 };
    let label = if clicked && !e.subtitle.is_empty() { &e.subtitle } else { &e.title };
    let color = if clicked { e.accent } else { e.color };
    let px = 54.0 * u * s * press;
    let tw = ctx.text(label, &e.font, px, [255, 255, 255, 255]).map(|i| i.w as f32).unwrap_or(300.0 * u);
    let (cx, cy) = (w * 0.5, h * 0.78);
    let (bw, bh) = (tw + 90.0 * u * s, 96.0 * u * s * press);
    cv.rrect(cx - bw / 2.0, cy - bh / 2.0, cx + bw / 2.0, cy + bh / 2.0, bh / 2.0, color);
    cv.text(ctx, label, &e.font, px, [255, 255, 255, 255], cx, cy, 0.5, 0.5, 1.0);
    // Pointer glides in, clicks, glides out.
    let arrive = ease(Ease::EaseOut, ((t - (click_at - 0.7)) / 0.6).clamp(0.0, 1.0));
    let leave = ease(Ease::EaseIn, ((t - click_at - 0.4) / 0.5).clamp(0.0, 1.0));
    let (tx, ty) = (cx + bw * 0.25, cy + bh * 0.15);
    let (px0, py0) = (w * 0.85, h * 1.05);
    let (mx, my) = (px0 + (tx - px0) * arrive + leave * w * 0.2, py0 + (ty - py0) * arrive + leave * h * 0.2);
    if arrive > 0.0 && leave < 1.0 {
        let k = 1.6 * u;
        let arrow = [(0.0, 0.0), (0.0, 34.0), (9.0, 26.0), (16.0, 41.0), (23.0, 38.0), (16.0, 24.0), (28.0, 24.0)];
        let outline: Vec<(f32, f32)> = arrow.iter().map(|(x, y)| (mx + x * k, my + y * k)).collect();
        // Arrow drawn as two convex parts with a dark outline.
        let head = [outline[0], outline[1], outline[2], outline[5], outline[6]];
        let shaft = [outline[2], outline[3], outline[4], outline[5]];
        let grow = |p: &[(f32, f32)], g: f32| -> Vec<(f32, f32)> {
            let (sx, sy) = p.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
            let (cx, cy) = (sx / p.len() as f32, sy / p.len() as f32);
            p.iter().map(|(x, y)| (cx + (x - cx) * g, cy + (y - cy) * g)).collect()
        };
        cv.poly(&grow(&head, 1.18), [0, 0, 0, 255]);
        cv.poly(&grow(&shaft, 1.3), [0, 0, 0, 255]);
        cv.poly(&head, [255, 255, 255, 255]);
        cv.poly(&shaft, [255, 255, 255, 255]);
    }
}

fn chat(cv: &mut Cv, ctx: &mut Ctx, e: &ElementContent, t: f32, d: f32) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let n = e.labels.len().max(1);
    let step = ((d - 0.6) / n as f32).clamp(0.3, 1.4);
    let (_, fo) = in_out(t, d, 0.1, 0.35);
    let px = 46.0 * u;
    let mut y = h * 0.2;
    for (i, msg) in e.labels.iter().enumerate() {
        let appear = (t - 0.2 - i as f32 * step) / 0.35;
        if appear <= 0.0 {
            break;
        }
        let s = ease_out_back(appear.clamp(0.0, 1.0));
        let mine = i % 2 == 1;
        let (bg, fg) = if mine { (e.accent, [255, 255, 255, 255]) } else { (e.color, [20, 20, 26, 255]) };
        let (tw, th) = ctx.text(msg, &e.font, px, fg).map(|i| (i.w as f32, i.h as f32)).unwrap_or((200.0 * u, 60.0 * u));
        let (bw, bh) = ((tw + 56.0 * u) * s, (th + 30.0 * u) * s);
        let x = if mine { w * 0.8 - bw } else { w * 0.2 };
        let a = fo;
        cv.rrect(x, y, x + bw, y + bh, 34.0 * u * s, with_alpha(bg, a));
        if s > 0.7 {
            cv.text(ctx, msg, &e.font, px, fg, x + bw / 2.0, y + bh / 2.0, 0.5, 0.5, a * ((s - 0.7) / 0.3).min(1.0));
        }
        y += th + 30.0 * u + 26.0 * u;
    }
}

fn speed_lines(cv: &mut Cv, e: &ElementContent, t: f32) {
    let (w, h) = cv.dims();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let rmax = w.hypot(h) / 2.0;
    let frame = (t * 12.0) as u32; // redraw 12 times a second, anime style
    let c = e.color;
    for k in 0..90u32 {
        let r = |s: u32| crate::effects::rnd(k, s, frame + 4000);
        let ang = (k as f32 + r(1) * 0.8) / 90.0 * TAU;
        let inner = rmax * (0.42 + 0.25 * r(2));
        let width = h * (0.004 + 0.01 * r(3));
        let (dx, dy) = (ang.cos(), ang.sin());
        let a = (cx + dx * inner, cy + dy * inner);
        let b = (cx + dx * rmax * 1.05, cy + dy * rmax * 1.05);
        // Tapered: draw as a thin triangle.
        let (nx, ny) = (-dy * width, dx * width);
        cv.poly(&[a, (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny)], with_alpha(c, 0.75 + 0.25 * r(4)));
    }
}

// ---- markers -------------------------------------------------------------------------

fn marker(cv: &mut Cv, e: &ElementContent, t: f32, d: f32) {
    let (w, h) = cv.dims();
    let u = h / 1080.0;
    let draw = (d * 0.35).clamp(0.3, 1.2);
    let p = ease(Ease::EaseInOut, (t / draw).clamp(0.0, 1.0));
    let (_, fo) = in_out(t, d, 0.1, 0.3);
    let c = with_alpha(e.color, fo);
    // Target box: centre of the frame, move/scale it with the clip transform.
    let (bx0, bx1, by0, by1) = (w * 0.3, w * 0.7, h * 0.43, h * 0.57);
    let (cx, cy) = ((bx0 + bx1) / 2.0, (by0 + by1) / 2.0);
    let line = 12.0 * u;
    use ElementKind::*;
    match e.kind {
        CircleMarker => {
            let (rx, ry) = ((bx1 - bx0) * 0.62, (by1 - by0) * 0.95);
            let pts: Vec<(f32, f32)> = (0..=120)
                .map(|i| {
                    let a = -2.4 + i as f32 / 120.0 * TAU * 1.12;
                    let wob = 1.0 + wobble(i, 31, 0.05);
                    (cx + a.cos() * rx * wob, cy + a.sin() * ry * wob + i as f32 * 0.12 * u)
                })
                .collect();
            cv.stroke(&pts, line, c, p);
        }
        Underline | StrikeThrough => {
            let y = if e.kind == Underline { by1 + 18.0 * u } else { cy };
            let pts: Vec<(f32, f32)> = (0..=40).map(|i| (bx0 - 10.0 * u + (bx1 - bx0 + 20.0 * u) * i as f32 / 40.0, y + wobble(i, 47, 6.0 * u))).collect();
            cv.stroke(&pts, line, c, p);
        }
        Highlighter => {
            let pts: Vec<(f32, f32)> = (0..=30).map(|i| (bx0 + (bx1 - bx0) * i as f32 / 30.0, cy + wobble(i, 53, 4.0 * u))).collect();
            cv.stroke(&pts, (by1 - by0) * 0.9, c, p);
        }
        CrossOut => {
            let a: Vec<(f32, f32)> = (0..=20).map(|i| (bx0 + (bx1 - bx0) * i as f32 / 20.0, by0 + (by1 - by0) * i as f32 / 20.0 + wobble(i, 61, 5.0 * u))).collect();
            let b: Vec<(f32, f32)> = (0..=20).map(|i| (bx1 - (bx1 - bx0) * i as f32 / 20.0, by0 + (by1 - by0) * i as f32 / 20.0 + wobble(i, 67, 5.0 * u))).collect();
            cv.stroke(&a, line, c, (p * 2.0).min(1.0));
            cv.stroke(&b, line, c, (p * 2.0 - 1.0).max(0.0));
        }
        Arrow => {
            // Curved arrow from lower-left towards the box centre.
            let (sx, sy) = (w * 0.18, h * 0.82);
            let (ex, ey) = (cx - (bx1 - bx0) * 0.1, by1 + 10.0 * u);
            let (qx, qy) = (sx + (ex - sx) * 0.15, ey - (sy - ey) * 0.1);
            let pts: Vec<(f32, f32)> = (0..=40)
                .map(|i| {
                    let s = i as f32 / 40.0;
                    let (a, b) = ((1.0 - s) * (1.0 - s), 2.0 * s * (1.0 - s));
                    (a * sx + b * qx + s * s * ex + wobble(i, 71, 2.0 * u), a * sy + b * qy + s * s * ey)
                })
                .collect();
            cv.stroke(&pts, line, c, p);
            if p > 0.92 {
                let k = ((p - 0.92) / 0.08).min(1.0);
                let (px, py) = pts[39];
                let (dx, dy) = (ex - px, ey - py);
                let l = dx.hypot(dy).max(1e-3);
                let (ux, uy) = (dx / l, dy / l);
                let hl = 50.0 * u * k;
                for side in [-1.0f32, 1.0] {
                    let (rx, ry) = (ux * 0.8 - uy * 0.6 * side, uy * 0.8 + ux * 0.6 * side);
                    cv.stroke(&[(ex, ey), (ex - rx * hl, ey - ry * hl)], line, c, 1.0);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_element_draws_something() {
        let mut fonts = FontRegistry::system();
        let mut cache = ElementCache::default();
        let have_fonts = !fonts.names().is_empty();
        for k in ElementKind::ALL {
            let e = ElementContent::new(k);
            let img = render(&e, 1.6, 4.0, 320, 180, &mut fonts, &mut cache);
            let painted = img.data.chunks(4).filter(|p| p[3] > 0).count();
            let needs_text = matches!(k, ElementKind::NumberCounter);
            if needs_text && !have_fonts {
                continue;
            }
            assert!(painted > 50, "{k:?} drew nothing ({painted} px)");
            if k.is_background() {
                assert!(img.data.chunks(4).all(|p| p[3] == 255), "{k:?} background must be opaque");
            }
        }
    }

    #[test]
    fn number_format() {
        assert_eq!(fmt_number(1234567.4), "1,234,567");
        assert_eq!(fmt_number(-999.0), "-999");
        assert_eq!(fmt_number(0.0), "0");
    }
}
