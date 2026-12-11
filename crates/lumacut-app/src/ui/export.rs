//! Export dialog with live progress.

use crate::app::LumacutApp;
use crate::theme;
use crate::ui::widgets::label;
use egui::{Color32, RichText};
use lumacut_core::Project;
use lumacut_media::{ExportFormat, ExportSettings, ExportStatus, Quality, Speed};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub struct ExportUi {
    pub open: bool,
    pub path: String,
    pub res: u32,
    pub fps: f64,
    pub format: ExportFormat,
    pub quality: Quality,
    pub speed: Speed,
    pub encoder: String,
    pub audio_k: u32,
    pub status: Option<Arc<ExportStatus>>,
    /// Used by the "save changes?" dialog when starting a new project.
    pub pending_new: bool,
}

impl Default for ExportUi {
    fn default() -> Self {
        Self {
            open: false,
            path: String::new(),
            res: 0,
            fps: 30.0,
            format: ExportFormat::Mp4H264,
            quality: Quality::High,
            speed: Speed::Fast,
            encoder: "libx264".into(),
            audio_k: 192,
            status: None,
            pending_new: false,
        }
    }
}

impl ExportUi {
    pub fn open(&mut self, p: &Project) {
        self.open = true;
        self.fps = p.settings.fps;
        if self.path.is_empty() || self.status.as_ref().map(|s| s.is_done()).unwrap_or(false) {
            let dir = std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Videos")).filter(|d| d.exists()).unwrap_or_else(std::env::temp_dir);
            let safe: String = p.name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' }).collect();
            self.path = dir.join(format!("{safe}.{}", self.format.extension())).to_string_lossy().to_string();
        }
        if self.status.as_ref().map(|s| s.is_done()).unwrap_or(false) {
            self.status = None;
        }
    }
}

/// Output size for a target "short side" keeping the project aspect.
fn output_size(p: &Project, short: u32) -> (u32, u32) {
    let (w, h) = (p.settings.width, p.settings.height);
    if short == 0 {
        return (w, h);
    }
    let even = |v: f32| ((v / 2.0).round() as u32 * 2).max(2);
    if w >= h {
        (even(short as f32 * w as f32 / h as f32), even(short as f32))
    } else {
        (even(short as f32), even(short as f32 * h as f32 / w as f32))
    }
}

pub fn export_dialog(app: &mut LumacutApp, ctx: &egui::Context) {
    if !app.export.open {
        return;
    }
    let modal = egui::Modal::new(egui::Id::unique("export")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.heading(RichText::new("Export").color(theme::ACCENT));
        ui.add_space(4.0);

        if let Some(st) = app.export.status.clone() {
            progress_ui(app, ui, &st);
            return;
        }
        let e = &mut app.export;
        egui::Grid::new("export-grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
            label(ui, "File");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut e.path).desired_width(300.0));
                if ui.button("…").clicked() {
                    let ext = e.format.extension();
                    if let Some(p) = rfd::FileDialog::new().add_filter(ext, &[ext]).set_file_name(
                        PathBuf::from(&e.path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
                    ).save_file()
                    {
                        e.path = p.to_string_lossy().to_string();
                    }
                }
            });
            ui.end_row();

            label(ui, "Format");
            egui::ComboBox::from_id_salt("fmt").selected_text(e.format.label()).width(300.0).show_ui(ui, |ui| {
                for f in ExportFormat::ALL {
                    if ui.selectable_value(&mut e.format, f, f.label()).clicked() {
                        let p = PathBuf::from(&e.path).with_extension(f.extension());
                        e.path = p.to_string_lossy().to_string();
                    }
                }
            });
            ui.end_row();

            if e.format.has_video() {
                label(ui, "Resolution");
                let cur = output_size(&app.project, e.res);
                egui::ComboBox::from_id_salt("res").selected_text(format!("{}×{}", cur.0, cur.1)).show_ui(ui, |ui| {
                    for (short, l) in [(0, "Project"), (2160, "4K"), (1440, "1440p"), (1080, "1080p"), (720, "720p"), (480, "480p")] {
                        let (w, h) = output_size(&app.project, short);
                        ui.selectable_value(&mut e.res, short, format!("{l} — {w}×{h}"));
                    }
                });
                ui.end_row();

                label(ui, "Frame rate");
                egui::ComboBox::from_id_salt("efps").selected_text(format!("{} fps", e.fps)).show_ui(ui, |ui| {
                    for f in [24.0, 25.0, 29.97, 30.0, 50.0, 60.0] {
                        ui.selectable_value(&mut e.fps, f, format!("{f} fps"));
                    }
                });
                ui.end_row();

                label(ui, "Quality");
                egui::ComboBox::from_id_salt("q").selected_text(e.quality.label()).show_ui(ui, |ui| {
                    for q in Quality::ALL {
                        ui.selectable_value(&mut e.quality, q, q.label());
                    }
                });
                ui.end_row();

                if e.format.uses_h264() {
                    label(ui, "Encoder");
                    let encs = app.encoders.lock().clone();
                    egui::ComboBox::from_id_salt("enc").selected_text(encoder_label(&e.encoder)).width(300.0).show_ui(ui, |ui| match encs {
                        None => {
                            ui.label("Detecting hardware encoders…");
                        }
                        Some(list) => {
                            for enc in list {
                                ui.selectable_value(&mut e.encoder, enc.clone(), encoder_label(&enc));
                            }
                        }
                    });
                    ui.end_row();
                }
                if e.encoder == "libx264" || !e.format.uses_h264() {
                    label(ui, "Speed");
                    egui::ComboBox::from_id_salt("spd").selected_text(e.speed.label()).width(300.0).show_ui(ui, |ui| {
                        for s in Speed::ALL {
                            ui.selectable_value(&mut e.speed, s, s.label());
                        }
                    });
                    ui.end_row();
                }
            }
            if e.format.has_audio() && e.format != ExportFormat::Wav {
                label(ui, "Audio");
                egui::ComboBox::from_id_salt("ab").selected_text(format!("{} kbps", e.audio_k)).show_ui(ui, |ui| {
                    for k in [96, 128, 192, 256, 320] {
                        ui.selectable_value(&mut e.audio_k, k, format!("{k} kbps"));
                    }
                });
                ui.end_row();
            }
        });

        let dur = app.project.duration();
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Duration {}", lumacut_core::timecode(dur, app.project.settings.fps))).color(theme::TEXT_DIM));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let can = dur > 0.0 && app.ffmpeg_ok && !app.export.path.trim().is_empty();
            let go = egui::Button::new(RichText::new("  Export  ").strong().color(Color32::BLACK)).fill(theme::ACCENT);
            if ui.add_enabled(can, go).clicked() {
                start(app);
            }
            if ui.button("Cancel").clicked() {
                app.export.open = false;
            }
            if dur <= 0.0 {
                ui.label(RichText::new("Timeline is empty").color(theme::DANGER));
            }
        });
    });
    if modal.should_close() && app.export.status.as_ref().map(|s| s.is_done()).unwrap_or(true) {
        app.export.open = false;
    }
}

fn encoder_label(e: &str) -> String {
    match e {
        "libx264" => "x264 (CPU) — best quality".into(),
        "h264_nvenc" => "NVIDIA NVENC (GPU)".into(),
        "h264_qsv" => "Intel Quick Sync (GPU)".into(),
        "h264_amf" => "AMD AMF (GPU)".into(),
        "h264_mf" => "Windows Media Foundation".into(),
        other => other.into(),
    }
}

pub(crate) fn start(app: &mut LumacutApp) {
    app.pause();
    let e = &app.export;
    let mut path = PathBuf::from(e.path.trim());
    if path.extension().is_none() {
        path.set_extension(e.format.extension());
    }
    if let Some(d) = path.parent() {
        app.settings.last_export_dir = Some(d.to_string_lossy().to_string());
    }
    let (w, h) = output_size(&app.project, e.res);
    let settings = ExportSettings {
        path,
        width: w,
        height: h,
        fps: e.fps,
        format: e.format,
        quality: e.quality,
        speed: e.speed,
        h264_encoder: e.encoder.clone(),
        audio_bitrate_k: e.audio_k,
        hwaccel_decode: app.settings.hwaccel,
        range: None,
    };
    let st = lumacut_media::start_export(app.project.clone(), settings, app.fonts.clone());
    app.export.status = Some(st);
}

fn progress_ui(app: &mut LumacutApp, ui: &mut egui::Ui, st: &Arc<ExportStatus>) {
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    let result = st.result.lock().clone();
    match result {
        None => {
            let p = st.progress();
            ui.label(format!("{}…", st.stage.lock()));
            ui.add(egui::ProgressBar::new(p).show_percentage().fill(theme::ACCENT_DIM));
            let fps = *st.fps.lock();
            if fps > 0.0 {
                let eta = *st.eta_secs.lock();
                ui.label(RichText::new(format!("{fps:.1} fps · about {} left", lumacut_core::short_duration(eta as f64))).color(theme::TEXT_DIM));
            }
            ui.add_space(6.0);
            if ui.button("Cancel export").clicked() {
                st.cancel.store(true, Ordering::Relaxed);
            }
        }
        Some(Ok(path)) => {
            ui.label(RichText::new("✔ Export finished").color(Color32::from_rgb(80, 220, 120)).strong());
            ui.label(RichText::new(path.to_string_lossy()).small().color(theme::TEXT_DIM));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Play").clicked() {
                    let _ = std::process::Command::new("cmd").args(["/C", "start", "", &path.to_string_lossy()]).spawn();
                }
                if ui.button("Show in folder").clicked() {
                    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.to_string_lossy())).spawn();
                }
                if ui.button("Close").clicked() {
                    app.export.status = None;
                    app.export.open = false;
                }
            });
        }
        Some(Err(e)) => {
            ui.label(RichText::new("Export failed").color(theme::DANGER).strong());
            ui.label(e);
            ui.horizontal(|ui| {
                if ui.button("Back").clicked() {
                    app.export.status = None;
                }
                if ui.button("Close").clicked() {
                    app.export.status = None;
                    app.export.open = false;
                }
            });
        }
    }
}
