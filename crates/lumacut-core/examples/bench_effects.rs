//! Time each effect, transition and text style at preview resolution.
//! cargo run --release -p lumacut-core --example bench_effects [height]
use lumacut_core::text::FontRegistry;
use lumacut_core::*;
use std::sync::Arc;
use std::time::Instant;

struct Src(Arc<RgbaImage>);
impl FrameSource for Src {
    fn frame(&mut self, _: &MediaAsset, _: Id, _: f64, _: f64, _: u32, _: u32) -> Option<Arc<RgbaImage>> {
        Some(self.0.clone())
    }
}

fn main() {
    let h: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(360);
    let w = h * 16 / 9;
    let mut img = RgbaImage::new(w, h);
    for (i, p) in img.data.chunks_mut(4).enumerate() {
        let (x, y) = ((i as u32 % w) as u8, (i as u32 / w) as u8);
        p.copy_from_slice(&[x, y, x ^ y, 255]);
    }
    let base = img.clone();
    println!("effects at {w}x{h} (ms per frame):");
    for k in EffectKind::ALL {
        let e = Effect::new(k);
        let t0 = Instant::now();
        for i in 0..10 {
            let mut c = base.clone();
            effects::apply(&mut c, &e, i as f64 * 0.1);
        }
        println!("  {:<14} {:>6.1}", k.label(), t0.elapsed().as_secs_f64() * 100.0);
    }
    let mut p = Project::new("b", ProjectSettings::default());
    p.media.push(MediaAsset { id: 1, path: String::new(), name: String::new(), kind: MediaKind::Image, duration: 10.0, width: w, height: h, fps: 30.0, has_audio: false, has_video: true, proxy_path: None });
    p.next_id = 2;
    let a = edit::append_media(&mut p, 1).unwrap();
    let _ = a;
    let mut comp = Compositor::new(FontRegistry::system());
    let mut src = Src(Arc::new(base));
    println!("text styles (first frame / cached frame):");
    for st in presets::text_styles() {
        let mut q = p.clone();
        let id = edit::add_text(&mut q, st.content.clone(), 0.0, 4.0);
        st.apply_to(q.clip_mut(id).unwrap());
        let t0 = Instant::now();
        comp.render(&q, 0.2, w, h, &mut src);
        let first = t0.elapsed().as_secs_f64() * 1000.0;
        let t0 = Instant::now();
        comp.render(&q, 2.0, w, h, &mut src);
        comp.render(&q, 2.0, w, h, &mut src);
        let cached = t0.elapsed().as_secs_f64() * 500.0;
        println!("  {:<14} {:>6.1} {:>6.1}", st.id, first, cached);
    }
}
