//! Built-in sound effects, synthesized in code (no third-party recordings):
//! whooshes, risers, UI clicks, cartoon pops and so on. Each sound renders
//! to 48 kHz stereo PCM deterministically and can be written as a WAV file.

use std::f32::consts::{PI, TAU};

pub const RATE: u32 = 48_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SfxKind {
    Whoosh,
    SwooshFast,
    Riser,
    Impact,
    Boom,
    Pop,
    Click,
    Ding,
    Chime,
    Notification,
    Error,
    Coin,
    Laser,
    Glitch,
    Shutter,
    PageTurn,
    RecordScratch,
    Typing,
    Heartbeat,
    Boing,
    FailHorn,
    Drumroll,
}

impl SfxKind {
    pub const ALL: [SfxKind; 22] = [
        SfxKind::Whoosh,
        SfxKind::SwooshFast,
        SfxKind::Riser,
        SfxKind::Impact,
        SfxKind::Boom,
        SfxKind::Pop,
        SfxKind::Click,
        SfxKind::Ding,
        SfxKind::Chime,
        SfxKind::Notification,
        SfxKind::Error,
        SfxKind::Coin,
        SfxKind::Laser,
        SfxKind::Glitch,
        SfxKind::Shutter,
        SfxKind::PageTurn,
        SfxKind::RecordScratch,
        SfxKind::Typing,
        SfxKind::Heartbeat,
        SfxKind::Boing,
        SfxKind::FailHorn,
        SfxKind::Drumroll,
    ];

    pub fn label(self) -> &'static str {
        use SfxKind::*;
        match self {
            Whoosh => "Whoosh",
            SwooshFast => "Fast Swoosh",
            Riser => "Riser",
            Impact => "Impact",
            Boom => "Boom",
            Pop => "Pop",
            Click => "Click",
            Ding => "Ding",
            Chime => "Success Chime",
            Notification => "Notification",
            Error => "Error Buzz",
            Coin => "Coin",
            Laser => "Laser",
            Glitch => "Glitch",
            Shutter => "Camera Shutter",
            PageTurn => "Page Turn",
            RecordScratch => "Record Scratch",
            Typing => "Typing",
            Heartbeat => "Heartbeat",
            Boing => "Boing",
            FailHorn => "Fail Horn",
            Drumroll => "Drumroll",
        }
    }

    pub fn description(self) -> &'static str {
        use SfxKind::*;
        match self {
            Whoosh => "Airy whoosh for transitions",
            SwooshFast => "Short sharp swipe",
            Riser => "Tension build-up before a reveal",
            Impact => "Punchy hit for titles and cuts",
            Boom => "Deep cinematic boom",
            Pop => "Bubbly pop for stickers and text",
            Click => "UI / mouse click",
            Ding => "Bright bell ding",
            Chime => "Rising success arpeggio",
            Notification => "Two-tone message alert",
            Error => "Wrong-answer buzzer",
            Coin => "Retro game coin pickup",
            Laser => "Sci-fi laser zap",
            Glitch => "Digital glitch stutter",
            Shutter => "Camera shutter snap",
            PageTurn => "Paper page flip",
            RecordScratch => "Vinyl record scratch",
            Typing => "Keyboard typing burst",
            Heartbeat => "Two heartbeats",
            Boing => "Cartoon spring boing",
            FailHorn => "Sad descending trombone",
            Drumroll => "Snare drumroll with a crash",
        }
    }

    /// File-name friendly id (`record_scratch`).
    pub fn id(self) -> String {
        let s = format!("{self:?}");
        let mut out = String::new();
        for (i, ch) in s.chars().enumerate() {
            if ch.is_uppercase() && i > 0 {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        }
        out
    }

    pub fn duration(self) -> f32 {
        use SfxKind::*;
        match self {
            Whoosh => 0.9,
            SwooshFast => 0.4,
            Riser => 3.0,
            Impact => 1.2,
            Boom => 2.5,
            Pop => 0.25,
            Click => 0.08,
            Ding => 1.6,
            Chime => 1.5,
            Notification => 0.7,
            Error => 0.6,
            Coin => 0.6,
            Laser => 0.45,
            Glitch => 0.7,
            Shutter => 0.3,
            PageTurn => 0.6,
            RecordScratch => 0.7,
            Typing => 1.4,
            Heartbeat => 1.6,
            Boing => 0.8,
            FailHorn => 2.2,
            Drumroll => 2.8,
        }
    }
}

// ---------------------------------------------------------------------------
// Synth helpers
// ---------------------------------------------------------------------------

struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        // xorshift32
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// State-variable filter (Chamberlin); returns (low, band, high).
#[derive(Default)]
struct Svf {
    low: f32,
    band: f32,
}
impl Svf {
    fn run(&mut self, x: f32, cutoff: f32, q: f32) -> (f32, f32, f32) {
        let f = 2.0 * (PI * (cutoff / RATE as f32).min(0.24)).sin();
        let damp = 1.0 / q.max(0.5);
        self.low += f * self.band;
        let high = x - self.low - damp * self.band;
        self.band += f * high;
        (self.low, self.band, high)
    }
}

fn env_ad(t: f32, attack: f32, decay: f32) -> f32 {
    if t < attack {
        t / attack.max(1e-4)
    } else {
        (-(t - attack) / decay.max(1e-4)).exp()
    }
}

/// Phase-accumulating oscillator.
#[derive(Default)]
struct Osc(f32);
impl Osc {
    fn sine(&mut self, hz: f32) -> f32 {
        self.0 = (self.0 + hz / RATE as f32).fract();
        (self.0 * TAU).sin()
    }
    fn square(&mut self, hz: f32) -> f32 {
        self.0 = (self.0 + hz / RATE as f32).fract();
        if self.0 < 0.5 { 1.0 } else { -1.0 }
    }
    fn saw(&mut self, hz: f32) -> f32 {
        self.0 = (self.0 + hz / RATE as f32).fract();
        self.0 * 2.0 - 1.0
    }
}

fn bell(t: f32, hz: f32, decay: f32) -> f32 {
    // Inharmonic partials give a metallic bell.
    let parts = [(1.0, 1.0), (2.76, 0.45), (5.4, 0.25), (8.93, 0.12)];
    let mut s = 0.0;
    for (k, (m, a)) in parts.iter().enumerate() {
        s += (TAU * hz * m * t).sin() * a * (-t / (decay / (1.0 + k as f32 * 0.8))).exp();
    }
    s * env_ad(t, 0.002, 10.0)
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

/// Render a sound as interleaved stereo f32 samples at [`RATE`].
pub fn render(kind: SfxKind) -> Vec<f32> {
    let n = (kind.duration() * RATE as f32) as usize;
    let mut mono = vec![0f32; n];
    let mut pan = vec![0f32; n]; // -1 left .. 1 right
    let mut nz = Noise(0x9E37_79B9 ^ (kind as u32 + 1).wrapping_mul(0x85EB_CA6B));
    let mut f1 = Svf::default();
    let mut f2 = Svf::default();
    let (mut o1, mut o2) = (Osc::default(), Osc::default());
    let sr = RATE as f32;
    let dur = kind.duration();
    use SfxKind::*;
    for (i, out) in mono.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let p = t / dur;
        let v = match kind {
            Whoosh | SwooshFast => {
                let shape = (PI * p).sin().powf(if kind == Whoosh { 1.6 } else { 2.5 });
                let cut = 300.0 + 3500.0 * (PI * p).sin().powi(2);
                pan[i] = (p * 2.0 - 1.0) * 0.8;
                f1.run(nz.next(), cut, 2.5).1 * shape * 1.6
            }
            Riser => {
                let cut = 200.0 * (40.0f32).powf(p);
                let noise = f1.run(nz.next(), cut, 4.0).1 * 0.8;
                let tone = o1.saw(80.0 * (8.0f32).powf(p)) * 0.18 + o2.sine(120.0 * (8.0f32).powf(p)) * 0.2;
                let trem = 0.75 + 0.25 * (TAU * (4.0 + 20.0 * p) * t).sin();
                (noise + tone) * p.powf(1.5) * trem * if p > 0.97 { (1.0 - p) / 0.03 } else { 1.0 }
            }
            Impact => {
                let body = o1.sine(55.0 + 90.0 * (-t * 30.0).exp()) * (-t / 0.35).exp();
                let crack = f1.run(nz.next(), 2500.0, 0.8).2 * (-t / 0.03).exp() * 0.7;
                let tail = f2.run(nz.next(), 900.0, 1.0).0 * (-t / 0.4).exp() * 0.5;
                (body + crack + tail) * 1.1
            }
            Boom => {
                let body = o1.sine(38.0 + 70.0 * (-t * 12.0).exp()) * env_ad(t, 0.005, 0.9);
                let rumble = f1.run(nz.next(), 180.0, 1.0).0 * env_ad(t, 0.01, 1.0) * 2.5;
                (body + rumble).tanh() * 1.1
            }
            Pop => {
                let hz = 300.0 + 900.0 * (-t * 40.0).exp();
                o1.sine(hz) * env_ad(t, 0.002, 0.05) * 0.9
            }
            Click => {
                let s = f1.run(nz.next(), 4000.0, 2.0).1 * (-t / 0.006).exp() * 1.5;
                s + o1.sine(1800.0) * (-t / 0.01).exp() * 0.3
            }
            Ding => bell(t, 1318.5, 0.9) * 0.6,
            Chime => {
                let notes = [523.25, 659.25, 783.99, 1046.5];
                let mut s = 0.0;
                for (k, hz) in notes.iter().enumerate() {
                    let st = k as f32 * 0.1;
                    if t >= st {
                        s += bell(t - st, *hz, 0.6) * 0.3;
                    }
                }
                pan[i] = 0.0;
                s
            }
            Notification => {
                let (hz, st) = if t < 0.12 { (880.0, 0.0) } else { (1318.5, 0.12) };
                (TAU * hz * (t - st)).sin() * env_ad(t - st, 0.003, 0.15) * 0.5
            }
            Error => {
                let gate = if (t / 0.15) as u32 % 2 == 0 && t < 0.5 { 1.0 } else { 0.0 };
                f1.run(o1.square(110.0) * 0.5 + o2.saw(116.0) * 0.5, 1400.0, 1.0).0 * gate * 0.55
            }
            Coin => {
                let hz = if t < 0.08 { 987.77 } else { 1318.5 };
                o1.square(hz) * env_ad(t, 0.001, if t < 0.08 { 1.0 } else { 0.18 }) * 0.25
            }
            Laser => {
                let hz = 2400.0 * (-t * 9.0).exp() + 180.0;
                (o1.square(hz) * 0.25 + o2.sine(hz * 0.5) * 0.3) * env_ad(t, 0.002, 0.15)
            }
            Glitch => {
                // Stuttering bit-crushed blocks.
                let block = (t / 0.045) as u32;
                let r = Noise(block.wrapping_mul(2654435761) | 1).next();
                let on = r > -0.35;
                let hz = 200.0 + (r + 1.0) * 900.0;
                let crushed = (o1.square(hz) * 0.5 + nz.next() * 0.35 * (r * 0.5 + 0.5)).mul_add(4.0, 0.0).round() / 4.0;
                pan[i] = r * 0.7;
                if on { crushed * 0.45 } else { 0.0 }
            }
            Shutter => {
                let a = f1.run(nz.next(), 3000.0, 1.5).1 * (-t / 0.012).exp();
                let t2 = t - 0.09;
                let b = if t2 > 0.0 { f2.run(nz.next(), 2200.0, 1.5).1 * (-t2 / 0.02).exp() } else { 0.0 };
                (a + b * 0.8) * 2.0
            }
            PageTurn => {
                let shape = (PI * p).sin().powi(2) * (1.0 + 0.6 * (TAU * 22.0 * t).sin().abs());
                pan[i] = 0.6 - p * 1.2;
                f1.run(nz.next(), 1800.0 + 2500.0 * p, 1.2).2 * shape * 0.6
            }
            RecordScratch => {
                // Pitch sweeps back and forth like a hand on vinyl.
                let speed = (TAU * 3.2 * t).sin();
                let hz = 300.0 + 1200.0 * speed.abs();
                let tone = o1.saw(hz) * 0.3 + f1.run(nz.next(), hz * 2.0, 3.0).1 * 0.8;
                tone * env_ad(t, 0.01, 0.4) * (0.4 + 0.6 * speed.abs())
            }
            Typing => {
                // Key strikes on an irregular grid.
                let mut s = 0.0;
                let mut k = 0u32;
                let mut st = 0.0f32;
                while st <= t && k < 40 {
                    let mut r = Noise(k.wrapping_mul(747796405) | 1);
                    let dt = t - st;
                    if dt < 0.04 {
                        s += (r.next() * 0.5 + 0.5) * (-dt / 0.004).exp() * nz.next();
                    }
                    st += 0.07 + 0.08 * (r.next() * 0.5 + 0.5);
                    k += 1;
                }
                f1.run(s, 3500.0, 1.2).1 * 2.2
            }
            Heartbeat => {
                let mut s = 0.0;
                for st in [0.05, 0.27, 0.85, 1.07] {
                    if t >= st {
                        let d = t - st;
                        s += (TAU * (45.0 + 30.0 * (-d * 25.0).exp()) * d).sin() * (-d / 0.07).exp();
                    }
                }
                (s * 1.4).tanh()
            }
            Boing => {
                let hz = 180.0 + 120.0 * (TAU * 9.0 * t).sin() * (-t / 0.35).exp() + 60.0 * (-t * 6.0).exp();
                (o1.sine(hz) * 0.6 + o2.saw(hz) * 0.08) * env_ad(t, 0.005, 0.35)
            }
            FailHorn => {
                // Four notes "wah wah wah waaah", last with vibrato.
                let notes = [(0.0, 293.66), (0.45, 277.18), (0.9, 261.63), (1.35, 246.94)];
                let (st, hz) = notes.iter().rev().find(|(s, _)| t >= *s).copied().unwrap_or(notes[0]);
                let d = t - st;
                let last = st >= 1.35;
                let vib = if last { 1.0 + 0.02 * (TAU * 5.5 * d).sin() } else { 1.0 };
                let len = if last { 0.85 } else { 0.4 };
                let env = env_ad(d, 0.03, 10.0) * if d > len { 0.0 } else { 1.0 - (d / len).powi(4) };
                let wah = 500.0 + 900.0 * (PI * (d / len).min(1.0)).sin();
                f1.run(o1.saw(hz * vib), wah, 3.0).0 * env * 0.6
            }
            Drumroll => {
                let roll_end = 2.0;
                if t < roll_end {
                    let rate = 18.0 + 8.0 * (t / roll_end);
                    let ph = (t * rate).fract() / rate;
                    let hit = (-ph / 0.012).exp();
                    let cresc = 0.3 + 0.7 * (t / roll_end);
                    f1.run(nz.next(), 2500.0, 0.9).1 * hit * cresc * 1.3
                } else {
                    let d = t - roll_end;
                    let crash = f2.run(nz.next(), 6000.0, 0.7).2 * (-d / 0.35).exp();
                    let kick = (TAU * (50.0 + 80.0 * (-d * 30.0).exp()) * d).sin() * (-d / 0.2).exp();
                    crash * 0.8 + kick
                }
            }
        };
        *out = v;
    }
    // Normalise to -1 dBFS peak and soften the very ends to avoid clicks.
    let peak = mono.iter().fold(0f32, |m, v| m.max(v.abs())).max(1e-6);
    let g = 0.89 / peak;
    let fade = (0.003 * sr) as usize;
    let mut stereo = Vec::with_capacity(n * 2);
    for i in 0..n {
        let edge = ((i.min(n - 1 - i)) as f32 / fade as f32).min(1.0);
        let s = mono[i] * g * edge;
        let a = (pan[i].clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
        stereo.push(s * a.cos() * std::f32::consts::SQRT_2);
        stereo.push(s * a.sin() * std::f32::consts::SQRT_2);
    }
    for v in stereo.iter_mut() {
        *v = v.clamp(-1.0, 1.0);
    }
    stereo
}

/// 16-bit PCM WAV bytes for interleaved stereo samples.
pub fn to_wav(stereo: &[f32]) -> Vec<u8> {
    let data_len = (stereo.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&2u16.to_le_bytes()); // channels
    b.extend_from_slice(&RATE.to_le_bytes());
    b.extend_from_slice(&(RATE * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for v in stereo {
        b.extend_from_slice(&((v * 32767.0).round() as i16).to_le_bytes());
    }
    b
}

/// Write the sound into `dir` (once) and return its path.
pub fn ensure_file(kind: SfxKind, dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let path = dir.join(format!("{}.wav", kind.id()));
    if !path.exists() {
        std::fs::create_dir_all(dir)?;
        let tmp = path.with_extension("wav.tmp");
        std::fs::write(&tmp, to_wav(&render(kind)))?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(path)
}

/// Media entry for a sound written by [`ensure_file`].
pub fn asset(kind: SfxKind, dir: &std::path::Path) -> std::io::Result<crate::model::MediaAsset> {
    let path = ensure_file(kind, dir)?;
    Ok(crate::model::MediaAsset {
        id: 0,
        path: path.to_string_lossy().into_owned(),
        name: format!("SFX - {}", kind.label()),
        kind: crate::model::MediaKind::Audio,
        duration: (kind.duration() * RATE as f32) as usize as f64 / RATE as f64,
        width: 0,
        height: 0,
        fps: 0.0,
        has_audio: true,
        has_video: false,
        proxy_path: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_audible_and_bounded() {
        for k in SfxKind::ALL {
            let s = render(k);
            assert_eq!(s.len(), (k.duration() * RATE as f32) as usize * 2, "{k:?}");
            let peak = s.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.3 && peak <= 1.0, "{k:?} peak {peak}");
            assert!(s.iter().all(|v| v.is_finite()), "{k:?} has NaN");
            let rms = (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
            assert!(rms > 0.01, "{k:?} too quiet ({rms})");
        }
        assert_eq!(render(SfxKind::Pop), render(SfxKind::Pop));
    }

    #[test]
    fn wav_header() {
        let w = to_wav(&[0.0, 0.5, -0.5, 1.0]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 44 + 8);
        assert_eq!(SfxKind::RecordScratch.id(), "record_scratch");
    }
}
