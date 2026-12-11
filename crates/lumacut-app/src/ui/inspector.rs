//! Right panel: properties of the selected clip, or project settings.

use crate::app::{InspTab, LumacutApp};
use crate::theme;
use crate::ui::widgets::{color3, color4, label, param_row, section, slider_row};
use egui::{RichText, Ui};
use lumacut_core::*;

pub fn inspector(app: &mut LumacutApp, ui: &mut Ui) {
    let Some(id) = app.selected else {
        ui.heading("Project");
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            project_settings(app, ui);
            ui.add_space(12.0);
            ui.label(RichText::new("Tip: select a clip on the timeline or in the player to edit it.").small().color(theme::TEXT_DIM));
        });
        return;
    };
    let Some(orig) = app.project.clip(id).cloned() else {
        app.selected = None;
        return;
    };
    let media = orig.media_id().and_then(|m| app.project.media(m)).cloned();
    let track_kind = app.project.clip_track_id(id).and_then(|t| app.project.track(t)).map(|t| t.kind).unwrap_or(TrackKind::Video);
    let is_text = orig.is_text();
    let is_adj = orig.is_adjustment();
    let is_element = matches!(orig.content, ClipContent::Element(_));
    let visual = track_kind == TrackKind::Video && media.as_ref().map(|m| m.has_video).unwrap_or(true);
    let has_audio = media.as_ref().map(|m| m.has_audio).unwrap_or(false);
    let is_media = media.is_some();

    let mut tabs: Vec<(InspTab, &str)> = Vec::new();
    if is_text {
        tabs.push((InspTab::Text, "Text"));
    }
    if is_adj {
        tabs.push((InspTab::Effects, "Effects"));
    }
    if is_element {
        tabs.push((InspTab::Element, "Element"));
    }
    if visual && !is_adj {
        tabs.push((InspTab::Video, "Video"));
    }
    if visual {
        tabs.push((InspTab::Color, "Color"));
    }
    if has_audio {
        tabs.push((InspTab::Audio, "Audio"));
    }
    if is_media && media.as_ref().map(|m| m.kind != MediaKind::Image).unwrap_or(false) {
        tabs.push((InspTab::Speed, "Speed"));
    }
    if visual {
        tabs.push((InspTab::Animation, "Animation"));
    }
    if visual && !is_adj {
        tabs.push((InspTab::Effects, "Effects"));
    }
    if !tabs.iter().any(|(t, _)| *t == app.insp_tab) {
        app.insp_tab = tabs.first().map(|t| t.0).unwrap_or(InspTab::Video);
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new(&orig.name).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(short_duration(orig.duration)).color(theme::TEXT_DIM));
        });
    });
    ui.horizontal_wrapped(|ui| {
        for (t, l) in &tabs {
            let sel = app.insp_tab == *t;
            if ui.add(egui::Button::new(RichText::new(*l).color(if sel { theme::ACCENT } else { theme::TEXT_DIM })).selected(sel).small()).clicked() {
                app.insp_tab = *t;
            }
        }
    });
    ui.separator();

    let local_t = (app.playhead - orig.start).clamp(0.0, orig.duration);
    let mut c = orig.clone();
    let mut actions: Vec<Action> = Vec::new();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match app.insp_tab {
        InspTab::Video => video_tab(ui, &mut c, local_t, &app.project),
        InspTab::Text => text_tab(ui, &mut c, &app.font_names),
        InspTab::Color => color_tab(ui, &mut c, &mut actions),
        InspTab::Element => element_tab(ui, &mut c, &app.font_names),
        InspTab::Audio => audio_tab(ui, &mut c, &mut actions, track_kind),
        InspTab::Speed => speed_tab(ui, &mut c),
        InspTab::Animation => animation_tab(ui, &mut c, &app.project, id),
        InspTab::Effects => effects_tab(ui, &mut c),
    });

    if c != orig {
        let before = app.project.clone();
        let speed_changed = (c.speed - orig.speed).abs() > 1e-9;
        if let Some(slot) = app.project.clip_mut(id) {
            *slot = c.clone();
        }
        if speed_changed {
            // Keep the same source span: duration scales inversely with speed.
            let want = orig.duration * orig.speed / c.speed;
            if let Some(slot) = app.project.clip_mut(id) {
                slot.duration = orig.duration.min(want).max(edit::MIN_CLIP);
            }
            edit::trim_end(&mut app.project, id, orig.start + want);
            // Re-scale keyframe times.
            let k = orig.speed / c.speed;
            if let Some(slot) = app.project.clip_mut(id) {
                for p in TransformProp::ALL {
                    for key in &mut slot.transform.get_mut(p).keys {
                        key.t *= k;
                    }
                }
            }
        }
        if c.transition_in != orig.transition_in {
            if let Some(tr) = c.transition_in {
                let d = edit::clamp_transition(&app.project, id, tr.duration);
                if let Some(slot) = app.project.clip_mut(id) {
                    slot.transition_in = Some(Transition { kind: tr.kind, duration: d });
                }
            }
        }
        let down = ui.input(|i| i.pointer.any_down());
        app.record_continuous(&format!("clip-{id}"), "Edit clip", before, down);
    }
    for a in actions {
        match a {
            Action::Detach => app.detach_audio_selected(),
            Action::LoadCube => app.load_cube_dialog(id),
        }
    }
}

enum Action {
    Detach,
    LoadCube,
}

fn video_tab(ui: &mut Ui, c: &mut Clip, lt: f64, project: &Project) {
    section(ui, "Transform");
    param_row(ui, "Position X", &mut c.transform.x, lt, -1.0..=1.0, 100.0, "%", 0.0);
    param_row(ui, "Position Y", &mut c.transform.y, lt, -1.0..=1.0, 100.0, "%", 0.0);
    param_row(ui, "Scale", &mut c.transform.scale, lt, 0.05..=5.0, 100.0, "%", 1.0);
    param_row(ui, "Rotation", &mut c.transform.rotation, lt, -180.0..=180.0, 1.0, "°", 0.0);
    param_row(ui, "Opacity", &mut c.transform.opacity, lt, 0.0..=1.0, 100.0, "%", 1.0);
    ui.label(RichText::new("◆ adds a keyframe at the playhead; edits then animate.").small().color(theme::TEXT_DIM));

    ui.horizontal(|ui| {
        label(ui, "Quick");
        if ui.small_button("Fit").clicked() {
            c.transform.scale = Param::new(1.0);
            c.transform.x = Param::new(0.0);
            c.transform.y = Param::new(0.0);
        }
        if ui.small_button("Fill").on_hover_text("Scale up to cover the whole canvas").clicked() {
            if let Some(m) = c.media_id().and_then(|id| project.media(id)) {
                let ca = project.settings.aspect();
                let ma = m.aspect();
                let s = if ma > ca { ma / ca } else { ca / ma };
                c.transform.scale = Param::new(s);
                c.transform.x = Param::new(0.0);
                c.transform.y = Param::new(0.0);
            }
        }
        ui.toggle_value(&mut c.flip_h, "⇋ Flip H");
        ui.toggle_value(&mut c.flip_v, "⇵ Flip V");
    });

    section(ui, "Crop");
    let mut crop = c.crop;
    for (name, v) in [("Left", &mut crop.left), ("Right", &mut crop.right), ("Top", &mut crop.top), ("Bottom", &mut crop.bottom)] {
        let mut pct = *v * 100.0;
        if slider_row(ui, name, &mut pct, 0.0..=49.0, "%") {
            *v = pct / 100.0;
        }
    }
    c.crop = crop;

    section(ui, "Blend");
    ui.horizontal(|ui| {
        label(ui, "Mode");
        egui::ComboBox::from_id_salt("blend").selected_text(c.blend.label()).show_ui(ui, |ui| {
            for b in BlendMode::ALL {
                ui.selectable_value(&mut c.blend, b, b.label());
            }
        });
    });
    if let ClipContent::Solid { color } = &mut c.content {
        section(ui, "Color");
        ui.horizontal(|ui| {
            label(ui, "Fill");
            color4(ui, color);
        });
    }
}

fn element_tab(ui: &mut Ui, c: &mut Clip, fonts: &[String]) {
    let ClipContent::Element(e) = &mut c.content else { return };
    use ElementKind as K;
    ui.label(RichText::new(e.kind.description()).small().color(theme::TEXT_DIM));
    let text_row = |ui: &mut Ui, name: &str, s: &mut String| {
        ui.horizontal(|ui| {
            label(ui, name);
            ui.add(egui::TextEdit::singleline(s).desired_width(f32::INFINITY));
        });
    };
    let num_row = |ui: &mut Ui, name: &str, v: &mut f32, speed: f64| {
        ui.horizontal(|ui| {
            label(ui, name);
            ui.add(egui::DragValue::new(v).speed(speed));
        });
    };
    let mut has_text = true;
    match e.kind {
        K::NumberCounter => {
            section(ui, "Counter");
            e.values.resize(2, 0.0);
            let (a, b) = e.values.split_at_mut(1);
            num_row(ui, "From", &mut a[0], 10.0);
            num_row(ui, "To", &mut b[0], 10.0);
            text_row(ui, "Prefix", &mut e.subtitle);
            text_row(ui, "Caption", &mut e.title);
        }
        K::ProgressBar => {
            section(ui, "Progress");
            e.values.resize(1, 100.0);
            text_row(ui, "Label", &mut e.title);
            ui.horizontal(|ui| {
                label(ui, "Percent");
                ui.add(egui::Slider::new(&mut e.values[0], 0.0..=100.0).suffix("%").max_decimals(0));
            });
        }
        K::BarChart | K::ColumnChart | K::PieChart | K::LineChart => {
            section(ui, "Chart");
            text_row(ui, "Title", &mut e.title);
            let n = e.values.len().max(e.labels.len());
            e.values.resize(n, 0.0);
            e.labels.resize(n, String::new());
            let mut remove = None;
            for i in 0..n {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut e.labels[i]).desired_width(90.0));
                    ui.add(egui::DragValue::new(&mut e.values[i]).speed(0.5));
                    if ui.small_button("✕").on_hover_text("Remove row").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                e.values.remove(i);
                e.labels.remove(i);
            }
            if n < 12 && ui.small_button("+ Add row").clicked() {
                e.labels.push(format!("Item {}", n + 1));
                e.values.push(e.values.last().copied().unwrap_or(10.0));
            }
        }
        K::NameLowerThird | K::LocationLowerThird => {
            section(ui, "Text");
            text_row(ui, if e.kind == K::NameLowerThird { "Name" } else { "Place" }, &mut e.title);
            text_row(ui, if e.kind == K::NameLowerThird { "Role" } else { "Detail" }, &mut e.subtitle);
        }
        K::Callout => {
            section(ui, "Text");
            text_row(ui, "Text", &mut e.title);
        }
        K::SubscribeButton => {
            section(ui, "Button");
            text_row(ui, "Label", &mut e.title);
            text_row(ui, "After click", &mut e.subtitle);
        }
        K::ChatBubbles => {
            section(ui, "Messages (one per line)");
            let mut all = e.labels.join("\n");
            if ui.add(egui::TextEdit::multiline(&mut all).desired_rows(4).desired_width(f32::INFINITY)).changed() {
                e.labels = all.lines().map(str::to_owned).collect();
            }
        }
        _ => has_text = false,
    }
    section(ui, "Colours");
    ui.horizontal(|ui| {
        label(ui, "Main");
        color4(ui, &mut e.color);
    });
    ui.horizontal(|ui| {
        label(ui, "Accent");
        color4(ui, &mut e.accent);
    });
    if has_text {
        ui.horizontal(|ui| {
            label(ui, "Font");
            egui::ComboBox::from_id_salt("el-font").selected_text(&e.font).width(170.0).show_ui(ui, |ui| {
                for f in fonts {
                    ui.selectable_value(&mut e.font, f.clone(), f);
                }
            });
        });
    }
    if ui.button("Reset content").clicked() {
        *e = ElementContent::new(e.kind);
    }
}

fn text_tab(ui: &mut Ui, c: &mut Clip, fonts: &[String]) {
    // Apply a style template but keep the typed text.
    let mut chosen = None;
    ui.horizontal(|ui| {
        label(ui, "Style");
        egui::ComboBox::from_id_salt("text-style").selected_text("Apply a style…").width(170.0).show_ui(ui, |ui| {
            for st in lumacut_core::presets::text_styles() {
                if ui.selectable_label(false, st.name).clicked() {
                    chosen = Some(st);
                }
            }
        });
    });
    if let Some(st) = chosen {
        if let ClipContent::Text(tc) = &c.content {
            let text = tc.text.clone();
            let (x, y) = (c.transform.x.clone(), c.transform.y.clone());
            st.apply_to(c);
            c.transform.x = x;
            c.transform.y = y;
            c.content = ClipContent::Text(TextContent { text, ..st.content.clone() });
        }
    }
    let ClipContent::Text(tc) = &mut c.content else { return };
    section(ui, "Text");
    ui.add(egui::TextEdit::multiline(&mut tc.text).desired_rows(3).desired_width(f32::INFINITY));
    let first: String = tc.text.lines().next().unwrap_or("Text").chars().take(24).collect();
    if !first.is_empty() {
        c.name = first;
    }
    ui.horizontal(|ui| {
        label(ui, "Font");
        egui::ComboBox::from_id_salt("font").selected_text(&tc.font).width(170.0).show_ui(ui, |ui| {
            for f in fonts {
                ui.selectable_value(&mut tc.font, f.clone(), f);
            }
        });
    });
    ui.horizontal(|ui| {
        label(ui, "Size");
        ui.add(egui::Slider::new(&mut tc.size, 12.0..=400.0).max_decimals(0));
    });
    ui.horizontal(|ui| {
        label(ui, "Color");
        color4(ui, &mut tc.color);
        ui.add_space(8.0);
        for (a, l) in [(TextAlign::Left, "⬅"), (TextAlign::Center, "⬌"), (TextAlign::Right, "➡")] {
            ui.selectable_value(&mut tc.align, a, l);
        }
    });
    ui.horizontal(|ui| {
        label(ui, "Line spacing");
        ui.add(egui::Slider::new(&mut tc.line_spacing, 0.7..=2.5));
    });
    ui.horizontal(|ui| {
        label(ui, "Letter spacing");
        ui.add(egui::Slider::new(&mut tc.letter_spacing, -0.1..=1.0).max_decimals(2));
    });
    ui.horizontal(|ui| {
        label(ui, "Gradient");
        let mut on = tc.gradient.is_some();
        if ui.checkbox(&mut on, "").changed() {
            tc.gradient = if on { Some([255, 80, 160, 255]) } else { None };
        }
        if let Some(g) = &mut tc.gradient {
            color4(ui, g);
            ui.label(RichText::new("bottom colour").small().color(theme::TEXT_DIM));
        }
    });
    section(ui, "Stroke, glow & shadow");
    ui.horizontal(|ui| {
        label(ui, "Glow");
        ui.add(egui::Slider::new(&mut tc.glow, 0.0..=60.0).max_decimals(0));
        color4(ui, &mut tc.glow_color);
    });
    ui.horizontal(|ui| {
        label(ui, "Outline");
        ui.add(egui::Slider::new(&mut tc.outline_width, 0.0..=24.0).max_decimals(1));
        color4(ui, &mut tc.outline_color);
    });
    ui.horizontal(|ui| {
        label(ui, "Shadow");
        ui.checkbox(&mut tc.shadow, "");
        color4(ui, &mut tc.shadow_color);
    });
    ui.horizontal(|ui| {
        label(ui, "Background");
        let mut on = tc.background.is_some();
        if ui.checkbox(&mut on, "").changed() {
            tc.background = if on { Some([0, 0, 0, 170]) } else { None };
        }
        if let Some(bg) = &mut tc.background {
            color4(ui, bg);
        }
    });
}

fn color_tab(ui: &mut Ui, c: &mut Clip, actions: &mut Vec<Action>) {
    section(ui, "LUT (colour grade)");
    ui.horizontal(|ui| {
        label(ui, "Look");
        let current = c.lut.as_ref().map(|l| l.label()).unwrap_or_else(|| "None".into());
        egui::ComboBox::from_id_salt("lut").selected_text(current).width(170.0).show_ui(ui, |ui| {
            if ui.selectable_label(c.lut.is_none(), "None").clicked() {
                c.lut = None;
            }
            for look in LutLook::ALL {
                let sel = c.lut == Some(LutChoice::Builtin(look));
                if ui.selectable_label(sel, look.label()).on_hover_text(look.description()).clicked() {
                    c.lut = Some(LutChoice::Builtin(look));
                }
            }
        });
    });
    ui.horizontal(|ui| {
        label(ui, "");
        if ui.button("Load .cube…").on_hover_text("Use a 3D LUT file from your camera maker or a colourist").clicked() {
            actions.push(Action::LoadCube);
        }
    });
    if let Some(LutChoice::File(path)) = &c.lut {
        let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ok = c.lut.as_ref().and_then(|l| l.resolve()).is_some();
        let txt = if ok { RichText::new(name).small().color(theme::TEXT_DIM) } else { RichText::new(format!("{name} (missing)")).small().color(theme::DANGER) };
        ui.label(txt).on_hover_text(path);
    }
    if c.lut.is_some() {
        let mut s = c.lut_strength * 100.0;
        if slider_row(ui, "Strength", &mut s, 0.0..=100.0, "%") {
            c.lut_strength = s / 100.0;
        }
    }
    section(ui, "Filter");
    ui.horizontal(|ui| {
        label(ui, "Preset");
        egui::ComboBox::from_id_salt("filter").selected_text(c.filter.label()).show_ui(ui, |ui| {
            for f in FilterPreset::ALL {
                ui.selectable_value(&mut c.filter, f, f.label());
            }
        });
    });
    if c.filter != FilterPreset::None {
        ui.horizontal(|ui| {
            label(ui, "Strength");
            let mut s = c.filter_strength * 100.0;
            if ui.add(egui::Slider::new(&mut s, 0.0..=100.0).suffix("%").max_decimals(0)).changed() {
                c.filter_strength = s / 100.0;
            }
        });
    }
    section(ui, "Adjust");
    let a = &mut c.color;
    for (name, v) in [
        ("Brightness", &mut a.brightness),
        ("Contrast", &mut a.contrast),
        ("Saturation", &mut a.saturation),
        ("Exposure", &mut a.exposure),
        ("Temperature", &mut a.temperature),
        ("Tint", &mut a.tint),
        ("Highlights", &mut a.highlights),
        ("Shadows", &mut a.shadows),
        ("Vignette", &mut a.vignette),
    ] {
        let mut pct = *v * 100.0;
        if slider_row(ui, name, &mut pct, -100.0..=100.0, "") {
            *v = pct / 100.0;
        }
    }
    if ui.button("Reset all").clicked() {
        c.color = ColorAdjust::default();
        c.filter = FilterPreset::None;
    }
}

fn audio_tab(ui: &mut Ui, c: &mut Clip, actions: &mut Vec<Action>, track_kind: TrackKind) {
    section(ui, "Volume");
    ui.horizontal(|ui| {
        label(ui, "Volume");
        let mut db = if c.volume <= 0.0 { -60.0 } else { 20.0 * c.volume.log10() };
        if ui.add(egui::Slider::new(&mut db, -60.0..=12.0).suffix(" dB").max_decimals(1)).changed() {
            c.volume = if db <= -59.9 { 0.0 } else { 10f32.powf(db / 20.0) };
        }
        let muted = c.volume <= 0.0;
        if ui.selectable_label(muted, "🔇").on_hover_text("Mute clip").clicked() {
            c.volume = if muted { 1.0 } else { 0.0 };
        }
    });
    section(ui, "Fades");
    let max = c.duration / 2.0;
    ui.horizontal(|ui| {
        label(ui, "Fade in");
        ui.add(egui::Slider::new(&mut c.audio_fade_in, 0.0..=max.max(0.1)).suffix(" s").max_decimals(2));
    });
    ui.horizontal(|ui| {
        label(ui, "Fade out");
        ui.add(egui::Slider::new(&mut c.audio_fade_out, 0.0..=max.max(0.1)).suffix(" s").max_decimals(2));
    });
    section(ui, "Enhance");
    ui.checkbox(&mut c.denoise, "Reduce noise (FFT denoiser)");
    if track_kind == TrackKind::Video {
        ui.add_space(6.0);
        if ui.button("♪ Extract audio to audio track").clicked() {
            actions.push(Action::Detach);
        }
    }
}

fn speed_tab(ui: &mut Ui, c: &mut Clip) {
    section(ui, "Speed");
    ui.horizontal(|ui| {
        label(ui, "Speed");
        let mut s = c.speed as f32;
        if ui.add(egui::Slider::new(&mut s, 0.25..=4.0).logarithmic(true).suffix("x").max_decimals(2)).changed() {
            c.speed = s as f64;
        }
    });
    ui.horizontal_wrapped(|ui| {
        label(ui, "Presets");
        for s in [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0] {
            if ui.selectable_label((c.speed - s).abs() < 1e-6, format!("{s}x")).clicked() {
                c.speed = s;
            }
        }
    });
    ui.label(RichText::new("Pitch is preserved. Clip length adjusts automatically.").small().color(theme::TEXT_DIM));
    section(ui, "Freeze");
    ui.checkbox(&mut c.freeze, "Hold first frame (freeze frame)");
}

fn anim_combo(ui: &mut Ui, id: &str, a: &mut Option<Animation>, max: f64, text: bool) {
    ui.horizontal(|ui| {
        label(ui, if id == "in" { "In" } else { "Out" });
        let cur = a.map(|x| x.kind.label()).unwrap_or("None");
        egui::ComboBox::from_id_salt(format!("anim-{id}")).selected_text(cur).width(120.0).show_ui(ui, |ui| {
            if ui.selectable_label(a.is_none(), "None").clicked() {
                *a = None;
            }
            for k in AnimKind::ALL {
                if k.text_only() && !text {
                    continue;
                }
                if ui.selectable_label(a.map(|x| x.kind) == Some(k), k.label()).clicked() {
                    let d = a.map(|x| x.duration).unwrap_or(0.5).min(max);
                    *a = Some(Animation { kind: k, duration: d });
                }
            }
        });
        if let Some(an) = a {
            ui.add(egui::Slider::new(&mut an.duration, 0.1..=max.max(0.1)).suffix(" s").max_decimals(2));
        }
    });
}

fn animation_tab(ui: &mut Ui, c: &mut Clip, project: &Project, id: Id) {
    section(ui, "Clip animation");
    let max = (c.duration / 2.0).min(5.0);
    let text = c.is_text();
    anim_combo(ui, "in", &mut c.anim_in, max, text);
    anim_combo(ui, "out", &mut c.anim_out, max, text);

    section(ui, "Loop animation");
    ui.horizontal(|ui| {
        label(ui, "Loop");
        let cur = c.anim_loop.map(|l| l.kind.label()).unwrap_or("None");
        egui::ComboBox::from_id_salt("anim-loop").selected_text(cur).width(120.0).show_ui(ui, |ui| {
            if ui.selectable_label(c.anim_loop.is_none(), "None").clicked() {
                c.anim_loop = None;
            }
            for k in LoopKind::ALL {
                if ui.selectable_label(c.anim_loop.map(|l| l.kind) == Some(k), k.label()).clicked() {
                    let (speed, amount) = c.anim_loop.map(|l| (l.speed, l.amount)).unwrap_or((1.0, 1.0));
                    c.anim_loop = Some(LoopAnim { kind: k, speed, amount });
                }
            }
        });
    });
    if let Some(l) = &mut c.anim_loop {
        ui.horizontal(|ui| {
            label(ui, "Speed");
            ui.add(egui::Slider::new(&mut l.speed, 0.1..=4.0).logarithmic(true).suffix("x").max_decimals(2));
        });
        ui.horizontal(|ui| {
            label(ui, "Amount");
            ui.add(egui::Slider::new(&mut l.amount, 0.0..=3.0).max_decimals(2));
        });
    }

    section(ui, "Transition (into this clip)");
    ui.horizontal(|ui| {
        label(ui, "Type");
        let cur = c.transition_in.map(|t| t.kind.label()).unwrap_or("None");
        egui::ComboBox::from_id_salt("trans").selected_text(cur).width(120.0).show_ui(ui, |ui| {
            if ui.selectable_label(c.transition_in.is_none(), "None").clicked() {
                c.transition_in = None;
            }
            for k in TransitionKind::ALL {
                if ui.selectable_label(c.transition_in.map(|t| t.kind) == Some(k), k.label()).clicked() {
                    let d = c.transition_in.map(|t| t.duration).unwrap_or(0.6);
                    c.transition_in = Some(Transition { kind: k, duration: d });
                }
            }
        });
    });
    if let Some(tr) = &mut c.transition_in {
        let maxd = edit::clamp_transition(project, id, 5.0);
        ui.horizontal(|ui| {
            label(ui, "Duration");
            ui.add(egui::Slider::new(&mut tr.duration, 0.1..=maxd.max(0.1)).suffix(" s").max_decimals(2));
        });
    }
    ui.label(
        RichText::new("Transitions blend from the clip before (or the layers below) into this clip.")
            .small()
            .color(theme::TEXT_DIM),
    );
}

fn effects_tab(ui: &mut Ui, c: &mut Clip) {
    section(ui, if c.is_adjustment() { "Effects (applied to everything below)" } else { "Effects" });
    let mut remove = None;
    let mut swap = None;
    let n = c.effects.len();
    for (i, e) in c.effects.iter_mut().enumerate() {
        egui::Frame::group(ui.style()).inner_margin(6.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut e.enabled, RichText::new(e.kind.label()).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✕").on_hover_text("Remove effect").clicked() {
                        remove = Some(i);
                    }
                    if i + 1 < n && ui.small_button("▼").on_hover_text("Move down").clicked() {
                        swap = Some((i, i + 1));
                    }
                    if i > 0 && ui.small_button("▲").on_hover_text("Move up").clicked() {
                        swap = Some((i, i - 1));
                    }
                });
            });
            ui.horizontal(|ui| {
                label(ui, "Intensity");
                ui.add(egui::Slider::new(&mut e.intensity, 0.0..=1.0).max_decimals(2));
            });
            if e.kind.is_animated() {
                ui.horizontal(|ui| {
                    label(ui, "Speed");
                    ui.add(egui::Slider::new(&mut e.speed, 0.1..=4.0).logarithmic(true).suffix("x").max_decimals(2));
                });
            }
        });
    }
    if let Some(i) = remove {
        c.effects.remove(i);
    }
    if let Some((a, b)) = swap {
        c.effects.swap(a, b);
    }
    ui.horizontal(|ui| {
        label(ui, "Add");
        egui::ComboBox::from_id_salt("add-effect").selected_text("+ Effect…").width(170.0).show_ui(ui, |ui| {
            for cat in EffectCategory::ALL {
                ui.label(RichText::new(cat.label()).small().color(theme::TEXT_DIM));
                for k in EffectKind::ALL.into_iter().filter(|k| k.category() == cat) {
                    if ui.selectable_label(false, k.label()).on_hover_text(k.description()).clicked() {
                        c.effects.push(Effect::new(k));
                    }
                }
            }
        });
    });
    if c.is_adjustment() {
        ui.label(
            RichText::new("Effect layers also apply their Color tab to the layers below. Drag the clip to change when it applies.")
                .small()
                .color(theme::TEXT_DIM),
        );
        return;
    }
    section(ui, "Chroma key (green screen)");
    let mut on = c.chroma_key.is_some();
    if ui.checkbox(&mut on, "Remove background color").changed() {
        c.chroma_key = if on { Some(ChromaKey::default()) } else { None };
    }
    if let Some(k) = &mut c.chroma_key {
        ui.horizontal(|ui| {
            label(ui, "Key color");
            color3(ui, &mut k.color);
            if ui.small_button("Green").clicked() {
                k.color = [0, 255, 0];
            }
            if ui.small_button("Blue").clicked() {
                k.color = [0, 70, 255];
            }
        });
        ui.horizontal(|ui| {
            label(ui, "Similarity");
            ui.add(egui::Slider::new(&mut k.similarity, 0.0..=1.0));
        });
        ui.horizontal(|ui| {
            label(ui, "Smoothness");
            ui.add(egui::Slider::new(&mut k.smoothness, 0.0..=1.0));
        });
        ui.horizontal(|ui| {
            label(ui, "Spill");
            ui.add(egui::Slider::new(&mut k.spill, 0.0..=1.0));
        });
    }
    section(ui, "Blend mode");
    ui.horizontal_wrapped(|ui| {
        for b in BlendMode::ALL {
            ui.selectable_value(&mut c.blend, b, b.label());
        }
    });
}

/// Project settings (also shown in a modal from the Edit menu).
pub fn project_settings(app: &mut LumacutApp, ui: &mut Ui) {
    let mut s = app.project.settings.clone();
    let mut name = app.project.name.clone();
    section(ui, "General");
    ui.horizontal(|ui| {
        label(ui, "Name");
        ui.text_edit_singleline(&mut name);
    });
    section(ui, "Canvas");
    ui.horizontal(|ui| {
        label(ui, "Size");
        ui.add(egui::DragValue::new(&mut s.width).range(16..=7680).suffix(" w"));
        ui.label("×");
        ui.add(egui::DragValue::new(&mut s.height).range(16..=4320).suffix(" h"));
    });
    ui.horizontal_wrapped(|ui| {
        label(ui, "Presets");
        for (l, w, h) in [("1080p", 1920, 1080), ("Vertical", 1080, 1920), ("Square", 1080, 1080), ("4:5", 1080, 1350), ("720p", 1280, 720), ("4K", 3840, 2160)] {
            if ui.small_button(l).clicked() {
                s.width = w;
                s.height = h;
            }
        }
    });
    ui.horizontal(|ui| {
        label(ui, "Frame rate");
        egui::ComboBox::from_id_salt("fps").selected_text(format!("{} fps", s.fps)).show_ui(ui, |ui| {
            for f in [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 60.0] {
                ui.selectable_value(&mut s.fps, f, format!("{f} fps"));
            }
        });
    });
    ui.horizontal(|ui| {
        label(ui, "Background");
        color3(ui, &mut s.background);
    });
    s.width = (s.width / 2 * 2).max(16);
    s.height = (s.height / 2 * 2).max(16);
    if s != app.project.settings || name != app.project.name {
        let before = app.project.clone();
        app.project.settings = s;
        app.project.name = name;
        let down = ui.input(|i| i.pointer.any_down());
        app.record_continuous("project-settings", "Project settings", before, down);
    }

    section(ui, "Performance (this PC)");
    ui.horizontal(|ui| {
        label(ui, "Preview");
        for h in [270u32, 360, 540, 720] {
            if ui.selectable_label(app.settings.preview_height == h, format!("{h}p")).clicked() {
                app.settings.preview_height = h;
                app.engine.set_height(h);
                app.settings.save();
            }
        }
    });
    if ui.checkbox(&mut app.settings.hwaccel, "Hardware video decoding").changed()
        | ui.checkbox(&mut app.settings.use_proxies, "Use proxies in preview").changed()
    {
        app.engine.set_decode(app.settings.hwaccel, app.settings.use_proxies);
        app.settings.save();
    }
    ui.checkbox(&mut app.settings.auto_add_first, "Add first imported clip to timeline");
}
