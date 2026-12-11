//! Left panel: media bin, text presets, transitions, filters, elements.

use crate::app::{DragItem, LeftTab, LumacutApp};
use crate::theme;
use crate::ui::widgets;
use egui::{Color32, RichText, Sense, Stroke, Ui};
use lumacut_core::color::ColorPipeline;
use lumacut_core::*;

pub fn library(app: &mut LumacutApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        for (tab, label) in [
            (LeftTab::Media, "Media"),
            (LeftTab::Text, "Text"),
            (LeftTab::Transitions, "Transitions"),
            (LeftTab::Effects, "Effects"),
            (LeftTab::Filters, "Filters"),
            (LeftTab::Elements, "Elements"),
            (LeftTab::Sounds, "Sounds"),
        ] {
            let sel = app.left_tab == tab;
            let txt = RichText::new(label).color(if sel { theme::ACCENT } else { theme::TEXT_DIM });
            if ui.add(egui::Button::new(txt).frame(false)).clicked() {
                app.left_tab = tab;
            }
        }
    });
    ui.separator();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match app.left_tab {
        LeftTab::Media => media_tab(app, ui),
        LeftTab::Text => text_tab(app, ui),
        LeftTab::Transitions => transitions_tab(app, ui),
        LeftTab::Effects => effects_tab(app, ui),
        LeftTab::Filters => filters_tab(app, ui),
        LeftTab::Elements => elements_tab(app, ui),
        LeftTab::Sounds => sounds_tab(app, ui),
    });
}

fn media_tab(app: &mut LumacutApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        let b = egui::Button::new(RichText::new("+ Import").strong().color(Color32::BLACK)).fill(theme::ACCENT);
        if ui.add_enabled(app.ffmpeg_ok, b).on_hover_text("Import video, audio or images (Ctrl+I)").clicked() {
            app.import_dialog();
        }
        ui.add(egui::TextEdit::singleline(&mut app.library_filter).hint_text("Search").desired_width(f32::INFINITY));
    });
    ui.add_space(6.0);
    if app.project.media.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Drop video, audio or image files here").color(theme::TEXT_DIM));
            ui.label(RichText::new("or click Import").small().color(theme::TEXT_DIM));
        });
        return;
    }
    let filter = app.library_filter.to_lowercase();
    let media: Vec<MediaAsset> =
        app.project.media.iter().filter(|m| filter.is_empty() || m.name.to_lowercase().contains(&filter)).cloned().collect();
    let card_w = ((ui.available_width() - 8.0) / 2.0).clamp(100.0, 160.0);
    let thumb_h = card_w * 9.0 / 16.0;
    let mut action: Option<(u8, Id)> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for m in &media {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(card_w, thumb_h + 20.0), Sense::click_and_drag());
            let p = ui.painter();
            let trect = egui::Rect::from_min_size(rect.min, egui::vec2(card_w, thumb_h));
            p.rect_filled(trect, 6, theme::BG);
            if let Some(th) = app.media.thumbs.get(&m.id) {
                if let Some(tex) = th.frames.get(th.frames.len() / 3) {
                    // Letterbox inside the card.
                    let s = tex.resolution_vec2();
                    let k = (trect.width() / s.x).min(trect.height() / s.y);
                    let r = egui::Rect::from_center_size(trect.center(), s * k);
                    p.image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)), Color32::WHITE);
                } else if m.kind == MediaKind::Audio {
                    p.text(trect.center(), egui::Align2::CENTER_CENTER, "♫", egui::FontId::proportional(28.0), theme::CLIP_AUDIO.gamma_multiply(2.0));
                }
            } else {
                p.text(trect.center(), egui::Align2::CENTER_CENTER, "…", egui::FontId::proportional(20.0), theme::TEXT_DIM);
            }
            let offline = app.media.offline.contains(&m.id);
            if offline {
                p.rect_filled(trect, 6, Color32::from_rgba_unmultiplied(120, 0, 0, 140));
                p.text(trect.center(), egui::Align2::CENTER_CENTER, "OFFLINE", egui::FontId::proportional(13.0), Color32::WHITE);
            }
            // Duration badge.
            if m.kind != MediaKind::Image {
                let txt = short_duration(m.duration);
                let g = p.layout_no_wrap(txt, egui::FontId::proportional(11.0), Color32::WHITE);
                let br = egui::Rect::from_min_size(trect.right_bottom() - g.size() - egui::vec2(8.0, 6.0), g.size() + egui::vec2(6.0, 3.0));
                p.rect_filled(br, 3, Color32::from_black_alpha(170));
                p.galley(br.min + egui::vec2(3.0, 1.5), g, Color32::WHITE);
            }
            if let Some(job) = app.media.proxies.get(&m.id) {
                let f = job.progress.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
                let bar = egui::Rect::from_min_size(trect.left_bottom() - egui::vec2(0.0, 4.0), egui::vec2(card_w * f, 4.0));
                p.rect_filled(bar, 0, theme::ACCENT);
            } else if m.proxy_path.is_some() {
                p.text(trect.left_top() + egui::vec2(6.0, 4.0), egui::Align2::LEFT_TOP, "P", egui::FontId::proportional(11.0), theme::ACCENT);
            }
            if resp.hovered() {
                p.rect_stroke(trect, 6, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
                // Quick-add button.
                let plus = egui::Rect::from_min_size(trect.right_top() + egui::vec2(-26.0, 4.0), egui::vec2(22.0, 22.0));
                p.circle_filled(plus.center(), 11.0, theme::ACCENT);
                p.text(plus.center(), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(16.0), Color32::BLACK);
                if resp.clicked() && ui.input(|i| i.pointer.interact_pos()).map(|pp| plus.contains(pp)).unwrap_or(false) {
                    action = Some((0, m.id));
                }
            }
            let name: String = m.name.chars().take(22).collect();
            p.text(
                egui::pos2(rect.left() + 2.0, rect.bottom() - 9.0),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(11.5),
                theme::TEXT_DIM,
            );
            if !offline {
                resp.dnd_set_drag_payload(DragItem::Media(m.id));
            }
            if resp.double_clicked() {
                action = Some((0, m.id));
            }
            let resp = resp.on_hover_text(format!(
                "{}\n{}  {}×{}  {:.2} fps{}",
                m.path,
                short_duration(m.duration),
                m.width,
                m.height,
                m.fps,
                if m.has_audio { "  · audio" } else { "" }
            ));
            resp.context_menu(|ui| {
                if ui.button("Add to timeline").clicked() {
                    action = Some((0, m.id));
                    ui.close();
                }
                if m.kind == MediaKind::Video && m.proxy_path.is_none() && ui.button("Generate proxy (smoother preview)").clicked() {
                    action = Some((1, m.id));
                    ui.close();
                }
                if ui.button("Show in Explorer").clicked() {
                    action = Some((2, m.id));
                    ui.close();
                }
                if ui.button("Remove from project").clicked() {
                    action = Some((3, m.id));
                    ui.close();
                }
            });
        }
    });
    if let Some((a, id)) = action {
        match a {
            0 => app.add_media_to_timeline(id, None),
            1 => {
                if let Some(m) = app.project.media(id).cloned() {
                    let ctx = ui.ctx().clone();
                    app.media.start_proxy(&m, &ctx);
                }
            }
            2 => {
                if let Some(m) = app.project.media(id) {
                    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", m.path)).spawn();
                }
            }
            _ => {
                let used = app.project.tracks.iter().any(|t| t.clips.iter().any(|c| c.media_id() == Some(id)));
                if used {
                    app.toast("Media is used on the timeline — delete those clips first");
                } else {
                    app.apply("Remove media", |p| p.media.retain(|m| m.id != id));
                }
            }
        }
    }
}

fn text_tab(app: &mut LumacutApp, ui: &mut Ui) {
    ui.label(RichText::new("Click to add at the playhead, or drag onto the timeline").small().color(theme::TEXT_DIM));
    ui.add_space(4.0);
    let w = ((ui.available_width() - 8.0) / 2.0).max(100.0);
    let ctx = ui.ctx().clone();
    let styles = lumacut_core::presets::text_styles();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for (i, st) in styles.iter().enumerate() {
            let tex = app.previews.text_style(&ctx, st).clone();
            let mut tip = String::new();
            if let Some(a) = st.anim_in {
                tip.push_str(&format!("In: {}  ", a.kind.label()));
            }
            if let Some(l) = st.anim_loop {
                tip.push_str(&format!("Loop: {}", l.kind.label()));
            }
            let resp = widgets::image_tile(ui, st.name, false, egui::vec2(w, 66.0), &tex, tip.trim());
            resp.dnd_set_drag_payload(DragItem::Text(i));
            if resp.clicked() {
                app.add_text_preset(i, None);
            }
        }
    });
}

fn transitions_tab(app: &mut LumacutApp, ui: &mut Ui) {
    ui.label(
        RichText::new("Drag onto a clip (applies at its start), or select a clip and click. Hover to preview.")
            .small()
            .color(theme::TEXT_DIM),
    );
    ui.add_space(4.0);
    let current = app.selected.and_then(|id| app.project.clip(id)).and_then(|c| c.transition_in).map(|t| t.kind);
    let w = ((ui.available_width() - 16.0) / 3.0).max(80.0);
    let ctx = ui.ctx().clone();
    let hover = ui.input(|i| i.pointer.hover_pos());
    let mut animating = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for k in TransitionKind::ALL {
            // Peek at where this tile will land to know if it is hovered.
            let next = ui.cursor().min;
            let hovered = hover.map(|h| egui::Rect::from_min_size(next, egui::vec2(w, 70.0)).contains(h)).unwrap_or(false)
                && ui.ui_contains_pointer();
            animating |= hovered;
            let tex = app.previews.transition(&ctx, k, hovered).clone();
            let r = widgets::image_tile(ui, k.label(), current == Some(k), egui::vec2(w, 70.0), &tex, k.description());
            r.dnd_set_drag_payload(DragItem::Transition(k));
            if r.clicked() {
                match app.selected {
                    Some(id) => app.apply_transition(id, k),
                    None => app.toast("Select a clip on the timeline first"),
                }
            }
        }
    });
    if animating {
        ctx.request_repaint();
    }
}

fn effects_tab(app: &mut LumacutApp, ui: &mut Ui) {
    let target = app.selected.and_then(|id| app.project.clip(id)).filter(|c| app.clip_is_visual(c) && !c.is_adjustment());
    let hint = match target {
        Some(c) => format!("Click to add to “{}”, or drag onto the timeline for an effect layer", c.name),
        None => "Click to add an effect layer at the playhead (affects everything below), or drag onto a clip".into(),
    };
    ui.label(RichText::new(hint).small().color(theme::TEXT_DIM));
    let w = ((ui.available_width() - 16.0) / 3.0).max(80.0);
    let ctx = ui.ctx().clone();
    let hover = ui.input(|i| i.pointer.hover_pos());
    let mut animating = false;
    for cat in EffectCategory::ALL {
        widgets::section(ui, cat.label());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for k in EffectKind::ALL.into_iter().filter(|k| k.category() == cat) {
                let next = ui.cursor().min;
                let hovered = hover.map(|h| egui::Rect::from_min_size(next, egui::vec2(w, 70.0)).contains(h)).unwrap_or(false)
                    && ui.ui_contains_pointer()
                    && k.is_animated();
                animating |= hovered;
                let tex = app.previews.effect(&ctx, k, hovered).clone();
                let r = widgets::image_tile(ui, k.label(), false, egui::vec2(w, 70.0), &tex, k.description());
                r.dnd_set_drag_payload(DragItem::Effect(k));
                if r.clicked() {
                    app.apply_effect(k);
                }
            }
        });
    }
    if animating {
        ctx.request_repaint();
    }
}

fn filters_tab(app: &mut LumacutApp, ui: &mut Ui) {
    ui.label(RichText::new("Select a clip, then click a look (or drag onto a clip)").small().color(theme::TEXT_DIM));
    ui.add_space(4.0);
    let w = ((ui.available_width() - 16.0) / 3.0).max(80.0);
    widgets::section(ui, "LUT looks");
    let sel_clip = app.selected.and_then(|id| app.project.clip(id)).map(|c| (c.id, c.lut.clone()));
    let ctx = ui.ctx().clone();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for look in LutLook::ALL {
            let tex = app.previews.lut(&ctx, look).clone();
            let on = sel_clip.as_ref().map(|(_, l)| *l == Some(LutChoice::Builtin(look))).unwrap_or(false);
            let r = widgets::image_tile(ui, look.label(), on, egui::vec2(w, 62.0), &tex, look.description());
            r.dnd_set_drag_payload(DragItem::Lut(look));
            if r.clicked() {
                match &sel_clip {
                    Some((id, _)) => app.apply_lut(*id, if on { None } else { Some(LutChoice::Builtin(look)) }),
                    None => app.toast("Select a clip on the timeline first"),
                }
            }
        }
    });
    ui.horizontal(|ui| {
        if ui.button("Load .cube LUT…").clicked() {
            match &sel_clip {
                Some((id, _)) => app.load_cube_dialog(*id),
                None => app.toast("Select a clip on the timeline first"),
            }
        }
        if sel_clip.as_ref().map(|(_, l)| l.is_some()).unwrap_or(false) && ui.button("Remove LUT").clicked() {
            if let Some((id, _)) = &sel_clip {
                app.apply_lut(*id, None);
            }
        }
    });
    widgets::section(ui, "Filters");
    let current = app.selected.and_then(|id| app.project.clip(id)).map(|c| c.filter);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for f in FilterPreset::ALL {
            let r = widgets::tile(ui, f.label(), current == Some(f), egui::vec2(w, 62.0), filter_swatch(f));
            r.dnd_set_drag_payload(DragItem::Filter(f));
            if r.clicked() {
                match app.selected {
                    Some(id) => app.apply_filter(id, f),
                    None => app.toast("Select a clip on the timeline first"),
                }
            }
        }
    });
}

/// Show each filter applied to a reference warm tone.
fn filter_swatch(f: FilterPreset) -> Color32 {
    let mut img = RgbaImage { w: 1, h: 1, data: vec![214, 150, 110, 255] };
    if let Some(p) = ColorPipeline::new(&ColorAdjust::default(), f, 1.0) {
        p.apply(&mut img);
    }
    Color32::from_rgb(img.data[0], img.data[1], img.data[2])
}

fn elements_tab(app: &mut LumacutApp, ui: &mut Ui) {
    ui.label(RichText::new("Click to add at the playhead, or drag onto the timeline. Hover to preview.").small().color(theme::TEXT_DIM));
    let w2 = ((ui.available_width() - 8.0) / 2.0).max(100.0);
    let ctx = ui.ctx().clone();
    let hover = ui.input(|i| i.pointer.hover_pos());
    let mut animating = false;
    for cat in ElementCategory::ALL {
        widgets::section(ui, cat.label());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for k in ElementKind::ALL.into_iter().filter(|k| k.category() == cat) {
                let size = egui::vec2(w2, w2 * 9.0 / 16.0 + 18.0);
                let next = ui.cursor().min;
                let hovered = hover.map(|h| egui::Rect::from_min_size(next, size).contains(h)).unwrap_or(false) && ui.ui_contains_pointer();
                animating |= hovered;
                let tex = app.previews.element(&ctx, k, hovered).clone();
                let r = widgets::image_tile(ui, k.label(), false, size, &tex, k.description());
                r.dnd_set_drag_payload(DragItem::Element(k));
                if r.clicked() {
                    app.add_element(k, None);
                }
            }
        });
    }
    if animating {
        ctx.request_repaint();
    }
    widgets::section(ui, "Color backgrounds");
    let w = ((ui.available_width() - 16.0) / 3.0).max(70.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for (name, c) in [
            ("Black", [0, 0, 0, 255]),
            ("White", [255, 255, 255, 255]),
            ("Teal", [31, 209, 216, 255]),
            ("Coral", [255, 107, 107, 255]),
            ("Sun", [255, 200, 40, 255]),
            ("Violet", [120, 80, 220, 255]),
            ("Forest", [30, 110, 70, 255]),
            ("Navy", [20, 30, 70, 255]),
            ("Green screen", [0, 255, 0, 255]),
        ] {
            let r = widgets::tile(ui, name, false, egui::vec2(w, 58.0), Color32::from_rgb(c[0], c[1], c[2]));
            r.dnd_set_drag_payload(DragItem::Solid(c));
            if r.clicked() {
                app.add_solid(c, None);
            }
        }
    });
}

fn sounds_tab(app: &mut LumacutApp, ui: &mut Ui) {
    ui.label(
        RichText::new("▶ previews the sound. Click the name to add it at the playhead, or drag it onto the timeline.")
            .small()
            .color(theme::TEXT_DIM),
    );
    widgets::section(ui, "Sound effects");
    for k in SfxKind::ALL {
        ui.horizontal(|ui| {
            if ui.small_button("▶").on_hover_text("Preview").clicked() {
                app.preview_sound(k);
            }
            let r = ui
                .add(egui::Button::new(RichText::new(k.label())).frame(false).sense(Sense::click_and_drag()))
                .on_hover_text(format!("{} ({:.1} s)", k.description(), k.duration()));
            r.dnd_set_drag_payload(DragItem::Sound(k));
            if r.clicked() {
                app.add_sound(k, None);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(14.0); // clear of the scrollbar
                ui.label(RichText::new(format!("{:.1}s", k.duration())).small().color(theme::TEXT_DIM));
            });
        });
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new("All sounds are generated by Lumacut and free to use in your videos.").small().color(theme::TEXT_DIM),
    );
}
