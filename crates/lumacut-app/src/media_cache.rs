//! Background media jobs (probe, thumbnails, waveforms, proxies) and the
//! resulting GPU textures. One worker thread keeps old CPUs responsive.

use crossbeam_channel::{unbounded, Receiver, Sender};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use lumacut_core::{Id, MediaAsset};
use lumacut_media::{assets, probe};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

pub struct Thumbs {
    pub interval: f64,
    pub frames: Vec<TextureHandle>,
    pub wave: Option<Arc<Vec<f32>>>,
}

pub enum JobResult {
    Probed { path: PathBuf, result: Result<MediaAsset, String>, place_at: Option<f64> },
    Thumbs { media_id: Id, strip: Option<assets::Filmstrip>, wave: Option<Vec<f32>> },
    Proxy { media_id: Id, result: Result<PathBuf, String> },
}

enum Job {
    Probe(PathBuf, Option<f64>),
    Thumbs(MediaAsset),
}

pub struct ProxyJob {
    pub progress: AtomicU32,
    pub cancel: AtomicBool,
}

pub struct MediaCache {
    pub thumbs: HashMap<Id, Thumbs>,
    pub offline: HashSet<Id>,
    requested: HashSet<Id>,
    job_tx: Sender<Job>,
    res_tx: Sender<JobResult>,
    res_rx: Receiver<JobResult>,
    pub pending_imports: usize,
    pub proxies: HashMap<Id, Arc<ProxyJob>>,
}

impl MediaCache {
    pub fn new(ctx: Context) -> Self {
        let (job_tx, job_rx) = unbounded::<Job>();
        let (res_tx, res_rx) = unbounded();
        let tx = res_tx.clone();
        std::thread::Builder::new()
            .name("media-jobs".into())
            .spawn(move || {
                for job in job_rx {
                    let r = match job {
                        Job::Probe(path, place_at) => JobResult::Probed {
                            result: probe::asset_from_path(0, &path).map_err(|e| format!("{e:#}")),
                            path,
                            place_at,
                        },
                        Job::Thumbs(m) => {
                            let strip = assets::filmstrip(&m, 60);
                            let wave = if m.has_audio { assets::waveform(&m.path) } else { None };
                            JobResult::Thumbs { media_id: m.id, strip, wave }
                        }
                    };
                    if tx.send(r).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("media job thread");
        Self {
            thumbs: HashMap::new(),
            offline: HashSet::new(),
            requested: HashSet::new(),
            job_tx,
            res_tx,
            res_rx,
            pending_imports: 0,
            proxies: HashMap::new(),
        }
    }

    pub fn import(&mut self, path: PathBuf, place_at: Option<f64>) {
        self.pending_imports += 1;
        let _ = self.job_tx.send(Job::Probe(path, place_at));
    }

    pub fn request_thumbs(&mut self, m: &MediaAsset) {
        if !std::path::Path::new(&m.path).exists() {
            self.offline.insert(m.id);
            return;
        }
        self.offline.remove(&m.id);
        if self.requested.insert(m.id) {
            let _ = self.job_tx.send(Job::Thumbs(m.clone()));
        }
    }

    pub fn reset(&mut self) {
        self.thumbs.clear();
        self.requested.clear();
        self.offline.clear();
    }

    pub fn start_proxy(&mut self, m: &MediaAsset, ctx: &Context) {
        if self.proxies.contains_key(&m.id) {
            return;
        }
        let job = Arc::new(ProxyJob { progress: AtomicU32::new(0), cancel: AtomicBool::new(false) });
        self.proxies.insert(m.id, job.clone());
        let tx = self.res_tx.clone();
        let m = m.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let c2 = ctx.clone();
            let result = assets::make_proxy(&m, &job.cancel, |p| {
                job.progress.store((p * 1000.0) as u32, Ordering::Relaxed);
                c2.request_repaint();
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(JobResult::Proxy { media_id: m.id, result });
            ctx.request_repaint();
        });
    }

    /// Drain finished jobs. Thumbnail results are turned into textures here.
    pub fn poll(&mut self, ctx: &Context) -> Vec<JobResult> {
        let mut out = Vec::new();
        for r in self.res_rx.try_iter() {
            match r {
                JobResult::Thumbs { media_id, strip, wave } => {
                    let (interval, frames) = match strip {
                        Some(s) => (
                            s.interval,
                            s.frames
                                .iter()
                                .enumerate()
                                .map(|(i, f)| {
                                    let img = ColorImage::from_rgba_unmultiplied([f.w as usize, f.h as usize], &f.data);
                                    ctx.load_texture(format!("thumb-{media_id}-{i}"), img, TextureOptions::LINEAR)
                                })
                                .collect(),
                        ),
                        None => (1.0, Vec::new()),
                    };
                    self.thumbs.insert(media_id, Thumbs { interval, frames, wave: wave.map(Arc::new) });
                }
                JobResult::Probed { .. } => {
                    self.pending_imports = self.pending_imports.saturating_sub(1);
                    out.push(r);
                }
                JobResult::Proxy { media_id, .. } => {
                    self.proxies.remove(&media_id);
                    out.push(r);
                }
            }
        }
        out
    }
}
