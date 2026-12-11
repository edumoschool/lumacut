//! Build a demo `.lcp` project from media files, exercising transitions,
//! text animations, keyframes, filters and a music track.
//!
//! Usage: cargo run -p lumacut-media --example demo_project -- <out.lcp> <video1> <video2> <image> <music>

use lumacut_core::*;
use lumacut_media::probe;
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() == 5, "usage: demo_project <out.lcp> <video1> <video2> <image> <music>");
    let mut p = Project::new("Demo project", ProjectSettings::default());
    let mut ids = Vec::new();
    for path in &args[1..] {
        let id = p.alloc_id();
        p.media.push(probe::asset_from_path(id, Path::new(path))?);
        ids.push(id);
    }
    let (v1, v2, img, music) = (ids[0], ids[1], ids[2], ids[3]);

    let a = edit::append_media(&mut p, v1).unwrap();
    let b = edit::append_media(&mut p, v2).unwrap();
    let c = edit::append_media(&mut p, img).unwrap();
    p.clip_mut(b).unwrap().transition_in = Some(Transition { kind: TransitionKind::Dissolve, duration: 1.0 });
    p.clip_mut(b).unwrap().filter = FilterPreset::Cinematic;
    {
        let ci = p.clip_mut(c).unwrap();
        ci.transition_in = Some(Transition { kind: TransitionKind::WipeRight, duration: 0.8 });
        // Ken Burns: slow zoom + drift via keyframes.
        anim::set_key(&mut ci.transform.scale, 0.0, 1.0);
        anim::set_key(&mut ci.transform.scale, 5.0, 1.35);
        anim::set_key(&mut ci.transform.x, 0.0, 0.0);
        anim::set_key(&mut ci.transform.x, 5.0, -0.08);
    }
    p.clip_mut(a).unwrap().audio_fade_in = 0.5;

    let t = edit::add_text(
        &mut p,
        TextContent { text: "LUMACUT".into(), font: "Impact".into(), size: 180.0, outline_width: 6.0, ..Default::default() },
        0.5,
        3.5,
    );
    p.clip_mut(t).unwrap().anim_in = Some(Animation { kind: AnimKind::Pop, duration: 0.5 });
    p.clip_mut(t).unwrap().anim_out = Some(Animation { kind: AnimKind::Fade, duration: 0.5 });
    let s = edit::add_text(
        &mut p,
        TextContent {
            text: "Native Rust video editing".into(),
            font: "Segoe UI Bold".into(),
            size: 56.0,
            shadow: false,
            background: Some([0, 0, 0, 170]),
            ..Default::default()
        },
        13.0,
        5.0,
    );
    p.clip_mut(s).unwrap().transform.y.value = 0.38;
    p.clip_mut(s).unwrap().anim_in = Some(Animation { kind: AnimKind::Typewriter, duration: 1.5 });

    let audio_track = edit::first_track_of(&p, TrackKind::Audio);
    let m = edit::add_media(&mut p, music, 0.0, audio_track).unwrap();
    let total = p.duration();
    edit::trim_end(&mut p, m, total);
    p.clip_mut(m).unwrap().volume = 0.5;
    p.clip_mut(m).unwrap().audio_fade_out = 2.0;

    std::fs::write(&args[0], p.to_json()?)?;
    println!("wrote {} ({:.1}s)", args[0], p.duration());
    Ok(())
}
