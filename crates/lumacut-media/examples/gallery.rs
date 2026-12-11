//! Render contact sheets of every element, transition (mid-point), effect
//! and LUT look into PNGs, for visual review.
//!
//! cargo run -p lumacut-media --example gallery --release -- <out_dir>

use lumacut_core::text::FontRegistry;
use lumacut_core::*;
use std::sync::Arc;

const TW: u32 = 320;
const TH: u32 = 180;

fn scene(seed: u32) -> RgbaImage {
    let mut img = RgbaImage::new(TW, TH);
    for y in 0..TH {
        for x in 0..TW {
            let (fx, fy) = (x as f32 / TW as f32, y as f32 / TH as f32);
            let c = if seed == 0 {
                let sun = ((fx - 0.65) * 1.78).hypot(fy - 0.4) < 0.12;
                if sun {
                    [255, 235, 150]
                } else if fy > 0.6 {
                    [40, 50, (120.0 - 40.0 * fy) as u8]
                } else {
                    [(250.0 - 80.0 * fy) as u8, (150.0 - 60.0 * fy) as u8, (90.0 + 90.0 * fy) as u8]
                }
            } else {
                let stripe = ((fx * 8.0) as u32 + (fy * 5.0) as u32) % 2 == 0;
                if stripe { [30, 160, 200] } else { [20, 90, 150] }
            };
            let i = ((y * TW + x) * 4) as usize;
            img.data[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    img
}

struct Scenes(Arc<RgbaImage>, Arc<RgbaImage>);
impl FrameSource for Scenes {
    fn frame(&mut self, m: &MediaAsset, _: Id, _: f64, _: f64, _: u32, _: u32) -> Option<Arc<RgbaImage>> {
        Some(if m.id == 1 { self.0.clone() } else { self.1.clone() })
    }
}

fn sheet(tiles: &[RgbaImage], cols: u32) -> RgbaImage {
    let rows = (tiles.len() as u32).div_ceil(cols);
    let mut out = RgbaImage::new(cols * (TW + 4), rows * (TH + 4));
    out.data.fill(40);
    for (k, t) in tiles.iter().enumerate() {
        let (cx, cy) = ((k as u32 % cols) * (TW + 4), (k as u32 / cols) * (TH + 4));
        for y in 0..TH {
            for x in 0..TW {
                let s = ((y * TW + x) * 4) as usize;
                let d = (((cy + y) * out.w + cx + x) * 4) as usize;
                let a = t.data[s + 3] as f32 / 255.0;
                for c in 0..3 {
                    out.data[d + c] = (t.data[s + c] as f32 * a + 40.0 * (1.0 - a)) as u8;
                }
                out.data[d + 3] = 255;
            }
        }
    }
    out
}

fn save(img: &RgbaImage, path: &std::path::Path) {
    let png = lumacut_media::ffmpeg::encode_png(img.w, img.h, &img.data).expect("png");
    std::fs::write(path, png).unwrap();
    println!("wrote {}", path.display());
}

fn project_with(kind: Option<TransitionKind>) -> Project {
    let mut p = Project::new("g", ProjectSettings { width: TW, height: TH, ..Default::default() });
    for id in [1u64, 2] {
        p.media.push(MediaAsset {
            id,
            path: String::new(),
            name: String::new(),
            kind: MediaKind::Image,
            duration: 10.0,
            width: TW,
            height: TH,
            fps: 30.0,
            has_audio: false,
            has_video: true,
            proxy_path: None,
        });
    }
    p.next_id = 10;
    let a = Clip::new(3, "a", 0.0, 2.0, ClipContent::Media { media_id: 1, in_point: 0.0 });
    let mut b = Clip::new(4, "b", 2.0, 2.0, ClipContent::Media { media_id: 2, in_point: 0.0 });
    b.transition_in = kind.map(|kind| Transition { kind, duration: 1.0 });
    p.tracks[0].clips = vec![a, b];
    p
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out).unwrap();
    let mut fonts = FontRegistry::system();
    let mut comp = Compositor::new(fonts.clone());
    let mut src = Scenes(Arc::new(scene(0)), Arc::new(scene(1)));

    // Elements over the first scene.
    let mut cache = lumacut_core::elements::ElementCache::default();
    let tiles: Vec<RgbaImage> = ElementKind::ALL
        .iter()
        .map(|k| {
            let el = lumacut_core::elements::render(&ElementContent::new(*k), 2.4, 4.0, TW, TH, &mut fonts, &mut cache);
            let mut base = scene(0);
            for (d, s) in base.data.chunks_mut(4).zip(el.data.chunks(4)) {
                let a = s[3] as f32 / 255.0;
                for c in 0..3 {
                    d[c] = (s[c] as f32 * a + d[c] as f32 * 0.5 * (1.0 - a)) as u8;
                }
            }
            base
        })
        .collect();
    save(&sheet(&tiles, 5), &out.join("elements.png"));

    // New transitions at 25 / 50 / 75 %.
    let new = [
        TransitionKind::BlurSlide, TransitionKind::PageFlip, TransitionKind::Crosswarp, TransitionKind::CrossZoom, TransitionKind::Cube,
        TransitionKind::DreamyZoom, TransitionKind::FilmBurn, TransitionKind::Flip, TransitionKind::LinearBlur, TransitionKind::Ripple,
        TransitionKind::Swap, TransitionKind::ZoomBlur, TransitionKind::ZoomInOut,
    ];
    let mut tiles = Vec::new();
    for k in new {
        let p = project_with(Some(k));
        for ph in [0.25, 0.5, 0.75] {
            tiles.push(comp.render(&p, 1.0 + ph, TW, TH, &mut src));
        }
    }
    save(&sheet(&tiles, 6), &out.join("transitions.png"));

    // Effects on clip "a".
    let mut tiles = Vec::new();
    for k in EffectKind::ALL.iter().filter(|k| !k.is_motion()) {
        let mut p = project_with(None);
        p.tracks[0].clips.truncate(1);
        let mut e = Effect::new(*k);
        e.intensity = e.intensity.max(0.7);
        if k.needs_transparency() {
            // Show shadows on text over the scene.
            let id = edit::add_text(&mut p, TextContent { text: k.label().into(), size: 220.0, shadow: false, ..Default::default() }, 0.0, 2.0);
            p.clip_mut(id).unwrap().effects.push(e);
        } else {
            p.tracks[0].clips[0].effects.push(e);
        }
        tiles.push(comp.render(&p, 1.0, TW, TH, &mut src));
    }
    save(&sheet(&tiles, 6), &out.join("effects.png"));

    // LUT looks.
    let mut tiles = Vec::new();
    for look in LutLook::ALL {
        let mut img = scene(0);
        lumacut_core::lut::builtin(look).apply(&mut img, 1.0);
        tiles.push(img);
    }
    save(&sheet(&tiles, 6), &out.join("luts.png"));
}
