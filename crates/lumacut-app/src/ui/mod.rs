//! Window layout: menu bar, media library (left), player (center),
//! inspector (right), timeline (bottom), status bar.

pub mod export;
pub mod inspector;
pub mod library;
pub mod preview;
pub mod previews;
pub mod timeline;
pub mod widgets;

use crate::app::LumacutApp;
use crate::theme;
use egui::{Align, Color32, Layout, Panel, RichText};

pub fn layout(app: &mut LumacutApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();

    Panel::top("menu")
        .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(8, 4)))
        .show(ui, |ui| menu_bar(app, ui));

    Panel::bottom("status")
        .exact_size(22.0)
        .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(8, 2)))
        .show(ui, |ui| status_bar(app, ui));

    if !app.focus_mode {
        Panel::bottom("timeline")
            .resizable(true)
            .default_size(320.0)
            .min_size(170.0)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(0))
            .show(ui, |ui| timeline::timeline(app, ui));

        Panel::left("library")
            .resizable(true)
            .default_size(300.0)
            .min_size(220.0)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(8))
            .show(ui, |ui| library::library(app, ui));

        Panel::right("inspector")
            .resizable(true)
            .default_size(330.0)
            .min_size(260.0)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(8))
            .show(ui, |ui| inspector::inspector(app, ui));
    }

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::BG).inner_margin(6))
        .show(ui, |ui| preview::preview(app, ui));

    export::export_dialog(app, &ctx);
    dialogs(app, &ctx);
    toasts(app, &ctx);
    widgets::drag_ghost(&ctx);
}

fn menu_bar(app: &mut LumacutApp, ui: &mut egui::Ui) {
    egui::MenuBar::new().ui(ui, |ui| {
        ui.label(RichText::new("▶ Lumacut").color(theme::ACCENT).strong());
        ui.add_space(8.0);
        ui.menu_button("File", |ui| {
            if ui.button("New project          Ctrl+N").clicked() {
                app.request_new();
                ui.close();
            }
            if ui.button("Open project…        Ctrl+O").clicked() {
                app.open_dialog();
                ui.close();
            }
            ui.menu_button("Open recent", |ui| {
                let recent = app.settings.recent.clone();
                if recent.is_empty() {
                    ui.label("No recent projects");
                }
                for r in recent {
                    if ui.button(&r).clicked() {
                        app.open_path(std::path::Path::new(&r));
                        ui.close();
                    }
                }
            });
            if ui.button("Recover last session").clicked() {
                app.recover_autosave();
                ui.close();
            }
            ui.separator();
            if ui.button("Save                 Ctrl+S").clicked() {
                app.save();
                ui.close();
            }
            if ui.button("Save as…             Ctrl+Shift+S").clicked() {
                app.save_as();
                ui.close();
            }
            ui.separator();
            if ui.button("Import media…        Ctrl+I").clicked() {
                app.import_dialog();
                ui.close();
            }
            if ui.button("Export video…        Ctrl+E").clicked() {
                app.export.open(&app.project);
                ui.close();
            }
            if ui.button("Save frame as PNG…").clicked() {
                app.snapshot();
                ui.close();
            }
            ui.separator();
            if ui.button("Exit").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.menu_button("Edit", |ui| {
            let ul = app.history.undo_label().map(|l| format!("Undo {l}")).unwrap_or_else(|| "Undo".into());
            if ui.add_enabled(app.history.can_undo(), egui::Button::new(format!("{ul}   Ctrl+Z"))).clicked() {
                app.undo();
                ui.close();
            }
            let rl = app.history.redo_label().map(|l| format!("Redo {l}")).unwrap_or_else(|| "Redo".into());
            if ui.add_enabled(app.history.can_redo(), egui::Button::new(format!("{rl}   Ctrl+Y"))).clicked() {
                app.redo();
                ui.close();
            }
            ui.separator();
            let sel = app.selected.is_some();
            for (label, enabled, f) in [
                ("Split at playhead     S", true, 0),
                ("Cut                   Ctrl+X", sel, 1),
                ("Copy                  Ctrl+C", sel, 2),
                ("Paste                 Ctrl+V", !app.clipboard.is_empty(), 3),
                ("Duplicate             Ctrl+D", sel, 4),
                ("Delete                Del", sel, 5),
                ("Ripple delete         Shift+Del", sel, 6),
                ("Freeze frame          F", sel, 7),
                ("Extract audio", sel, 8),
                ("Trim start to playhead  Q", sel, 9),
                ("Trim end to playhead    W", sel, 10),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    match f {
                        0 => app.split(),
                        1 => app.cut_selected(),
                        2 => app.copy_selected(),
                        3 => app.paste(),
                        4 => app.duplicate_selected(),
                        5 => app.delete_selected(false),
                        6 => app.delete_selected(true),
                        7 => app.freeze_selected(),
                        8 => app.detach_audio_selected(),
                        9 => app.trim_to_playhead(true),
                        _ => app.trim_to_playhead(false),
                    }
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Project settings…").clicked() {
                app.show_project_settings = true;
                ui.close();
            }
        });
        ui.menu_button("View", |ui| {
            if ui.checkbox(&mut app.focus_mode, "Focus mode (big player)   F11").clicked() {
                ui.close();
            }
            ui.checkbox(&mut app.settings.snap, "Snapping   N");
            ui.checkbox(&mut app.tl.follow, "Timeline follows playhead");
            ui.separator();
            ui.label("Preview quality");
            for (h, label) in [(270, "Low (270p) — fastest"), (360, "Medium (360p)"), (540, "High (540p)"), (720, "Full (720p)")] {
                if ui.radio(app.settings.preview_height == h, label).clicked() {
                    app.settings.preview_height = h;
                    app.engine.set_height(h);
                    app.settings.save();
                }
            }
            ui.separator();
            if ui.checkbox(&mut app.settings.hwaccel, "Hardware video decoding (DXVA/D3D11)").changed() {
                app.engine.set_decode(app.settings.hwaccel, app.settings.use_proxies);
                app.settings.save();
            }
            if ui.checkbox(&mut app.settings.use_proxies, "Use proxies for preview").changed() {
                app.engine.set_decode(app.settings.hwaccel, app.settings.use_proxies);
                app.settings.save();
            }
        });
        ui.menu_button("Help", |ui| {
            if ui.button("Keyboard shortcuts").clicked() {
                app.show_shortcuts = true;
                ui.close();
            }
            if ui.button("About Lumacut").clicked() {
                app.show_about = true;
                ui.close();
            }
        });

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let export = egui::Button::new(RichText::new("  ⇪ Export  ").color(Color32::BLACK).strong())
                .fill(theme::ACCENT)
                .corner_radius(6);
            if ui.add(export).on_hover_text("Export video (Ctrl+E)").clicked() {
                app.export.open(&app.project);
            }
            ui.add_space(12.0);
            let mut name = app.project.name.clone();
            let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(200.0));
            if r.changed() {
                app.project.name = name;
                app.dirty = true;
            }
        });
    });
}

fn status_bar(app: &mut LumacutApp, ui: &mut egui::Ui) {
    ui.horizontal_centered(|ui| {
        let dim = |s: String| RichText::new(s).size(11.5).color(theme::TEXT_DIM);
        if app.ffmpeg_ok {
            ui.label(dim(app.ffmpeg_version.split(" Copyright").next().unwrap_or("").to_string()));
        } else {
            ui.label(RichText::new("FFmpeg missing — import/export disabled").size(11.5).color(theme::DANGER));
        }
        ui.separator();
        ui.label(dim(format!(
            "{}×{} @ {} fps",
            app.project.settings.width, app.project.settings.height, app.project.settings.fps
        )));
        ui.separator();
        ui.label(dim(format!("Preview {:.0} ms/frame", app.preview.render_ms)));
        let dropped = app.engine.dropped.load(std::sync::atomic::Ordering::Relaxed);
        if dropped > 0 {
            ui.label(dim(format!("· {dropped} dropped")));
        }
        if app.media.pending_imports > 0 {
            ui.separator();
            ui.spinner();
            ui.label(dim(format!("Importing {}…", app.media.pending_imports)));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(dim(app.audio.device_name.chars().take(60).collect()));
            let pk = app.audio.peaks();
            widgets::level_meter(ui, pk);
        });
    });
}

fn dialogs(app: &mut LumacutApp, ctx: &egui::Context) {
    if app.confirm_close {
        let m = egui::Modal::new(egui::Id::unique("confirm_close")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading("Save changes?");
            ui.label(format!("\"{}\" has unsaved changes.", app.project.name));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let new = app.export.pending_new;
                if ui.button(RichText::new("Save").strong()).clicked() && app.save() {
                    app.confirm_close = false;
                    finish_close(app, ctx, new);
                }
                if ui.button("Don't save").clicked() {
                    app.confirm_close = false;
                    finish_close(app, ctx, new);
                }
                if ui.button("Cancel").clicked() {
                    app.confirm_close = false;
                    app.export.pending_new = false;
                }
            });
        });
        if m.should_close() {
            app.confirm_close = false;
            app.export.pending_new = false;
        }
    }
    if app.show_shortcuts {
        let m = egui::Modal::new(egui::Id::unique("shortcuts")).show(ctx, |ui| {
            ui.heading("Keyboard shortcuts");
            egui::Grid::new("keys").striped(true).num_columns(2).show(ui, |ui| {
                for (k, d) in [
                    ("Space / K", "Play / pause"),
                    ("L", "Play"),
                    ("← / →", "Previous / next frame"),
                    ("Shift + ← / →", "Back / forward 1 second"),
                    ("↑ / ↓", "Previous / next edit point"),
                    ("Home / End", "Go to start / end"),
                    ("S or Ctrl+B", "Split at playhead"),
                    ("Q / W", "Trim selected clip start / end to playhead"),
                    ("F", "Insert 3 s freeze frame"),
                    ("Delete", "Delete clip"),
                    ("Shift+Delete", "Ripple delete (close gap)"),
                    ("Ctrl+C / X / V / D", "Copy / cut / paste / duplicate"),
                    ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
                    ("N", "Toggle snapping"),
                    ("+ / −, Ctrl+wheel", "Zoom timeline"),
                    ("F11", "Focus mode (large player)"),
                    ("Ctrl+I / Ctrl+E", "Import / export"),
                    ("Ctrl+S / Ctrl+O", "Save / open project"),
                ] {
                    ui.label(RichText::new(k).strong().color(theme::ACCENT));
                    ui.label(d);
                    ui.end_row();
                }
            });
            if ui.button("Close").clicked() {
                ui.close();
            }
        });
        if m.should_close() {
            app.show_shortcuts = false;
        }
    }
    if app.show_about {
        let m = egui::Modal::new(egui::Id::unique("about")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(RichText::new("Lumacut").color(theme::ACCENT));
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            ui.label("A lightweight native video editor written in Rust.");
            ui.label("Rendering: CPU compositor (rayon) · UI: egui/OpenGL · Media: FFmpeg");
            ui.add_space(6.0);
            ui.label(RichText::new(&app.ffmpeg_version).small().color(theme::TEXT_DIM));
            ui.label(RichText::new(format!("Audio: {}", app.audio.device_name)).small().color(theme::TEXT_DIM));
            if ui.button("Close").clicked() {
                ui.close();
            }
        });
        if m.should_close() {
            app.show_about = false;
        }
    }
    if app.show_project_settings {
        let m = egui::Modal::new(egui::Id::unique("proj_settings")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading("Project settings");
            inspector::project_settings(app, ui);
            if ui.button("Close").clicked() {
                ui.close();
            }
        });
        if m.should_close() {
            app.show_project_settings = false;
        }
    }
}

fn finish_close(app: &mut LumacutApp, ctx: &egui::Context, new: bool) {
    if new {
        app.export.pending_new = false;
        app.new_project();
    } else {
        app.allow_close = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

fn toasts(app: &mut LumacutApp, ctx: &egui::Context) {
    app.toasts.retain(|t| t.at.elapsed().as_secs_f32() < if t.error { 7.0 } else { 3.0 });
    if app.toasts.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("toasts"))
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 44.0))
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            for t in app.toasts.iter().rev().take(4) {
                egui::Frame::new()
                    .fill(if t.error { Color32::from_rgb(0x5a, 0x1d, 0x1d) } else { theme::PANEL_2 })
                    .stroke(egui::Stroke::new(1.0, if t.error { theme::DANGER } else { theme::BORDER }))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&t.text).color(theme::TEXT));
                    });
                ui.add_space(4.0);
            }
        });
}
