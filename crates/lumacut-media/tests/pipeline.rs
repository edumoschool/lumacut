//! End-to-end test against the real FFmpeg binary: generate media, probe,
//! decode, mix and export a small project. Skipped if FFmpeg is missing.

use lumacut_core::{edit, text::FontRegistry, Compositor, Project, ProjectSettings, TextContent, Transition, TransitionKind};
use lumacut_media::{assets, ffmpeg, probe, AudioMixer, DecodeOptions, MediaFrameSource};
use std::path::PathBuf;
use std::time::Duration;

fn tmpdir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("lumacut-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn make_clip(dir: &PathBuf, name: &str, color: &str, secs: u32) -> PathBuf {
    let out = dir.join(name);
    let st = ffmpeg::ffmpeg()
        .args(["-y", "-f", "lavfi", "-i", &format!("color=c={color}:s=320x180:r=25:d={secs}")])
        .args(["-f", "lavfi", "-i", &format!("sine=frequency=440:duration={secs}")])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(&out)
        .status()
        .unwrap();
    assert!(st.success());
    out
}

#[test]
fn full_pipeline() {
    if !ffmpeg::available() {
        eprintln!("ffmpeg not found; skipping");
        return;
    }
    let dir = tmpdir();
    let red = make_clip(&dir, "red.mp4", "red", 2);
    let blue = make_clip(&dir, "blue.mp4", "blue", 2);

    let mut p = Project::new("test", ProjectSettings { width: 320, height: 180, fps: 25.0, ..Default::default() });
    let id_r = p.alloc_id();
    let ma = probe::asset_from_path(id_r, &red).unwrap();
    assert!(ma.has_audio && ma.has_video && (ma.duration - 2.0).abs() < 0.1, "{ma:?}");
    assert_eq!((ma.width, ma.height), (320, 180));
    p.media.push(ma.clone());
    let id_b = p.alloc_id();
    p.media.push(probe::asset_from_path(id_b, &blue).unwrap());

    let _c1 = edit::append_media(&mut p, id_r).unwrap();
    let c2 = edit::append_media(&mut p, id_b).unwrap();
    p.clip_mut(c2).unwrap().transition_in = Some(Transition { kind: TransitionKind::Dissolve, duration: 0.5 });
    edit::add_text(&mut p, TextContent { text: "Hello".into(), ..Default::default() }, 0.5, 1.0);

    // Decode + composite.
    let mut src = MediaFrameSource::new(DecodeOptions::export(25.0));
    let mut comp = Compositor::new(FontRegistry::system());
    let f = comp.render(&p, 0.2, 320, 180, &mut src);
    let px = f.pixel(10, 10);
    assert!(px[0] > 200 && px[2] < 60, "expected red, got {px:?}");
    let f = comp.render(&p, 3.0, 320, 180, &mut src);
    let px = f.pixel(10, 10);
    assert!(px[2] > 200 && px[0] < 60, "expected blue, got {px:?}");
    // Mid-transition is a mix.
    let f = comp.render(&p, 1.75, 320, 180, &mut src);
    let px = f.pixel(10, 10);
    assert!(px[0] > 60 && px[2] > 60, "expected purple-ish, got {px:?}");

    // Audio mix produces a non-silent signal.
    let mut mixer = AudioMixer::new(48_000, Duration::from_secs(10));
    mixer.set_project(&p);
    let mut buf = vec![0f32; 4800 * 2];
    mixer.mix(48_000 / 2, &mut buf);
    let peak = buf.iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.05, "audio peak {peak}");

    // Thumbnails + waveform.
    let fs = assets::filmstrip(&ma, 10).unwrap();
    assert!(!fs.frames.is_empty());
    let wf = assets::waveform(&ma.path).unwrap();
    assert!(wf.len() > 50);

    // Export.
    let out = dir.join("out.mp4");
    let settings = lumacut_media::ExportSettings {
        path: out.clone(),
        width: 320,
        height: 180,
        fps: 25.0,
        format: lumacut_media::ExportFormat::Mp4H264,
        quality: lumacut_media::Quality::Medium,
        speed: lumacut_media::Speed::Fastest,
        h264_encoder: "libx264".into(),
        audio_bitrate_k: 128,
        hwaccel_decode: false,
        range: None,
    };
    let st = lumacut_media::start_export(p.clone(), settings, FontRegistry::system());
    let t0 = std::time::Instant::now();
    while !st.is_done() {
        assert!(t0.elapsed().as_secs() < 120, "export timed out");
        std::thread::sleep(Duration::from_millis(50));
    }
    let res = st.result.lock().clone().unwrap();
    assert!(res.is_ok(), "{res:?}");
    let info = probe::probe(&out).unwrap();
    assert!(info.has_audio && info.has_video);
    // Transitions pre-roll the incoming clip; they do not shorten the timeline.
    assert!((info.duration - 4.0).abs() < 0.2, "duration {}", info.duration);
    let _ = std::fs::remove_dir_all(&dir);
}
