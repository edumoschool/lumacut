//! Audio output (cpal) + fill thread, and the master playback clock.
//!
//! The clock advances only by samples the sound card actually consumed, so
//! video stays locked to audio; if no device is available it falls back to
//! wall-clock time.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{unbounded, Receiver, Sender};
use lumacut_core::Project;
use lumacut_media::AudioMixer;
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct ClockState {
    playing: bool,
    base: f64,
    started: Instant,
    frames_at_start: u64,
}

pub struct Clock {
    state: Mutex<ClockState>,
    /// Frames consumed by the device (only real, non-underrun frames).
    pub audio_frames: AtomicU64,
    pub sample_rate: AtomicU32,
    pub audio_ok: AtomicBool,
}

impl Clock {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(ClockState { playing: false, base: 0.0, started: Instant::now(), frames_at_start: 0 }),
            audio_frames: AtomicU64::new(0),
            sample_rate: AtomicU32::new(48_000),
            audio_ok: AtomicBool::new(false),
        }
    }

    pub fn now(&self) -> f64 {
        let s = self.state.lock();
        if !s.playing {
            return s.base;
        }
        if self.audio_ok.load(Ordering::Relaxed) {
            let played = self.audio_frames.load(Ordering::Relaxed).saturating_sub(s.frames_at_start);
            s.base + played as f64 / self.sample_rate.load(Ordering::Relaxed).max(1) as f64
        } else {
            s.base + s.started.elapsed().as_secs_f64()
        }
    }

    pub fn start(&self, t: f64) {
        let mut s = self.state.lock();
        s.playing = true;
        s.base = t;
        s.started = Instant::now();
        s.frames_at_start = self.audio_frames.load(Ordering::Relaxed);
    }

    pub fn stop(&self) -> f64 {
        let t = self.now();
        let mut s = self.state.lock();
        s.playing = false;
        s.base = t;
        t
    }

    pub fn set(&self, t: f64) {
        let mut s = self.state.lock();
        s.base = t;
        s.started = Instant::now();
        s.frames_at_start = self.audio_frames.load(Ordering::Relaxed);
    }
}

enum Cmd {
    Project(Arc<Project>),
    Play(f64),
    Stop,
    Volume(f32),
    /// Audition a stereo 48 kHz buffer while stopped (library previews).
    Preview(Arc<Vec<f32>>),
}

pub struct AudioEngine {
    _stream: Option<cpal::Stream>,
    tx: Sender<Cmd>,
    pub device_name: String,
    pub peak: Arc<[AtomicU32; 2]>,
}

type Ring = Arc<Mutex<VecDeque<f32>>>;

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    ring: Ring,
    clock: Arc<Clock>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let channels = config.channels as usize;
    device.build_output_stream::<T, _, _>(
        *config,
        move |data: &mut [T], _| {
            let mut ring = ring.lock();
            let mut consumed = 0u64;
            for frame in data.chunks_mut(channels) {
                if ring.len() >= 2 {
                    let l = ring.pop_front().unwrap_or(0.0);
                    let r = ring.pop_front().unwrap_or(0.0);
                    for (c, s) in frame.iter_mut().enumerate() {
                        let v = match c {
                            0 => l,
                            1 => r,
                            _ => 0.0,
                        };
                        *s = T::from_sample(if channels == 1 { (l + r) * 0.5 } else { v });
                    }
                    consumed += 1;
                } else {
                    for s in frame.iter_mut() {
                        *s = T::from_sample(0.0f32);
                    }
                }
            }
            // Update while still holding the ring lock so seeks are atomic.
            clock.audio_frames.fetch_add(consumed, Ordering::Relaxed);
        },
        |e| log::warn!("audio stream error: {e}"),
        None,
    )
}

impl AudioEngine {
    pub fn new(clock: Arc<Clock>) -> Self {
        let ring: Ring = Arc::new(Mutex::new(VecDeque::new()));
        let peak: Arc<[AtomicU32; 2]> = Arc::new([AtomicU32::new(0), AtomicU32::new(0)]);
        let mut sample_rate = 48_000u32;
        let mut device_name = "No audio device".to_string();
        let mut stream = None;

        let host = cpal::default_host();
        if let Some(device) = host.default_output_device() {
            if let Ok(desc) = device.description() {
                device_name = desc.name().to_string();
            }
            match device.default_output_config() {
                Ok(sup) => {
                    let config = sup.config();
                    sample_rate = config.sample_rate;
                    let r = ring.clone();
                    let c = clock.clone();
                    let res = match sup.sample_format() {
                        cpal::SampleFormat::F32 => build_stream::<f32>(&device, &config, r, c),
                        cpal::SampleFormat::I16 => build_stream::<i16>(&device, &config, r, c),
                        cpal::SampleFormat::U16 => build_stream::<u16>(&device, &config, r, c),
                        cpal::SampleFormat::I32 => build_stream::<i32>(&device, &config, r, c),
                        other => {
                            log::warn!("unsupported sample format {other:?}");
                            build_stream::<f32>(&device, &config, r, c)
                        }
                    };
                    match res {
                        Ok(s) => {
                            if s.play().is_ok() {
                                clock.audio_ok.store(true, Ordering::Relaxed);
                                stream = Some(s);
                            }
                        }
                        Err(e) => log::warn!("could not open audio output: {e}"),
                    }
                }
                Err(e) => log::warn!("no output config: {e}"),
            }
        }
        clock.sample_rate.store(sample_rate, Ordering::Relaxed);

        let (tx, rx) = unbounded();
        let audio_ok = stream.is_some();
        let pk = peak.clone();
        std::thread::Builder::new()
            .name("audio-fill".into())
            .spawn(move || fill_thread(rx, ring, clock, sample_rate, audio_ok, pk))
            .expect("audio thread");
        Self { _stream: stream, tx, device_name, peak }
    }

    pub fn set_project(&self, p: Arc<Project>) {
        let _ = self.tx.send(Cmd::Project(p));
    }
    pub fn play(&self, t: f64) {
        let _ = self.tx.send(Cmd::Play(t));
    }
    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }
    pub fn preview(&self, stereo_48k: Arc<Vec<f32>>) {
        let _ = self.tx.send(Cmd::Preview(stereo_48k));
    }
    pub fn set_volume(&self, v: f32) {
        let _ = self.tx.send(Cmd::Volume(v));
    }
    pub fn peaks(&self) -> [f32; 2] {
        [
            f32::from_bits(self.peak[0].load(Ordering::Relaxed)),
            f32::from_bits(self.peak[1].load(Ordering::Relaxed)),
        ]
    }
}

fn fill_thread(rx: Receiver<Cmd>, ring: Ring, clock: Arc<Clock>, sr: u32, audio_ok: bool, peak: Arc<[AtomicU32; 2]>) {
    // Short timeouts: a slow reader yields silence instead of an underrun.
    let mut mixer = AudioMixer::new(sr, Duration::from_millis(60));
    let mut playing = false;
    let mut pos: i64 = 0;
    let target = (sr as usize / 4) * 2; // ~250 ms buffered
    const BLOCK: usize = 1024;
    let mut buf = vec![0f32; BLOCK * 2];
    loop {
        let timeout = if playing { Duration::from_millis(4) } else { Duration::from_millis(100) };
        match rx.recv_timeout(timeout) {
            Ok(Cmd::Project(p)) => mixer.set_project(&p),
            Ok(Cmd::Play(t)) => {
                let mut r = ring.lock();
                r.clear();
                pos = (t * sr as f64).round() as i64;
                clock.start(t);
                playing = true;
            }
            Ok(Cmd::Stop) => {
                ring.lock().clear();
                playing = false;
                mixer.reset();
                peak[0].store(0f32.to_bits(), Ordering::Relaxed);
                peak[1].store(0f32.to_bits(), Ordering::Relaxed);
            }
            Ok(Cmd::Volume(v)) => mixer.master_gain = v,
            Ok(Cmd::Preview(s)) => {
                if !playing && audio_ok {
                    // Linear resample 48 kHz -> device rate.
                    let ratio = 48_000.0 / sr as f64;
                    let frames = s.len() / 2;
                    let out_frames = (frames as f64 / ratio) as usize;
                    let mut r = ring.lock();
                    r.clear();
                    for i in 0..out_frames {
                        let x = i as f64 * ratio;
                        let (k, f) = (x as usize, (x.fract()) as f32);
                        for c in 0..2 {
                            let a = s.get(k * 2 + c).copied().unwrap_or(0.0);
                            let b = s.get((k + 1) * 2 + c).copied().unwrap_or(a);
                            r.push_back((a + (b - a) * f) * mixer.master_gain);
                        }
                    }
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
        if !playing {
            continue;
        }
        if !audio_ok {
            // No device: keep the mixer quiet; the clock uses wall time.
            continue;
        }
        while ring.lock().len() < target {
            mixer.mix(pos, &mut buf);
            pos += BLOCK as i64;
            ring.lock().extend(buf.iter().copied());
            peak[0].store(mixer.last_peak[0].to_bits(), Ordering::Relaxed);
            peak[1].store(mixer.last_peak[1].to_bits(), Ordering::Relaxed);
            if !rx.is_empty() {
                break;
            }
        }
    }
}
