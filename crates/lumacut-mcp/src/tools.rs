//! MCP tools: project editing, previews and export.
//!
//! The server works on one "current" project file at a time. Every mutation
//! is written to disk straight away (atomically), so the Lumacut app sees it,
//! and an external change to the file (the user editing in the app) is
//! picked up before the next tool call.

use anyhow::{anyhow, bail, ensure, Context, Result};
use lumacut_core::text::FontRegistry;
use lumacut_core::*;
use lumacut_media::export::{ExportFormat, ExportSettings, ExportStatus, Quality, Speed};
use lumacut_media::video::{DecodeOptions, MediaFrameSource};
use serde_json::{json, Map, Value};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const MAX_UNDO: usize = 40;

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// `WhipLeft` -> `whip_left`.
fn snake(s: &str) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if ch.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn id_of<T: Debug>(v: T) -> String {
    snake(&format!("{v:?}"))
}

fn ids<T: Debug + Copy>(all: &[T]) -> Vec<String> {
    all.iter().map(|v| id_of(*v)).collect()
}

/// Find an enum value by id (`whip_left`), variant name or label.
fn pick<T: Debug + Copy>(all: &[T], label: impl Fn(T) -> &'static str, key: &str, what: &str) -> Result<T> {
    let k = norm(key);
    all.iter()
        .copied()
        .find(|v| norm(&format!("{v:?}")) == k || norm(label(*v)) == k)
        .ok_or_else(|| anyhow!("Unknown {what} `{key}`. Valid values: {}", ids(all).join(", ")))
}

fn lut_id(l: &LutChoice) -> String {
    match l {
        LutChoice::Builtin(k) => id_of(*k),
        LutChoice::File(p) => p.clone(),
    }
}

fn is_none_word(s: &str) -> bool {
    matches!(norm(s).as_str(), "none" | "off" | "remove" | "")
}

fn hex(c: [u8; 4]) -> String {
    if c[3] == 255 {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
    }
}

fn parse_color(v: &Value) -> Result<[u8; 4]> {
    if let Some(a) = v.as_array() {
        let n: Vec<u8> = a.iter().filter_map(Value::as_f64).map(|x| x.clamp(0.0, 255.0) as u8).collect();
        ensure!(n.len() == 3 || n.len() == 4, "colour arrays need 3 or 4 numbers");
        return Ok([n[0], n[1], n[2], *n.get(3).unwrap_or(&255)]);
    }
    let s = v.as_str().ok_or_else(|| anyhow!("colours are \"#rrggbb\" strings"))?.trim();
    let named = match s.to_lowercase().as_str() {
        "white" => Some("#ffffff"),
        "black" => Some("#000000"),
        "red" => Some("#ff3b30"),
        "green" => Some("#34c759"),
        "blue" => Some("#0a84ff"),
        "yellow" => Some("#ffd60a"),
        "orange" => Some("#ff9f0a"),
        "pink" => Some("#ff6ba8"),
        "purple" => Some("#bf5af2"),
        "cyan" => Some("#00dcff"),
        "gray" | "grey" => Some("#8e8e93"),
        _ => None,
    };
    let h = named.unwrap_or(s).trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map_err(|_| anyhow!("bad colour `{s}`"));
    match h.len() {
        6 => Ok([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Ok([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        3 => {
            let d = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).map(|v| v * 17).map_err(|_| anyhow!("bad colour `{s}`"));
            Ok([d(0)?, d(1)?, d(2)?, 255])
        }
        _ => bail!("bad colour `{s}`: use #rrggbb or #rrggbbaa"),
    }
}

// ---------------------------------------------------------------------------
// Arguments
// ---------------------------------------------------------------------------

struct Args<'a>(&'a Value);

impl Args<'_> {
    fn get(&self, k: &str) -> Option<&Value> {
        self.0.get(k).filter(|v| !v.is_null())
    }
    fn str(&self, k: &str) -> Option<&str> {
        self.get(k).and_then(Value::as_str)
    }
    fn req_str(&self, k: &str) -> Result<&str> {
        self.str(k).ok_or_else(|| anyhow!("missing required argument `{k}`"))
    }
    fn f64(&self, k: &str) -> Result<Option<f64>> {
        match self.get(k) {
            None => Ok(None),
            Some(v) => v
                .as_f64()
                .or_else(|| v.as_str().and_then(|s| s.trim().trim_end_matches('s').parse().ok()))
                .map(Some)
                .ok_or_else(|| anyhow!("`{k}` must be a number")),
        }
    }
    fn f32(&self, k: &str) -> Result<Option<f32>> {
        Ok(self.f64(k)?.map(|v| v as f32))
    }
    fn req_f64(&self, k: &str) -> Result<f64> {
        self.f64(k)?.ok_or_else(|| anyhow!("missing required argument `{k}`"))
    }
    fn bool(&self, k: &str) -> Option<bool> {
        self.get(k).and_then(Value::as_bool)
    }
    fn id(&self, k: &str) -> Result<Option<Id>> {
        Ok(self.f64(k)?.map(|v| v as Id))
    }
    fn req_id(&self, k: &str) -> Result<Id> {
        self.id(k)?.ok_or_else(|| anyhow!("missing required argument `{k}`"))
    }
    fn color(&self, k: &str) -> Result<Option<[u8; 4]>> {
        self.get(k).map(parse_color).transpose().with_context(|| format!("argument `{k}`"))
    }
}

// ---------------------------------------------------------------------------
// Keyframes
// ---------------------------------------------------------------------------

const KEY_PROPS: &[&str] = &[
    "x",
    "y",
    "scale",
    "rotation",
    "opacity",
    "brightness",
    "contrast",
    "saturation",
    "exposure",
    "temperature",
    "tint",
    "highlights",
    "shadows",
    "vignette",
    "filter_strength",
    "lut_strength",
    "volume",
    "effect_intensity",
];

fn key_prop(name: &str, effect_index: Option<Id>) -> Result<AnimProp> {
    Ok(match norm(name).as_str() {
        "x" | "positionx" => AnimProp::X,
        "y" | "positiony" => AnimProp::Y,
        "scale" | "zoom" => AnimProp::Scale,
        "rotation" | "rotate" => AnimProp::Rotation,
        "opacity" | "alpha" => AnimProp::Opacity,
        "brightness" => AnimProp::Brightness,
        "contrast" => AnimProp::Contrast,
        "saturation" => AnimProp::Saturation,
        "exposure" => AnimProp::Exposure,
        "temperature" => AnimProp::Temperature,
        "tint" => AnimProp::Tint,
        "highlights" => AnimProp::Highlights,
        "shadows" => AnimProp::Shadows,
        "vignette" => AnimProp::Vignette,
        "filterstrength" | "filter" => AnimProp::FilterStrength,
        "lutstrength" | "lut" => AnimProp::LutStrength,
        "volume" | "gain" => AnimProp::Volume,
        s if s.starts_with("effectintensity") || s == "intensity" => {
            let i = effect_index.or_else(|| s.trim_start_matches("effectintensity").parse().ok()).unwrap_or(0);
            AnimProp::EffectIntensity(i.min(255) as u8)
        }
        other => bail!("unknown property `{other}`: use one of {}", KEY_PROPS.join(", ")),
    })
}

/// Multiplier from stored units to the units the tools use.
fn key_value_out(p: AnimProp, v: f32) -> f32 {
    if AnimProp::COLOR.contains(&p) || p == AnimProp::FilterStrength {
        v * 100.0
    } else {
        v
    }
}

fn key_value_in(p: AnimProp, v: f32) -> f32 {
    let (lo, hi) = p.range();
    match p {
        AnimProp::X | AnimProp::Y | AnimProp::Rotation => v,
        AnimProp::Scale => v.clamp(0.01, 20.0),
        _ if AnimProp::COLOR.contains(&p) || p == AnimProp::FilterStrength => (v / 100.0).clamp(lo, hi),
        _ => v.clamp(lo, hi),
    }
}

fn key_json(c: &Clip, kf: &Keyframe, scale: f32) -> Value {
    let mut o = json!({ "time": round3(c.start + kf.t), "value": r32(kf.v * scale) });
    if kf.ease != Ease::EaseInOut {
        o["ease"] = json!(id_of(kf.ease));
    }
    if let Some(cv) = kf.curve {
        o["curve"] = json!(cv.map(r32));
    }
    o
}

fn pick_id<T: Debug + Copy>(all: &[T], key: &str, what: &str) -> Result<T> {
    let k = norm(key);
    all.iter().copied().find(|x| norm(&id_of(*x)) == k).ok_or_else(|| anyhow!("unknown {what} `{key}`"))
}

// ---------------------------------------------------------------------------
// Tool definitions
// ---------------------------------------------------------------------------

fn s(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}
fn n(desc: &str) -> Value {
    json!({ "type": "number", "description": desc })
}
fn b(desc: &str) -> Value {
    json!({ "type": "boolean", "description": desc })
}
fn e(values: Vec<String>, desc: &str) -> Value {
    json!({ "type": "string", "enum": values, "description": desc })
}
fn with_none(mut v: Vec<String>) -> Vec<String> {
    v.insert(0, "none".into());
    v
}

fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

fn tool(name: &str, title: &str, desc: &str, input: Value, read_only: bool, destructive: bool) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": desc,
        "inputSchema": input,
        "annotations": {
            "title": title,
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "idempotentHint": read_only,
            "openWorldHint": false
        }
    })
}

fn text_props(m: &mut Map<String, Value>) {
    let fonts = "Font family name (see list_catalog fonts), e.g. \"Arial Black\", \"Impact\", \"Georgia\", \"Segoe UI Bold\"";
    for (k, v) in [
        ("font", s(fonts)),
        ("size", n("Font size in pixels on a 1080-pixel-high canvas (default 96)")),
        ("color", s("Fill colour, \"#rrggbb\" or \"#rrggbbaa\"")),
        ("gradient", s("Bottom colour of a vertical gradient fill, or \"none\"")),
        ("outline_width", n("Outline width in pixels (0 = none)")),
        ("outline_color", s("Outline colour")),
        ("glow", n("Glow radius in pixels (0 = none, 20-40 for neon)")),
        ("glow_color", s("Glow colour")),
        ("background", s("Box colour behind the text, or \"none\"")),
        ("shadow", b("Drop shadow on/off")),
        ("letter_spacing", n("Extra space between letters, in em (0 = normal, 0.2 = wide)")),
        ("align", e(vec!["left".into(), "center".into(), "right".into()], "Alignment of multi-line text")),
    ] {
        m.insert(k.into(), v);
    }
}

fn anim_props(m: &mut Map<String, Value>) {
    let anims = with_none(ids(&AnimKind::ALL));
    m.insert("anim_in".into(), e(anims.clone(), "Entrance animation (letters_* and typewriter are text-only)"));
    m.insert("anim_in_duration".into(), n("Entrance animation length in seconds (default 0.5)"));
    m.insert("anim_out".into(), e(anims, "Exit animation"));
    m.insert("anim_out_duration".into(), n("Exit animation length in seconds (default 0.5)"));
    m.insert("loop".into(), e(with_none(ids(&LoopKind::ALL)), "Looping animation for the whole clip (pulse, float, shake, wave, ...)"));
    m.insert("loop_speed".into(), n("Loop speed multiplier (default 1)"));
    m.insert("loop_amount".into(), n("Loop strength multiplier (default 1)"));
}

fn transform_props(m: &mut Map<String, Value>) {
    for (k, v) in [
        ("x", n("Horizontal centre offset as a fraction of the canvas width (0 = centre, -0.5 = left edge)")),
        ("y", n("Vertical centre offset as a fraction of the canvas height (0 = centre, 0.5 = bottom edge)")),
        ("scale", n("Scale (1 = fit the canvas)")),
        ("rotation", n("Rotation in degrees, clockwise")),
        ("opacity", n("Opacity 0..1")),
    ] {
        m.insert(k.into(), v);
    }
}

fn element_props(create: bool) -> Map<String, Value> {
    let mut m = Map::new();
    if create {
        m.insert("element".into(), e(ids(&ElementKind::ALL), "Element (see list_catalog elements)"));
        m.insert("start".into(), n("Timeline start in seconds (default 0)"));
        m.insert("duration".into(), n("Duration in seconds (default 4, backgrounds 5)"));
    } else {
        m.insert("clip_id".into(), n("Element clip"));
    }
    for (k, v) in [
        ("title", s("Main text: name, place, caption, chart title, button label, callout text")),
        ("subtitle", s("Second text: role, detail, counter prefix (e.g. \"$\"), button text after the click")),
        ("values", json!({ "type": "array", "items": { "type": "number" }, "description": "Numbers: chart values, counter [from, to], progress [percent]" })),
        ("labels", json!({ "type": "array", "items": { "type": "string" }, "description": "Chart labels, or chat messages" })),
        ("color", s("Main colour \"#rrggbb\"")),
        ("accent", s("Accent colour \"#rrggbb\"")),
        ("font", s("Font family name")),
    ] {
        m.insert(k.into(), v);
    }
    if create {
        transform_props(&mut m);
    }
    m
}

fn apply_element_args(e: &mut ElementContent, a: &Args) -> Result<()> {
    if let Some(v) = a.str("title") {
        e.title = v.replace("\\n", "\n");
    }
    if let Some(v) = a.str("subtitle") {
        e.subtitle = v.to_owned();
    }
    if let Some(v) = a.get("values") {
        let arr = v.as_array().ok_or_else(|| anyhow!("`values` must be an array of numbers"))?;
        e.values = arr.iter().map(|x| x.as_f64().map(|f| f as f32).ok_or_else(|| anyhow!("`values` must contain numbers"))).collect::<Result<_>>()?;
    }
    if let Some(v) = a.get("labels") {
        let arr = v.as_array().ok_or_else(|| anyhow!("`labels` must be an array of strings"))?;
        e.labels = arr.iter().map(|x| x.as_str().map(str::to_owned).unwrap_or_else(|| x.to_string())).collect();
    }
    if let Some(v) = a.get("color") {
        e.color = parse_color(v)?;
    }
    if let Some(v) = a.get("accent") {
        e.accent = parse_color(v)?;
    }
    if let Some(v) = a.str("font") {
        e.font = v.to_owned();
    }
    Ok(())
}

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

pub fn definitions() -> Vec<Value> {
    let effects = ids(&EffectKind::ALL);
    let transitions = ids(&TransitionKind::ALL);
    let styles: Vec<String> = presets::text_styles().iter().map(|s| s.id.to_string()).collect();
    let filters = ids(&FilterPreset::ALL);
    let aspects: Vec<String> = ["16:9", "9:16", "1:1", "4:5", "21:9", "4:3"].iter().map(|s| s.to_string()).collect();
    let resolutions: Vec<String> = ["480p", "720p", "1080p", "1440p", "4k"].iter().map(|s| s.to_string()).collect();

    let mut text = obj(json!({
        "text": s("The text (use \\n for line breaks)"),
        "style": e(styles, "Text style template (see list_catalog text_styles). Explicit options below override it."),
        "start": n("Timeline start in seconds (default 0)"),
        "duration": n("Duration in seconds (default 3)"),
    }));
    text_props(&mut text);
    transform_props(&mut text);
    anim_props(&mut text);

    let mut update = obj(json!({
        "clip_id": n("Clip to change"),
        "name": s("Clip name shown on the timeline"),
        "start": n("Move the clip to this timeline time (seconds)"),
        "duration": n("New duration in seconds (media clips cannot exceed their source)"),
        "speed": n("Playback speed 0.25..4 (duration scales to keep the same footage)"),
        "volume": n("Audio gain 0..4 (1 = unchanged, 0 = mute)"),
        "fade_in": n("Audio fade-in seconds"),
        "fade_out": n("Audio fade-out seconds"),
        "flip_h": b("Mirror horizontally"),
        "flip_v": b("Mirror vertically"),
        "blend": e(ids(&BlendMode::ALL), "Blend mode with the layers below"),
        "text": s("New text (text clips only)"),
    }));
    transform_props(&mut update);
    text_props(&mut update);
    anim_props(&mut update);

    let mut adjust = obj(json!({
        "clip_id": n("Clip (or effect layer) to grade"),
        "filter": e(filters, "Look/filter preset (\"none\" to clear)"),
        "filter_strength": n("Filter strength 0..100 (default 100)"),
        "reset": b("Reset all colour settings first"),
    }));
    for k in ["brightness", "contrast", "saturation", "exposure", "temperature", "tint", "highlights", "shadows", "vignette"] {
        adjust.insert(k.into(), n(&format!("{} -100..100 (0 = unchanged)", k[..1].to_uppercase() + &k[1..])));
    }

    vec![
        tool(
            "create_project",
            "Create project",
            "Create a new, empty Lumacut project (.lcp file) and make it the current project.",
            schema(
                json!({
                    "path": s("Where to save the project, e.g. C:/Users/me/Videos/trip.lcp"),
                    "name": s("Project name (default: file name)"),
                    "aspect": e(aspects.clone(), "Canvas aspect ratio (default 16:9; 9:16 for TikTok/Reels/Shorts)"),
                    "resolution": e(resolutions.clone(), "Canvas size by its short side (default 1080p)"),
                    "fps": n("Frame rate (default 30)"),
                    "overwrite": b("Replace an existing file (default false)"),
                }),
                &["path"],
            ),
            false,
            false,
        ),
        tool(
            "open_project",
            "Open project",
            "Open an existing .lcp project and make it the current project. Returns its contents.",
            schema(json!({ "path": s("Path to a .lcp file") }), &["path"]),
            false,
            false,
        ),
        tool(
            "get_project",
            "Get project",
            "Describe the current project: canvas, duration, media, tracks and every clip with its id, timing, effects, transitions and animations.",
            schema(json!({}), &[]),
            true,
            false,
        ),
        tool(
            "update_project",
            "Update project settings",
            "Change the project name, canvas aspect/resolution, frame rate or background colour.",
            schema(
                json!({
                    "name": s("Project name"),
                    "aspect": e(aspects, "Canvas aspect ratio"),
                    "resolution": e(resolutions.clone(), "Canvas size by its short side"),
                    "fps": n("Frame rate"),
                    "background": s("Canvas background colour (#rrggbb)"),
                }),
                &[],
            ),
            false,
            false,
        ),
        tool(
            "import_media",
            "Import media",
            "Import video, image or audio files. By default each is appended to the end of the main track (audio goes to an audio track).",
            schema(
                json!({
                    "paths": { "type": "array", "items": { "type": "string" }, "description": "Absolute paths of media files" },
                    "add_to_timeline": b("Place the files on the timeline (default true)"),
                    "start": n("Timeline time for the first file; later files follow it. Default: append to the end of the track"),
                    "image_duration": n("Seconds each still image is shown (default 5)"),
                }),
                &["paths"],
            ),
            false,
            false,
        ),
        tool(
            "add_text",
            "Add text",
            "Add a text clip on an overlay track. Pick a style template (neon, big_title, lower_third, typewriter, subtitle, ...) and/or set fonts, colours, glow, outline, position and animations.",
            schema(Value::Object(text), &["text"]),
            false,
            false,
        ),
        tool(
            "add_effect",
            "Add effect",
            "Add a video effect. With clip_id it is applied to that clip only; without clip_id an effect layer is created that applies the effect to everything below it between start and start+duration.",
            schema(
                json!({
                    "effect": e(effects.clone(), "Effect (see list_catalog effects)"),
                    "clip_id": n("Apply to this clip only"),
                    "start": n("Effect layer start (default 0)"),
                    "duration": n("Effect layer duration (default: to the end of the project)"),
                    "intensity": n("Strength 0..1 (default depends on the effect)"),
                    "speed": n("Animation speed multiplier for animated effects (default 1)"),
                }),
                &["effect"],
            ),
            false,
            false,
        ),
        tool(
            "apply_lut",
            "Apply LUT",
            "Colour-grade a clip with a LUT: a built-in look (see list_catalog luts) or a .cube file path. Use \"none\" to remove it.",
            schema(
                json!({
                    "clip_id": n("Clip to grade (video, image, text, element or an effect layer)"),
                    "lut": s(&format!("Built-in look ({}), an absolute path to a .cube file, or \"none\"", ids(&LutLook::ALL).join(", "))),
                    "strength": n("Mix 0..1 (default 1)"),
                }),
                &["clip_id", "lut"],
            ),
            false,
            false,
        ),
        tool(
            "add_element",
            "Add element",
            "Add an animated element: lower thirds, callouts, a subscribe button, chat messages, charts (bar, column, pie, line), number counter, progress bar, hand-drawn markers or animated backgrounds. Fields that are left out keep the element's sample content (see list_catalog elements for what each one uses).",
            schema(Value::Object(element_props(true)), &["element"]),
            false,
            false,
        ),
        tool(
            "update_element",
            "Update element",
            "Change an element clip's content: texts, chart values and labels, colours or font.",
            schema(Value::Object(element_props(false)), &["clip_id"]),
            false,
            false,
        ),
        tool(
            "add_sound_effect",
            "Add sound effect",
            "Add one of the built-in sound effects (whoosh, impact, pop, ding, riser, ...; see list_catalog sounds) on an audio track at a timeline time. The sounds are generated by Lumacut and free to use.",
            schema(
                json!({
                    "sound": e(SfxKind::ALL.iter().map(|k| k.id()).collect(), "Sound effect"),
                    "start": n("Timeline time in seconds (default 0)"),
                    "volume": n("Volume 0..2 (default 1)"),
                }),
                &["sound"],
            ),
            false,
            false,
        ),
        tool(
            "remove_effect",
            "Remove effect",
            "Remove effects from a clip: one by name or index, or all of them. (Delete an effect layer with delete_clip.)",
            schema(
                json!({
                    "clip_id": n("Clip"),
                    "effect": s("Effect id, or its index in the clip's effect list; omit to remove all"),
                }),
                &["clip_id"],
            ),
            false,
            true,
        ),
        tool(
            "set_transition",
            "Set transition",
            "Set the transition into a clip from the clip right before it on the same track (the clips must touch). Use \"none\" to remove.",
            schema(
                json!({
                    "clip_id": n("The incoming (second) clip"),
                    "transition": e(with_none(transitions), "Transition (see list_catalog transitions)"),
                    "duration": n("Seconds (default 0.6; limited by both clips' length)"),
                }),
                &["clip_id", "transition"],
            ),
            false,
            false,
        ),
        tool(
            "adjust_color",
            "Adjust colour",
            "Colour-grade a clip: apply a filter preset and/or adjust brightness, contrast, saturation, temperature and more. On an effect layer it grades everything below.",
            schema(Value::Object(adjust), &["clip_id"]),
            false,
            false,
        ),
        tool(
            "update_clip",
            "Update clip",
            "Change any property of a clip: timing, speed, volume, position/scale/rotation/opacity (clears keyframes of that property), text and text styling, animations and blend mode.",
            schema(Value::Object(update), &["clip_id"]),
            false,
            false,
        ),
        tool(
            "add_keyframe",
            "Add keyframe",
            "Animate a clip property over time (e.g. a slow zoom: scale 1.0 at the clip start, 1.3 at its end; a colour fade: saturation -100 then 0; music ducking: volume keyframes). \
             Values between keyframes are interpolated with the curve of the earlier keyframe. Adding a keyframe where one exists updates it. \
             Units: x/y as update_clip (fractions of the canvas), scale (1 = 100%), rotation in degrees, opacity 0..1, colour properties -100..100 (as adjust_color), \
             filter_strength 0..100, lut_strength 0..1, volume 0..4, effect_intensity 0..1 (with effect_index).",
            schema(
                json!({
                    "clip_id": n("Clip"),
                    "property": e(KEY_PROPS.iter().map(|s| s.to_string()).collect(), "Property to animate"),
                    "time": n("Timeline time in seconds (inside the clip)"),
                    "value": n("Value at that time (units above)"),
                    "effect_index": n("For effect_intensity: index of the effect on the clip (0 = first)"),
                    "ease": e(Ease::ALL.iter().map(|x| id_of(*x)).collect(), "Curve from this keyframe to the next: linear, ease_in, ease_out, ease_in_out (default), back (overshoot), bounce, elastic or hold (jump)"),
                    "curve": json!({ "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": "Custom cubic-bezier [x1, y1, x2, y2] like CSS (overrides ease), e.g. [0.2, 0.9, 0.3, 1.0]" }),
                }),
                &["clip_id", "property", "time", "value"],
            ),
            false,
            false,
        ),
        tool(
            "remove_keyframe",
            "Remove keyframes",
            "Remove keyframes from a clip. With time and property: that one keyframe. With only time: every keyframe at that time. With only property: that property's whole animation. With neither: all keyframes. The property keeps its value at the removed time.",
            schema(
                json!({
                    "clip_id": n("Clip"),
                    "property": e(KEY_PROPS.iter().map(|s| s.to_string()).collect(), "Property (optional)"),
                    "time": n("Timeline time in seconds (optional)"),
                    "effect_index": n("For effect_intensity: index of the effect"),
                }),
                &["clip_id"],
            ),
            false,
            false,
        ),
        tool(
            "split_clip",
            "Split clip",
            "Cut a clip in two at a timeline time (or every clip under that time when clip_id is omitted). Returns the new clip ids.",
            schema(json!({ "time": n("Timeline time in seconds"), "clip_id": n("Clip to split") }), &["time"]),
            false,
            false,
        ),
        tool(
            "move_clip",
            "Move clip",
            "Move a clip to a new start time and optionally to another track (a new track is created if the spot is taken).",
            schema(json!({ "clip_id": n("Clip"), "start": n("New start in seconds"), "track_id": n("Destination track id") }), &["clip_id", "start"]),
            false,
            false,
        ),
        tool(
            "delete_clip",
            "Delete clip",
            "Delete a clip. With ripple, later clips on the same track move left to close the gap.",
            schema(json!({ "clip_id": n("Clip"), "ripple": b("Close the gap (default false)") }), &["clip_id"]),
            false,
            true,
        ),
        tool("undo", "Undo", "Undo the last change made through this server.", schema(json!({}), &[]), false, false),
        tool(
            "list_catalog",
            "List catalog",
            "List what is available: effects, transitions, text_styles, animations, loop_animations, filters, luts, elements, sounds, blend_modes or fonts (omit category for everything except fonts).",
            schema(
                json!({ "category": e(
                    ["effects", "transitions", "text_styles", "animations", "loop_animations", "filters", "luts", "elements", "sounds", "blend_modes", "fonts"].iter().map(|s| s.to_string()).collect(),
                    "Category to list"
                ) }),
                &[],
            ),
            true,
            false,
        ),
        tool(
            "render_frame",
            "Render frame",
            "Render the edited video at one moment and return it as an image, to check the edit visually.",
            schema(json!({ "time": n("Timeline time in seconds (default 0)"), "width": n("Image width in pixels (default 960, max 1920)") }), &[]),
            true,
            false,
        ),
        tool(
            "render_contact_sheet",
            "Render contact sheet",
            "Render several moments spread over the video (or a time range) into one grid image, for a quick review of the whole edit.",
            schema(
                json!({
                    "count": n("Number of frames (default 6, max 16)"),
                    "columns": n("Grid columns (default 3)"),
                    "start": n("Range start (default 0)"),
                    "end": n("Range end (default: project end)"),
                    "width": n("Total image width (default 1200, max 2400)"),
                }),
                &[],
            ),
            true,
            false,
        ),
        tool(
            "export_video",
            "Export video",
            "Render the project to a file. Waits up to wait_seconds; if the export is still running then, check it with export_status.",
            schema(
                json!({
                    "path": s("Output file, e.g. C:/Users/me/Videos/trip.mp4 (format follows the extension unless `format` is set)"),
                    "format": e(vec!["mp4".into(), "mp4_h265".into(), "mov".into(), "webm".into(), "gif".into(), "mp3".into(), "wav".into()], "Output format"),
                    "quality": e(vec!["low".into(), "medium".into(), "high".into(), "best".into()], "Quality (default high)"),
                    "resolution": e(resolutions, "Output size by its short side (default: the project's)"),
                    "fps": n("Frame rate (default: the project's)"),
                    "start": n("Export only from this time"),
                    "end": n("Export only up to this time"),
                    "wait_seconds": n("How long to wait for completion (default 100, max 600)"),
                }),
                &["path"],
            ),
            false,
            false,
        ),
        tool(
            "export_status",
            "Export status",
            "Progress of the running or last export (optionally waiting for it to finish).",
            schema(json!({ "wait_seconds": n("Wait up to this long for it to finish (default 0)") }), &[]),
            true,
            false,
        ),
        tool(
            "open_in_editor",
            "Open in Lumacut",
            "Open the current project in the Lumacut editor window so the user can watch and fine-tune it. The editor reloads the file whenever this server changes it.",
            schema(json!({}), &[]),
            false,
            false,
        ),
    ]
}

pub fn exists(name: &str) -> bool {
    definitions().iter().any(|t| t["name"] == name)
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

struct ExportJob {
    status: Arc<ExportStatus>,
    path: PathBuf,
    started: Instant,
}

pub struct Tools {
    path: Option<PathBuf>,
    project: Option<Project>,
    disk_mtime: Option<SystemTime>,
    undo: Vec<Project>,
    fonts: Option<FontRegistry>,
    comp: Option<Compositor>,
    source: Option<MediaFrameSource>,
    export: Option<ExportJob>,
    encoder: Option<String>,
}

enum Out {
    Text(String),
    Json(Value),
    Image { png: Vec<u8>, caption: String },
}

impl Default for Tools {
    fn default() -> Self {
        Self::new()
    }
}

impl Tools {
    pub fn new() -> Self {
        Self {
            path: None,
            project: None,
            disk_mtime: None,
            undo: Vec::new(),
            fonts: None,
            comp: None,
            source: None,
            export: None,
            encoder: None,
        }
    }

    /// Run a tool and wrap the outcome as an MCP `CallToolResult`.
    pub fn call(&mut self, name: &str, args: &Value) -> Value {
        let args = if args.is_object() { args.clone() } else { json!({}) };
        match self.dispatch(name, &Args(&args)) {
            Ok(Out::Text(t)) => json!({ "content": [{ "type": "text", "text": t }], "isError": false }),
            Ok(Out::Json(v)) => json!({
                "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
                "isError": false
            }),
            Ok(Out::Image { png, caption }) => json!({
                "content": [
                    { "type": "image", "data": crate::b64::encode(&png), "mimeType": "image/png" },
                    { "type": "text", "text": caption }
                ],
                "isError": false
            }),
            Err(e) => json!({ "content": [{ "type": "text", "text": format!("Error: {e:#}") }], "isError": true }),
        }
    }

    fn dispatch(&mut self, name: &str, a: &Args) -> Result<Out> {
        match name {
            "create_project" => self.create_project(a),
            "open_project" => self.open_project(a),
            "get_project" => Ok(Out::Json(self.summary()?)),
            "update_project" => self.update_project(a),
            "import_media" => self.import_media(a),
            "add_text" => self.add_text(a),
            "add_effect" => self.add_effect(a),
            "remove_effect" => self.remove_effect(a),
            "apply_lut" => self.apply_lut(a),
            "add_element" => self.add_element(a),
            "update_element" => self.update_element(a),
            "add_sound_effect" => self.add_sound_effect(a),
            "set_transition" => self.set_transition(a),
            "adjust_color" => self.adjust_color(a),
            "update_clip" => self.update_clip(a),
            "add_keyframe" => self.add_keyframe(a),
            "remove_keyframe" => self.remove_keyframe(a),
            "split_clip" => self.split_clip(a),
            "move_clip" => self.move_clip(a),
            "delete_clip" => self.delete_clip(a),
            "undo" => self.undo(),
            "list_catalog" => self.list_catalog(a),
            "render_frame" => self.render_frame(a),
            "render_contact_sheet" => self.render_contact_sheet(a),
            "export_video" => self.export_video(a),
            "export_status" => self.export_status(a),
            "open_in_editor" => self.open_in_editor(),
            _ => bail!("unknown tool {name}"),
        }
    }

    // ---- project file ------------------------------------------------------

    fn fonts(&mut self) -> FontRegistry {
        self.fonts.get_or_insert_with(FontRegistry::system).clone()
    }

    fn mtime(p: &Path) -> Option<SystemTime> {
        std::fs::metadata(p).and_then(|m| m.modified()).ok()
    }

    /// The current project, reloaded first if the file changed on disk.
    fn project(&mut self) -> Result<&mut Project> {
        let path = self.path.clone().ok_or_else(|| anyhow!("No project is open. Call create_project or open_project first."))?;
        let now = Self::mtime(&path);
        if now.is_some() && now != self.disk_mtime {
            let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            self.project = Some(Project::from_json(&text).context("the project file is not valid")?);
            self.disk_mtime = now;
        }
        self.project.as_mut().ok_or_else(|| anyhow!("No project is open."))
    }

    fn save(&mut self) -> Result<()> {
        let path = self.path.clone().ok_or_else(|| anyhow!("no project path"))?;
        let json = self.project.as_ref().ok_or_else(|| anyhow!("no project"))?.to_json()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        // Write-then-rename so the editor never reads a half-written file.
        let tmp = path.with_extension("lcp.tmp");
        std::fs::write(&tmp, json).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, &path).with_context(|| format!("saving {}", path.display()))?;
        self.disk_mtime = Self::mtime(&path);
        Ok(())
    }

    /// Apply an edit with undo support, then save.
    fn edit<R>(&mut self, f: impl FnOnce(&mut Project) -> Result<R>) -> Result<R> {
        let before = self.project()?.clone();
        let p = self.project.as_mut().expect("loaded");
        match f(p) {
            Ok(r) => {
                let changed = p.to_json().ok() != before.to_json().ok();
                if changed {
                    self.undo.push(before);
                    if self.undo.len() > MAX_UNDO {
                        self.undo.remove(0);
                    }
                    self.save()?;
                }
                Ok(r)
            }
            Err(e) => {
                self.project = Some(before);
                Err(e)
            }
        }
    }

    fn set_current(&mut self, path: PathBuf, project: Project) -> Result<()> {
        self.path = Some(path);
        self.project = Some(project);
        self.undo.clear();
        self.source = None;
        self.save()
    }

    // ---- tools: project ----------------------------------------------------

    fn create_project(&mut self, a: &Args) -> Result<Out> {
        let mut path = PathBuf::from(a.req_str("path")?);
        if path.extension().is_none() {
            path.set_extension("lcp");
        }
        let path = absolute(&path)?;
        ensure!(
            !path.exists() || a.bool("overwrite").unwrap_or(false),
            "{} already exists. Use open_project to edit it, or pass overwrite: true.",
            path.display()
        );
        let mut settings = ProjectSettings::default();
        let (w, h) = canvas_size(a.str("aspect").unwrap_or("16:9"), a.str("resolution").unwrap_or("1080p"))?;
        settings.width = w;
        settings.height = h;
        if let Some(fps) = a.f64("fps")? {
            ensure!((1.0..=120.0).contains(&fps), "fps must be between 1 and 120");
            settings.fps = fps;
        }
        let name = a
            .str("name")
            .map(str::to_owned)
            .unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or("Project".into()));
        let fps = settings.fps;
        self.set_current(path.clone(), Project::new(name, settings))?;
        Ok(Out::Text(format!(
            "Created {} ({w}x{h} @ {fps} fps). Next: import_media, then add_text / add_effect / set_transition.",
            path.display()
        )))
    }

    fn open_project(&mut self, a: &Args) -> Result<Out> {
        let path = absolute(Path::new(a.req_str("path")?))?;
        let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let p = Project::from_json(&text).context("not a valid Lumacut project")?;
        self.path = Some(path.clone());
        self.project = Some(p);
        self.disk_mtime = Self::mtime(&path);
        self.undo.clear();
        self.source = None;
        Ok(Out::Json(self.summary()?))
    }

    fn update_project(&mut self, a: &Args) -> Result<Out> {
        let size = match (a.str("aspect"), a.str("resolution")) {
            (None, None) => None,
            (aspect, res) => {
                let cur = &self.project()?.settings;
                let cur_aspect = aspect_name(cur.width, cur.height);
                let cur_res = format!("{}p", cur.width.min(cur.height));
                Some(canvas_size(aspect.unwrap_or(&cur_aspect), res.unwrap_or(&cur_res))?)
            }
        };
        let name = a.str("name").map(str::to_owned);
        let fps = a.f64("fps")?;
        let bg = a.color("background")?;
        self.edit(|p| {
            if let Some(n) = name {
                p.name = n;
            }
            if let Some((w, h)) = size {
                p.settings.width = w;
                p.settings.height = h;
            }
            if let Some(f) = fps {
                ensure!((1.0..=120.0).contains(&f), "fps must be between 1 and 120");
                p.settings.fps = f;
            }
            if let Some(c) = bg {
                p.settings.background = [c[0], c[1], c[2]];
            }
            Ok(())
        })?;
        let s = &self.project()?.settings;
        Ok(Out::Text(format!("Project is now {}x{} @ {} fps.", s.width, s.height, s.fps)))
    }

    fn import_media(&mut self, a: &Args) -> Result<Out> {
        let paths: Vec<String> = match a.get("paths") {
            Some(Value::Array(v)) => v.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
            Some(Value::String(s)) => vec![s.clone()],
            _ => match a.str("path") {
                Some(p) => vec![p.to_owned()],
                None => bail!("missing required argument `paths`"),
            },
        };
        ensure!(!paths.is_empty(), "`paths` is empty");
        ensure!(lumacut_media::ffmpeg::available(), "FFmpeg was not found. Install Lumacut (it bundles FFmpeg) or set LUMACUT_FFMPEG_DIR.");
        let place = a.bool("add_to_timeline").unwrap_or(true);
        let mut at = a.f64("start")?;
        let image_dur = a.f64("image_duration")?;
        // Probe outside the edit so a bad file fails before anything changes.
        let mut assets = Vec::new();
        for p in &paths {
            let path = absolute(Path::new(p))?;
            ensure!(path.is_file(), "file not found: {}", path.display());
            let m = lumacut_media::probe::asset_from_path(0, &path).with_context(|| format!("cannot read media {}", path.display()))?;
            assets.push(m);
        }
        let out = self.edit(|p| {
            let mut out = Vec::new();
            for mut m in assets {
                m.id = p.alloc_id();
                let (mid, kind, name) = (m.id, m.kind, m.name.clone());
                p.media.push(m);
                let mut entry = json!({ "media_id": mid, "name": name, "kind": id_of(kind) });
                if place {
                    let cid = match at {
                        Some(t) => edit::add_media(p, mid, t, None),
                        None => edit::append_media(p, mid),
                    }
                    .ok_or_else(|| anyhow!("could not place {name}"))?;
                    if let (Some(d), MediaKind::Image) = (image_dur, kind) {
                        let st = p.clip(cid).map(|c| c.start).unwrap_or(0.0);
                        edit::trim_end(p, cid, st + d.max(0.1));
                    }
                    let c = p.clip(cid).expect("placed");
                    entry["clip_id"] = json!(cid);
                    entry["start"] = json!(round3(c.start));
                    entry["duration"] = json!(round3(c.duration));
                    if let Some(t) = &mut at {
                        *t = c.end();
                    }
                }
                out.push(entry);
            }
            Ok(out)
        })?;
        let total = self.project()?.duration();
        Ok(Out::Json(json!({ "imported": out, "project_duration": round3(total) })))
    }

    // ---- tools: text, effects, transitions --------------------------------

    fn add_text(&mut self, a: &Args) -> Result<Out> {
        let text = a.req_str("text")?.replace("\\n", "\n");
        let style_key = a.str("style").unwrap_or("default");
        let style = presets::text_style(style_key).ok_or_else(|| {
            anyhow!(
                "Unknown text style `{style_key}`. Valid: {}",
                presets::text_styles().iter().map(|s| s.id).collect::<Vec<_>>().join(", ")
            )
        })?;
        let start = a.f64("start")?.unwrap_or(0.0).max(0.0);
        let dur = a.f64("duration")?.unwrap_or(3.0).max(0.1);
        let mut content = TextContent { text, ..style.content.clone() };
        apply_text_args(&mut content, a)?;
        let id = self.edit(|p| {
            let id = edit::add_text(p, content, start, dur);
            let c = p.clip_mut(id).expect("added");
            style.apply_to(c);
            apply_transform_args(c, a)?;
            apply_anim_args(c, a)?;
            Ok(id)
        })?;
        Ok(Out::Json(json!({ "clip_id": id, "clip": self.clip_json(id)? })))
    }

    fn add_effect(&mut self, a: &Args) -> Result<Out> {
        let kind = pick(&EffectKind::ALL, EffectKind::label, a.req_str("effect")?, "effect")?;
        let mut fx = Effect::new(kind);
        if let Some(i) = a.f32("intensity")? {
            fx.intensity = i.clamp(0.0, 1.0);
        }
        if let Some(s) = a.f32("speed")? {
            fx.speed = s.clamp(0.05, 10.0);
        }
        match a.id("clip_id")? {
            Some(cid) => {
                self.edit(|p| {
                    let visual = clip_is_visual(p, cid)?;
                    ensure!(visual, "clip {cid} has no picture (audio); effects apply to video, images, text and colour clips");
                    p.clip_mut(cid).expect("checked").effects.push(fx);
                    Ok(())
                })?;
                Ok(Out::Json(json!({ "added_to_clip": cid, "clip": self.clip_json(cid)? })))
            }
            None => {
                let start = a.f64("start")?.unwrap_or(0.0).max(0.0);
                let end = self.project()?.duration().max(start + 1.0);
                let dur = a.f64("duration")?.unwrap_or(end - start).max(0.1);
                let id = self.edit(|p| Ok(edit::add_effect_layer(p, vec![fx], start, dur)))?;
                Ok(Out::Json(json!({ "effect_layer_clip_id": id, "clip": self.clip_json(id)? })))
            }
        }
    }

    fn apply_lut(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let key = a.req_str("lut")?;
        let strength = a.f32("strength")?.unwrap_or(1.0).clamp(0.0, 1.0);
        let lut = if is_none_word(key) {
            None
        } else if key.to_ascii_lowercase().ends_with(".cube") {
            let path = absolute(Path::new(key))?;
            let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
            lumacut_core::lut::Lut3D::parse_cube(&text).with_context(|| format!("{} is not a usable 3D .cube LUT", path.display()))?;
            Some(LutChoice::File(path.to_string_lossy().into_owned()))
        } else {
            Some(LutChoice::Builtin(pick(&LutLook::ALL, LutLook::label, key, "LUT")?))
        };
        self.edit(|p| {
            ensure!(clip_is_visual(p, cid)?, "clip {cid} has no picture (audio)");
            let c = p.clip_mut(cid).expect("checked");
            c.lut = lut;
            c.lut_strength = strength;
            Ok(())
        })?;
        Ok(Out::Json(json!({ "clip": self.clip_json(cid)? })))
    }

    fn add_element(&mut self, a: &Args) -> Result<Out> {
        let kind = pick(&ElementKind::ALL, ElementKind::label, a.req_str("element")?, "element")?;
        let mut content = ElementContent::new(kind);
        apply_element_args(&mut content, a)?;
        let start = a.f64("start")?.unwrap_or(0.0).max(0.0);
        let dur = a.f64("duration")?.unwrap_or(if kind.is_background() { 5.0 } else { 4.0 }).max(0.1);
        let id = self.edit(|p| {
            let id = edit::add_element(p, content, start, dur);
            apply_transform_args(p.clip_mut(id).expect("added"), a)?;
            Ok(id)
        })?;
        Ok(Out::Json(json!({ "clip_id": id, "clip": self.clip_json(id)? })))
    }

    fn update_element(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        self.edit(|p| {
            let c = p.clip_mut(cid).ok_or_else(|| anyhow!("no clip with id {cid}"))?;
            let ClipContent::Element(e) = &mut c.content else { bail!("clip {cid} is not an element") };
            apply_element_args(e, a)
        })?;
        Ok(Out::Json(json!({ "clip": self.clip_json(cid)? })))
    }

    fn add_sound_effect(&mut self, a: &Args) -> Result<Out> {
        let key = a.req_str("sound")?;
        let kind = pick(&SfxKind::ALL, SfxKind::label, key, "sound")?;
        let start = a.f64("start")?.unwrap_or(0.0).max(0.0);
        let volume = a.f32("volume")?.unwrap_or(1.0).clamp(0.0, 2.0);
        let asset = lumacut_media::assets::sfx_asset(kind).context("could not write the sound file")?;
        let id = self.edit(|p| {
            let id = edit::add_sound(p, asset, start).ok_or_else(|| anyhow!("could not place the sound"))?;
            p.clip_mut(id).expect("added").volume = volume;
            Ok(id)
        })?;
        Ok(Out::Json(json!({ "clip_id": id, "clip": self.clip_json(id)? })))
    }

    fn remove_effect(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let which = a.get("effect").cloned();
        let removed = self.edit(|p| {
            let c = p.clip_mut(cid).ok_or_else(|| anyhow!("no clip with id {cid}"))?;
            let before = c.effects.len();
            match &which {
                None => c.effects.clear(),
                Some(Value::Number(i)) => {
                    let i = i.as_u64().unwrap_or(u64::MAX) as usize;
                    ensure!(i < c.effects.len(), "clip has {} effects; index {i} is out of range", c.effects.len());
                    c.effects.remove(i);
                }
                Some(v) => {
                    let key = v.as_str().unwrap_or_default();
                    let kind = pick(&EffectKind::ALL, EffectKind::label, key, "effect")?;
                    c.effects.retain(|e| e.kind != kind);
                }
            }
            Ok(before - c.effects.len())
        })?;
        Ok(Out::Text(format!("Removed {removed} effect(s) from clip {cid}.")))
    }

    fn set_transition(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let key = a.req_str("transition")?;
        let kind = if is_none_word(key) { None } else { Some(pick(&TransitionKind::ALL, TransitionKind::label, key, "transition")?) };
        let want = a.f64("duration")?.unwrap_or(0.6).max(0.05);
        let msg = self.edit(|p| {
            let (ti, ci) = p.find_clip(cid).ok_or_else(|| anyhow!("no clip with id {cid}"))?;
            let Some(kind) = kind else {
                p.clip_mut(cid).expect("found").transition_in = None;
                return Ok(format!("Removed the transition into clip {cid}."));
            };
            let track = &p.tracks[ti];
            let touching = ci > 0 && (track.clips[ci - 1].end() - track.clips[cid_index(track, cid)].start).abs() < 0.05;
            let d = edit::clamp_transition(p, cid, want);
            p.clip_mut(cid).expect("found").transition_in = Some(Transition { kind, duration: d });
            Ok(if touching {
                format!("Clip {cid} now starts with a {:.2}s {} transition.", d, kind.label())
            } else {
                format!(
                    "Clip {cid} now starts with a {:.2}s {} transition. Note: no clip touches it from the left on its track, so it transitions in from the background/layers below.",
                    d,
                    kind.label()
                )
            })
        })?;
        Ok(Out::Text(msg))
    }

    fn adjust_color(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let filter = a.str("filter").map(|f| if is_none_word(f) { Ok(FilterPreset::None) } else { pick(&FilterPreset::ALL, FilterPreset::label, f, "filter") }).transpose()?;
        let strength = a.f32("filter_strength")?;
        let reset = a.bool("reset").unwrap_or(false);
        let mut vals = Vec::new();
        for k in ["brightness", "contrast", "saturation", "exposure", "temperature", "tint", "highlights", "shadows", "vignette"] {
            if let Some(v) = a.f32(k)? {
                vals.push((k, (v / 100.0).clamp(-1.0, 1.0)));
            }
        }
        self.edit(|p| {
            let c = p.clip_mut(cid).ok_or_else(|| anyhow!("no clip with id {cid}"))?;
            if reset {
                c.color = ColorAdjust::default();
                c.filter = FilterPreset::None;
                c.filter_strength = 1.0;
            }
            if let Some(f) = filter {
                c.filter = f;
            }
            if let Some(s) = strength {
                c.filter_strength = (s / 100.0).clamp(0.0, 1.0);
            }
            for (k, v) in vals {
                let slot = match k {
                    "brightness" => &mut c.color.brightness,
                    "contrast" => &mut c.color.contrast,
                    "saturation" => &mut c.color.saturation,
                    "exposure" => &mut c.color.exposure,
                    "temperature" => &mut c.color.temperature,
                    "tint" => &mut c.color.tint,
                    "highlights" => &mut c.color.highlights,
                    "shadows" => &mut c.color.shadows,
                    _ => &mut c.color.vignette,
                };
                *slot = v;
                if let Ok(pr) = key_prop(k, None) {
                    c.keys_mut(pr).clear();
                }
            }
            c.prune_keys();
            Ok(())
        })?;
        Ok(Out::Json(self.clip_json(cid)?))
    }

    fn update_clip(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let start = a.f64("start")?;
        let duration = a.f64("duration")?;
        let speed = a.f64("speed")?;
        let text = a.str("text").map(|t| t.replace("\\n", "\n"));
        self.edit(|p| {
            let orig = p.clip(cid).cloned().ok_or_else(|| anyhow!("no clip with id {cid}"))?;
            {
                let c = p.clip_mut(cid).expect("found");
                if let Some(name) = a.str("name") {
                    c.name = name.to_owned();
                }
                if let Some(v) = a.f32("volume")? {
                    c.volume = v.clamp(0.0, 4.0);
                    c.keys_mut(AnimProp::Volume).clear();
                    c.prune_keys();
                }
                if let Some(v) = a.f64("fade_in")? {
                    c.audio_fade_in = v.max(0.0);
                }
                if let Some(v) = a.f64("fade_out")? {
                    c.audio_fade_out = v.max(0.0);
                }
                if let Some(v) = a.bool("flip_h") {
                    c.flip_h = v;
                }
                if let Some(v) = a.bool("flip_v") {
                    c.flip_v = v;
                }
                if let Some(bm) = a.str("blend") {
                    c.blend = pick(&BlendMode::ALL, BlendMode::label, bm, "blend mode")?;
                }
                apply_transform_args(c, a)?;
                apply_anim_args(c, a)?;
                let has_text_args = text.is_some()
                    || ["font", "size", "color", "gradient", "outline_width", "outline_color", "glow", "glow_color", "background", "shadow", "letter_spacing", "align"]
                        .iter()
                        .any(|k| a.get(k).is_some());
                if has_text_args {
                    let ClipContent::Text(tc) = &mut c.content else { bail!("clip {cid} is not a text clip") };
                    if let Some(t) = &text {
                        tc.text = t.clone();
                        c.name = t.lines().next().unwrap_or("Text").chars().take(24).collect();
                    }
                    let ClipContent::Text(tc) = &mut c.content else { unreachable!() };
                    apply_text_args(tc, a)?;
                }
            }
            if let Some(s) = speed {
                ensure!(orig.media_id().is_some(), "speed applies to video and audio clips");
                let s = s.clamp(0.25, 4.0);
                let want = orig.duration * orig.speed / s;
                let c = p.clip_mut(cid).expect("found");
                c.speed = s;
                c.duration = orig.duration.min(want).max(edit::MIN_CLIP);
                c.scale_key_times(orig.speed / s);
                edit::trim_end(p, cid, orig.start + want);
            }
            if let Some(st) = start {
                ensure!(edit::move_clip(p, cid, st, None), "clip {cid} could not be moved (its track may be locked)");
            }
            if let Some(d) = duration {
                let st = p.clip(cid).map(|c| c.start).unwrap_or(0.0);
                edit::trim_end(p, cid, st + d.max(edit::MIN_CLIP));
            }
            if let Some(tr) = p.clip(cid).and_then(|c| c.transition_in) {
                let d = edit::clamp_transition(p, cid, tr.duration);
                p.clip_mut(cid).expect("found").transition_in = Some(Transition { kind: tr.kind, duration: d });
            }
            Ok(())
        })?;
        Ok(Out::Json(self.clip_json(cid)?))
    }

    fn add_keyframe(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let prop = key_prop(a.req_str("property")?, a.id("effect_index")?)?;
        let t = a.req_f64("time")?;
        let v = key_value_in(prop, a.req_f64("value")? as f32);
        let ease = a.str("ease").map(|e| pick(&Ease::ALL, Ease::label, e, "ease").or_else(|_| pick_id(&Ease::ALL, e, "ease"))).transpose()?;
        let curve = match a.get("curve") {
            None => None,
            Some(v) => {
                let xs: Vec<f32> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).map(|x| x as f32).collect()).unwrap_or_default();
                ensure!(xs.len() == 4, "`curve` must be 4 numbers [x1, y1, x2, y2]");
                Some([xs[0].clamp(0.0, 1.0), xs[1], xs[2].clamp(0.0, 1.0), xs[3]])
            }
        };
        let n = self.edit(|p| {
            let c = p.clip_mut(cid).ok_or_else(|| anyhow!("no clip with id {cid}"))?;
            ensure!(
                t >= c.start - 1e-6 && t <= c.end() + 1e-6,
                "time {t}s is outside the clip ({:.2}s - {:.2}s)",
                c.start,
                c.end()
            );
            if let AnimProp::EffectIntensity(i) = prop {
                ensure!((i as usize) < c.effects.len(), "clip has {} effect(s); effect_index {i} is out of range", c.effects.len());
            }
            let local = (t - c.start).clamp(0.0, c.duration);
            c.set_key(prop, local, v);
            if ease.is_some() || curve.is_some() {
                let k = c.keys_mut(prop).iter_mut().find(|k| (k.t - local).abs() < keys::KEY_EPS).expect("just added");
                k.ease = ease.unwrap_or(k.ease);
                k.curve = curve;
            }
            Ok(c.keys(prop).len())
        })?;
        Ok(Out::Text(format!("Clip {cid} {} now has {n} keyframe(s).", prop.id())))
    }

    fn remove_keyframe(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let prop = a.str("property").map(|s| key_prop(s, a.id("effect_index").ok().flatten())).transpose()?;
        let t = a.f64("time")?;
        let removed = self.edit(|p| {
            let c = p.clip_mut(cid).ok_or_else(|| anyhow!("no clip with id {cid}"))?;
            let count = |c: &Clip| c.animated_props().iter().map(|p| c.keys(*p).len()).sum::<usize>();
            let before = count(c);
            let local = t.map(|t| (t - c.start).clamp(0.0, c.duration));
            match (prop, local) {
                (Some(pr), Some(lt)) => {
                    ensure!(c.has_key(pr, lt), "{} has no keyframe at {:.3}s", pr.id(), t.unwrap_or_default());
                    c.remove_key(pr, lt);
                }
                (None, Some(lt)) => c.delete_keys_at(lt),
                (Some(pr), None) => {
                    let lt = c.keys(pr).first().map(|k| k.t).unwrap_or(0.0);
                    c.clear_keys(pr, lt);
                }
                (None, None) => c.bake_keys(0.0),
            }
            Ok(before - count(c))
        })?;
        Ok(Out::Text(format!("Removed {removed} keyframe(s) from clip {cid}.")))
    }

    fn split_clip(&mut self, a: &Args) -> Result<Out> {
        let t = a.req_f64("time")?;
        let cid = a.id("clip_id")?;
        let new = self.edit(|p| {
            Ok(match cid {
                Some(id) => {
                    ensure!(p.clip(id).is_some(), "no clip with id {id}");
                    edit::split_clip(p, id, t).into_iter().collect::<Vec<_>>()
                }
                None => edit::split_at(p, t, None),
            })
        })?;
        ensure!(!new.is_empty(), "nothing to split at {t}s (the time must be inside a clip, not at its edge)");
        Ok(Out::Json(json!({ "new_clip_ids": new })))
    }

    fn move_clip(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let st = a.req_f64("start")?;
        let track = a.id("track_id")?;
        self.edit(|p| {
            ensure!(p.clip(cid).is_some(), "no clip with id {cid}");
            if let Some(t) = track {
                ensure!(p.track(t).is_some(), "no track with id {t}");
            }
            ensure!(edit::move_clip(p, cid, st, track), "clip {cid} could not be moved (locked track?)");
            Ok(())
        })?;
        Ok(Out::Json(self.clip_json(cid)?))
    }

    fn delete_clip(&mut self, a: &Args) -> Result<Out> {
        let cid = a.req_id("clip_id")?;
        let ripple = a.bool("ripple").unwrap_or(false);
        self.edit(|p| {
            ensure!(p.clip(cid).is_some(), "no clip with id {cid}");
            let ok = if ripple { edit::ripple_delete(p, cid) } else { edit::delete_clip(p, cid) };
            ensure!(ok, "clip {cid} could not be deleted (locked track?)");
            edit::cleanup_tracks(p);
            Ok(())
        })?;
        Ok(Out::Text(format!("Deleted clip {cid}. Use undo to restore it.")))
    }

    fn undo(&mut self) -> Result<Out> {
        self.project()?;
        let prev = self.undo.pop().ok_or_else(|| anyhow!("nothing to undo"))?;
        self.project = Some(prev);
        self.save()?;
        Ok(Out::Text(format!("Undone. {} more step(s) can be undone.", self.undo.len())))
    }

    // ---- tools: catalog ----------------------------------------------------

    fn list_catalog(&mut self, a: &Args) -> Result<Out> {
        let cat = a.str("category").map(norm);
        let want = |c: &str| cat.as_deref().map(|x| x == norm(c)).unwrap_or(c != "fonts");
        let mut out = Map::new();
        if want("effects") {
            let v: Vec<Value> = EffectKind::ALL
                .iter()
                .map(|k| {
                    json!({ "id": id_of(*k), "name": k.label(), "category": k.category().label(), "description": k.description(),
                            "default_intensity": r32(k.default_intensity()), "animated": k.is_animated() })
                })
                .collect();
            out.insert("effects".into(), Value::Array(v));
        }
        if want("transitions") {
            let v: Vec<Value> =
                TransitionKind::ALL.iter().map(|k| json!({ "id": id_of(*k), "name": k.label(), "description": k.description() })).collect();
            out.insert("transitions".into(), Value::Array(v));
        }
        if want("text_styles") {
            let v: Vec<Value> = presets::text_styles()
                .iter()
                .map(|s| {
                    json!({ "id": s.id, "name": s.name, "font": s.content.font, "size": r32(s.content.size), "color": hex(s.content.color),
                            "anim_in": s.anim_in.map(|a| id_of(a.kind)), "loop": s.anim_loop.map(|l| id_of(l.kind)),
                            "glow": s.content.glow > 0.0, "gradient": s.content.gradient.is_some(), "background": s.content.background.is_some() })
                })
                .collect();
            out.insert("text_styles".into(), Value::Array(v));
        }
        if want("animations") {
            let v: Vec<Value> =
                AnimKind::ALL.iter().map(|k| json!({ "id": id_of(*k), "name": k.label(), "text_only": k.text_only() })).collect();
            out.insert("animations".into(), Value::Array(v));
        }
        if want("loop_animations") {
            out.insert("loop_animations".into(), json!(LoopKind::ALL.iter().map(|k| json!({ "id": id_of(*k), "name": k.label() })).collect::<Vec<_>>()));
        }
        if want("filters") {
            out.insert("filters".into(), json!(FilterPreset::ALL.iter().map(|k| json!({ "id": id_of(*k), "name": k.label() })).collect::<Vec<_>>()));
        }
        if want("luts") {
            out.insert(
                "luts".into(),
                json!(LutLook::ALL.iter().map(|k| json!({ "id": id_of(*k), "name": k.label(), "description": k.description() })).collect::<Vec<_>>()),
            );
        }
        if want("elements") {
            let v: Vec<Value> = ElementKind::ALL
                .iter()
                .map(|k| {
                    let ex = ElementContent::new(*k);
                    let mut j = json!({ "id": id_of(*k), "name": k.label(), "category": k.category().label(), "description": k.description() });
                    if !ex.title.is_empty() {
                        j["example_title"] = json!(ex.title);
                    }
                    if !ex.subtitle.is_empty() {
                        j["example_subtitle"] = json!(ex.subtitle);
                    }
                    if !ex.values.is_empty() {
                        j["example_values"] = json!(ex.values);
                    }
                    if !ex.labels.is_empty() {
                        j["example_labels"] = json!(ex.labels);
                    }
                    j
                })
                .collect();
            out.insert("elements".into(), Value::Array(v));
        }
        if want("sounds") {
            out.insert(
                "sounds".into(),
                json!(SfxKind::ALL
                    .iter()
                    .map(|k| json!({ "id": k.id(), "name": k.label(), "description": k.description(), "duration": r32(k.duration()) }))
                    .collect::<Vec<_>>()),
            );
        }
        if want("blend_modes") {
            out.insert("blend_modes".into(), json!(ids(&BlendMode::ALL)));
        }
        if want("fonts") {
            out.insert("fonts".into(), json!(self.fonts().names()));
        }
        ensure!(
            !out.is_empty(),
            "unknown category; use effects, transitions, text_styles, animations, loop_animations, filters, luts, elements, sounds, blend_modes or fonts"
        );
        Ok(Out::Json(Value::Object(out)))
    }

    // ---- tools: rendering --------------------------------------------------

    fn render_rgba(&mut self, t: f64, w: u32, h: u32) -> Result<RgbaImage> {
        let p = self.project()?.clone();
        let fonts = self.fonts();
        let comp = self.comp.get_or_insert_with(|| Compositor::new(fonts));
        let src = self.source.get_or_insert_with(|| MediaFrameSource::new(DecodeOptions::export(p.settings.fps)));
        let img = comp.render(&p, t, w, h, src);
        src.end_frame();
        Ok(img)
    }

    fn render_frame(&mut self, a: &Args) -> Result<Out> {
        ensure!(lumacut_media::ffmpeg::available(), "FFmpeg was not found (needed to decode media and encode the PNG).");
        let dur = self.project()?.duration();
        let t = a.f64("time")?.unwrap_or(0.0).clamp(0.0, (dur - 1e-3).max(0.0));
        let (pw, ph) = {
            let s = &self.project()?.settings;
            (s.width, s.height)
        };
        let w = a.f64("width")?.unwrap_or(960.0).clamp(64.0, 1920.0) as u32 / 2 * 2;
        let h = ((w as f64 * ph as f64 / pw.max(1) as f64).round() as u32 / 2 * 2).max(2);
        let img = self.render_rgba(t, w, h)?;
        let png = lumacut_media::ffmpeg::encode_png(img.w, img.h, &img.data).ok_or_else(|| anyhow!("PNG encoding failed"))?;
        let active = self.active_at(t)?;
        Ok(Out::Image { png, caption: format!("Frame at {t:.2}s of {dur:.2}s ({w}x{h}). Active clips: {active}") })
    }

    fn render_contact_sheet(&mut self, a: &Args) -> Result<Out> {
        ensure!(lumacut_media::ffmpeg::available(), "FFmpeg was not found (needed to decode media and encode the PNG).");
        let dur = self.project()?.duration();
        ensure!(dur > 0.0, "the project is empty");
        let count = a.f64("count")?.unwrap_or(6.0).clamp(1.0, 16.0) as usize;
        let cols = (a.f64("columns")?.unwrap_or(3.0).clamp(1.0, 8.0) as usize).min(count);
        let rows = count.div_ceil(cols);
        let t0 = a.f64("start")?.unwrap_or(0.0).clamp(0.0, dur);
        let t1 = a.f64("end")?.unwrap_or(dur).clamp(t0, dur);
        let total_w = a.f64("width")?.unwrap_or(1200.0).clamp(200.0, 2400.0) as u32;
        let (pw, ph) = {
            let s = &self.project()?.settings;
            (s.width, s.height)
        };
        let gap = 6u32;
        let cw = ((total_w - gap * (cols as u32 + 1)) / cols as u32) / 2 * 2;
        let chh = ((cw as f64 * ph as f64 / pw.max(1) as f64).round() as u32 / 2 * 2).max(2);
        let sheet_w = cw * cols as u32 + gap * (cols as u32 + 1);
        let sheet_h = chh * rows as u32 + gap * (rows as u32 + 1);
        let mut sheet = RgbaImage::filled(sheet_w, sheet_h, [24, 24, 28, 255]);
        let mut times = Vec::new();
        for i in 0..count {
            let t = if count == 1 { (t0 + t1) / 2.0 } else { t0 + (t1 - t0) * (i as f64 + 0.5) / count as f64 };
            let t = t.min(dur - 1e-3).max(0.0);
            times.push(round3(t));
            let img = self.render_rgba(t, cw, chh)?;
            let (ox, oy) = (gap + (i % cols) as u32 * (cw + gap), gap + (i / cols) as u32 * (chh + gap));
            for y in 0..img.h {
                let src = &img.data[(y * img.w * 4) as usize..((y + 1) * img.w * 4) as usize];
                let d0 = (((oy + y) * sheet_w + ox) * 4) as usize;
                sheet.data[d0..d0 + src.len()].copy_from_slice(src);
            }
        }
        let png = lumacut_media::ffmpeg::encode_png(sheet.w, sheet.h, &sheet.data).ok_or_else(|| anyhow!("PNG encoding failed"))?;
        Ok(Out::Image {
            png,
            caption: format!(
                "{count} frames, left to right then top to bottom, at times (s): {}. Project length {dur:.2}s.",
                times.iter().map(|t| format!("{t}")).collect::<Vec<_>>().join(", ")
            ),
        })
    }

    // ---- tools: export -----------------------------------------------------

    fn export_video(&mut self, a: &Args) -> Result<Out> {
        ensure!(lumacut_media::ffmpeg::available(), "FFmpeg was not found. Install Lumacut (it bundles FFmpeg) or set LUMACUT_FFMPEG_DIR.");
        if let Some(job) = &self.export {
            ensure!(job.status.is_done(), "an export is already running ({}); check export_status", job.path.display());
        }
        let p = self.project()?.clone();
        ensure!(p.duration() > 0.0, "the project is empty");
        let mut path = absolute(Path::new(a.req_str("path")?))?;
        let format = match a.str("format").map(norm) {
            Some(f) => match f.as_str() {
                "mp4" | "h264" | "mp4h264" => ExportFormat::Mp4H264,
                "mp4h265" | "h265" | "hevc" => ExportFormat::Mp4H265,
                "mov" => ExportFormat::MovH264,
                "webm" | "vp9" => ExportFormat::WebmVp9,
                "gif" => ExportFormat::Gif,
                "mp3" => ExportFormat::Mp3,
                "wav" => ExportFormat::Wav,
                other => bail!("unknown format `{other}`"),
            },
            None => match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
                Some("mov") => ExportFormat::MovH264,
                Some("webm") => ExportFormat::WebmVp9,
                Some("gif") => ExportFormat::Gif,
                Some("mp3") => ExportFormat::Mp3,
                Some("wav") => ExportFormat::Wav,
                _ => ExportFormat::Mp4H264,
            },
        };
        if path.extension().map(|e| e.to_string_lossy().to_lowercase()) != Some(format.extension().to_string()) {
            path.set_extension(format.extension());
        }
        let quality = match a.str("quality").map(norm).as_deref() {
            None | Some("high") => Quality::High,
            Some("low") => Quality::Low,
            Some("medium") => Quality::Medium,
            Some("best") => Quality::Best,
            Some(q) => bail!("unknown quality `{q}` (low, medium, high, best)"),
        };
        let (mut w, mut h) = (p.settings.width, p.settings.height);
        if let Some(r) = a.str("resolution") {
            let short = parse_resolution(r)?;
            let k = short as f64 / w.min(h) as f64;
            w = ((w as f64 * k).round() as u32 / 2 * 2).max(2);
            h = ((h as f64 * k).round() as u32 / 2 * 2).max(2);
        }
        let range = match (a.f64("start")?, a.f64("end")?) {
            (None, None) => None,
            (s, e) => {
                let (s, e) = (s.unwrap_or(0.0).max(0.0), e.unwrap_or(p.duration()).min(p.duration()));
                ensure!(e > s, "end must be after start");
                Some((s, e))
            }
        };
        if format.uses_h264() && self.encoder.is_none() {
            self.encoder = Some(lumacut_media::ffmpeg::detect_h264_encoders().into_iter().next().unwrap_or_else(|| "libx264".into()));
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        }
        let settings = ExportSettings {
            path: path.clone(),
            width: w,
            height: h,
            fps: a.f64("fps")?.unwrap_or(p.settings.fps).clamp(1.0, 120.0),
            format,
            quality,
            speed: Speed::Fast,
            h264_encoder: self.encoder.clone().unwrap_or_else(|| "libx264".into()),
            audio_bitrate_k: 192,
            hwaccel_decode: false,
            range,
        };
        let status = lumacut_media::start_export(p, settings, self.fonts());
        self.export = Some(ExportJob { status, path, started: Instant::now() });
        let wait = a.f64("wait_seconds")?.unwrap_or(100.0).clamp(0.0, 600.0);
        self.wait_export(wait);
        self.export_report()
    }

    fn wait_export(&self, secs: f64) {
        let Some(job) = &self.export else { return };
        let until = Instant::now() + Duration::from_secs_f64(secs);
        while !job.status.is_done() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn export_status(&mut self, a: &Args) -> Result<Out> {
        ensure!(self.export.is_some(), "no export has been started in this session");
        self.wait_export(a.f64("wait_seconds")?.unwrap_or(0.0).clamp(0.0, 600.0));
        self.export_report()
    }

    fn export_report(&self) -> Result<Out> {
        let job = self.export.as_ref().ok_or_else(|| anyhow!("no export"))?;
        let st = &job.status;
        let elapsed = job.started.elapsed().as_secs_f64();
        let result = st.result.lock().clone();
        Ok(Out::Json(match result {
            Some(Ok(path)) => {
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                json!({ "state": "done", "path": path, "size_mb": round3(size as f64 / 1e6), "seconds": round3(elapsed) })
            }
            Some(Err(e)) => json!({ "state": "failed", "error": e, "path": job.path }),
            None => json!({
                "state": "running",
                "progress_percent": (st.progress() * 1000.0).round() / 10.0,
                "stage": st.stage.lock().clone(),
                "eta_seconds": st.eta_secs.lock().round(),
                "path": job.path,
                "hint": "call export_status with wait_seconds to wait for it",
            }),
        }))
    }

    fn open_in_editor(&mut self) -> Result<Out> {
        let path = self.path.clone().ok_or_else(|| anyhow!("No project is open."))?;
        self.project()?;
        let exe = find_editor().ok_or_else(|| {
            anyhow!("The Lumacut editor (lumacut.exe) was not found next to this server or in the usual install folders. Open {} in Lumacut manually.", path.display())
        })?;
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg(&path).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        cmd.spawn().with_context(|| format!("starting {}", exe.display()))?;
        Ok(Out::Text(format!("Opened {} in Lumacut. It reloads automatically when the project changes.", path.display())))
    }

    // ---- descriptions ------------------------------------------------------

    fn summary(&mut self) -> Result<Value> {
        let path = self.path.clone();
        let p = self.project()?.clone();
        let media: Vec<Value> = p
            .media
            .iter()
            .map(|m| {
                json!({ "id": m.id, "name": m.name, "kind": id_of(m.kind), "duration": round3(m.duration),
                        "size": format!("{}x{}", m.width, m.height), "path": m.path, "offline": !Path::new(&m.path).exists() })
            })
            .collect();
        let tracks: Vec<Value> = p
            .tracks
            .iter()
            .rev() // top-most first, like the timeline
            .map(|t| {
                json!({ "id": t.id, "name": t.name, "kind": id_of(t.kind), "muted": t.muted, "hidden": t.hidden, "locked": t.locked,
                        "clips": t.clips.iter().map(|c| clip_json(&p, c)).collect::<Vec<_>>() })
            })
            .collect();
        Ok(json!({
            "path": path,
            "name": p.name,
            "canvas": { "width": p.settings.width, "height": p.settings.height, "fps": p.settings.fps,
                        "background": hex([p.settings.background[0], p.settings.background[1], p.settings.background[2], 255]) },
            "duration": round3(p.duration()),
            "media": media,
            "tracks_top_to_bottom": tracks,
            "undo_steps": self.undo.len(),
        }))
    }

    fn clip_json(&mut self, id: Id) -> Result<Value> {
        let p = self.project()?;
        let c = p.clip(id).ok_or_else(|| anyhow!("no clip with id {id}"))?;
        let mut v = clip_json(p, c);
        v["track_id"] = json!(p.clip_track_id(id));
        Ok(v)
    }

    fn active_at(&mut self, t: f64) -> Result<String> {
        let p = self.project()?;
        let mut names = Vec::new();
        for tr in p.tracks.iter().rev() {
            for c in &tr.clips {
                if c.contains(t) && !tr.hidden {
                    names.push(format!("{} (#{})", c.name, c.id));
                }
            }
        }
        Ok(if names.is_empty() { "nothing (background only)".into() } else { names.join(", ") })
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// f32 settings without float noise (0.6 rather than 0.6000000238).
fn r32(v: f32) -> f64 {
    round3(v as f64)
}

fn cid_index(track: &Track, id: Id) -> usize {
    track.clips.iter().position(|c| c.id == id).unwrap_or(0)
}

fn absolute(p: &Path) -> Result<PathBuf> {
    let p = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir()?.join(p) };
    Ok(p)
}

fn parse_resolution(r: &str) -> Result<u32> {
    Ok(match norm(r).as_str() {
        "480p" | "480" | "sd" => 480,
        "720p" | "720" | "hd" => 720,
        "1080p" | "1080" | "fullhd" | "fhd" => 1080,
        "1440p" | "1440" | "2k" | "qhd" => 1440,
        "4k" | "2160p" | "2160" | "uhd" => 2160,
        other => bail!("unknown resolution `{other}` (480p, 720p, 1080p, 1440p, 4k)"),
    })
}

fn canvas_size(aspect: &str, resolution: &str) -> Result<(u32, u32)> {
    let short = parse_resolution(resolution)? as f64;
    let (aw, ah) = aspect
        .split_once([':', 'x', '/'])
        .and_then(|(a, b)| Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?)))
        .filter(|(a, b)| *a > 0.0 && *b > 0.0)
        .ok_or_else(|| anyhow!("aspect must look like 16:9"))?;
    let even = |v: f64| ((v.round() as u32) / 2 * 2).max(2);
    Ok(if aw >= ah { (even(short * aw / ah), even(short)) } else { (even(short), even(short * ah / aw)) })
}

fn aspect_name(w: u32, h: u32) -> String {
    fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 {
            a
        } else {
            gcd(b, a % b)
        }
    }
    let g = gcd(w, h).max(1);
    format!("{}:{}", w / g, h / g)
}

fn clip_is_visual(p: &Project, cid: Id) -> Result<bool> {
    let c = p.clip(cid).ok_or_else(|| anyhow!("no clip with id {cid}"))?;
    Ok(match c.media_id().and_then(|m| p.media(m)) {
        Some(m) => m.has_video,
        None => true,
    })
}

fn find_editor() -> Option<PathBuf> {
    let name = if cfg!(windows) { "lumacut.exe" } else { "lumacut" };
    let mut dirs = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        dirs.push(d);
    }
    dirs.extend(lumacut_media::ffmpeg::installed_dirs());
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

fn apply_text_args(tc: &mut TextContent, a: &Args) -> Result<()> {
    if let Some(f) = a.str("font") {
        tc.font = f.to_owned();
    }
    if let Some(v) = a.f32("size")? {
        tc.size = v.clamp(4.0, 600.0);
    }
    if let Some(c) = a.color("color")? {
        tc.color = c;
    }
    if let Some(v) = a.get("gradient") {
        tc.gradient = if v.as_str().map(is_none_word).unwrap_or(false) { None } else { Some(parse_color(v)?) };
    }
    if let Some(v) = a.f32("outline_width")? {
        tc.outline_width = v.clamp(0.0, 40.0);
    }
    if let Some(c) = a.color("outline_color")? {
        tc.outline_color = c;
        if tc.outline_width == 0.0 {
            tc.outline_width = 4.0;
        }
    }
    if let Some(v) = a.f32("glow")? {
        tc.glow = v.clamp(0.0, 120.0);
    }
    if let Some(c) = a.color("glow_color")? {
        tc.glow_color = c;
        if tc.glow == 0.0 {
            tc.glow = 24.0;
        }
    }
    if let Some(v) = a.get("background") {
        tc.background = if v.as_str().map(is_none_word).unwrap_or(false) { None } else { Some(parse_color(v)?) };
    }
    if let Some(v) = a.bool("shadow") {
        tc.shadow = v;
    }
    if let Some(v) = a.f32("letter_spacing")? {
        tc.letter_spacing = v.clamp(-0.2, 2.0);
    }
    if let Some(al) = a.str("align") {
        tc.align = match norm(al).as_str() {
            "left" => TextAlign::Left,
            "right" => TextAlign::Right,
            "center" | "centre" | "middle" => TextAlign::Center,
            other => bail!("unknown align `{other}`"),
        };
    }
    Ok(())
}

fn apply_transform_args(c: &mut Clip, a: &Args) -> Result<()> {
    for (k, prop) in [
        ("x", TransformProp::X),
        ("y", TransformProp::Y),
        ("scale", TransformProp::Scale),
        ("rotation", TransformProp::Rotation),
        ("opacity", TransformProp::Opacity),
    ] {
        if let Some(v) = a.f32(k)? {
            let v = match prop {
                TransformProp::Opacity => v.clamp(0.0, 1.0),
                TransformProp::Scale => v.clamp(0.01, 20.0),
                _ => v,
            };
            let p = c.transform.get_mut(prop);
            p.value = v;
            p.keys.clear();
        }
    }
    Ok(())
}

fn apply_anim_args(c: &mut Clip, a: &Args) -> Result<()> {
    let text = c.is_text();
    let parse = |key: &str| -> Result<Option<AnimKind>> {
        if is_none_word(key) {
            return Ok(None);
        }
        let k = pick(&AnimKind::ALL, AnimKind::label, key, "animation")?;
        ensure!(!k.text_only() || text, "`{}` only works on text clips", id_of(k));
        Ok(Some(k))
    };
    if let Some(k) = a.str("anim_in") {
        let d = a.f64("anim_in_duration")?.or(c.anim_in.map(|x| x.duration)).unwrap_or(0.5);
        c.anim_in = parse(k)?.map(|kind| Animation { kind, duration: d.clamp(0.05, c.duration) });
    } else if let (Some(d), Some(an)) = (a.f64("anim_in_duration")?, &mut c.anim_in) {
        an.duration = d.clamp(0.05, c.duration);
    }
    if let Some(k) = a.str("anim_out") {
        let d = a.f64("anim_out_duration")?.or(c.anim_out.map(|x| x.duration)).unwrap_or(0.5);
        c.anim_out = parse(k)?.map(|kind| Animation { kind, duration: d.clamp(0.05, c.duration) });
    } else if let (Some(d), Some(an)) = (a.f64("anim_out_duration")?, &mut c.anim_out) {
        an.duration = d.clamp(0.05, c.duration);
    }
    if let Some(k) = a.str("loop") {
        c.anim_loop = if is_none_word(k) {
            None
        } else {
            let kind = pick(&LoopKind::ALL, LoopKind::label, k, "loop animation")?;
            Some(LoopAnim { kind, speed: c.anim_loop.map(|l| l.speed).unwrap_or(1.0), amount: c.anim_loop.map(|l| l.amount).unwrap_or(1.0) })
        };
    }
    if let Some(l) = &mut c.anim_loop {
        if let Some(s) = a.f32("loop_speed")? {
            l.speed = s.clamp(0.05, 10.0);
        }
        if let Some(v) = a.f32("loop_amount")? {
            l.amount = v.clamp(0.0, 5.0);
        }
    }
    Ok(())
}

fn clip_json(p: &Project, c: &Clip) -> Value {
    let kind = match &c.content {
        ClipContent::Text(_) => "text".to_string(),
        ClipContent::Solid { .. } => "color".into(),
        ClipContent::Adjustment => "effect_layer".into(),
        ClipContent::Element(_) => "element".into(),
        ClipContent::Media { media_id, .. } => p.media(*media_id).map(|m| id_of(m.kind)).unwrap_or_else(|| "missing_media".into()),
    };
    let mut v = json!({
        "id": c.id,
        "name": c.name,
        "kind": kind,
        "start": round3(c.start),
        "duration": round3(c.duration),
        "end": round3(c.end()),
    });
    let o = v.as_object_mut().expect("object");
    match &c.content {
        ClipContent::Media { media_id, in_point } => {
            o.insert("media_id".into(), json!(media_id));
            if *in_point > 0.0 {
                o.insert("source_in".into(), json!(round3(*in_point)));
            }
            if (c.speed - 1.0).abs() > 1e-6 {
                o.insert("speed".into(), json!(c.speed));
            }
            if (c.volume - 1.0).abs() > 1e-6 {
                o.insert("volume".into(), json!(r32(c.volume)));
            }
        }
        ClipContent::Text(t) => {
            let mut tj = json!({ "text": t.text, "font": t.font, "size": r32(t.size), "color": hex(t.color) });
            if t.outline_width > 0.0 {
                tj["outline"] = json!({ "width": r32(t.outline_width), "color": hex(t.outline_color) });
            }
            if t.glow > 0.0 {
                tj["glow"] = json!({ "radius": r32(t.glow), "color": hex(t.glow_color) });
            }
            if let Some(g) = t.gradient {
                tj["gradient_to"] = json!(hex(g));
            }
            if let Some(bg) = t.background {
                tj["background"] = json!(hex(bg));
            }
            if t.letter_spacing != 0.0 {
                tj["letter_spacing"] = json!(r32(t.letter_spacing));
            }
            o.insert("text".into(), tj);
        }
        ClipContent::Solid { color } => {
            o.insert("color".into(), json!(hex(*color)));
        }
        ClipContent::Adjustment => {}
        ClipContent::Element(e) => {
            let mut ej = json!({ "type": id_of(e.kind), "color": hex(e.color), "accent": hex(e.accent) });
            if !e.title.is_empty() {
                ej["title"] = json!(e.title);
            }
            if !e.subtitle.is_empty() {
                ej["subtitle"] = json!(e.subtitle);
            }
            if !e.values.is_empty() {
                ej["values"] = json!(e.values.iter().map(|v| r32(*v)).collect::<Vec<_>>());
            }
            if !e.labels.is_empty() {
                ej["labels"] = json!(e.labels);
            }
            o.insert("element".into(), ej);
        }
    }
    if let Some(l) = &c.lut {
        o.insert("lut".into(), json!({ "look": lut_id(l), "strength": r32(c.lut_strength) }));
    }
    let tr = &c.transform;
    let mut transform = Map::new();
    for (k, prm, def) in [("x", &tr.x, 0.0), ("y", &tr.y, 0.0), ("scale", &tr.scale, 1.0), ("rotation", &tr.rotation, 0.0), ("opacity", &tr.opacity, 1.0)] {
        if !prm.keys.is_empty() {
            transform.insert(
                k.into(),
                json!({ "keyframes": prm.keys.iter().map(|kf| key_json(c, kf, 1.0)).collect::<Vec<_>>() }),
            );
        } else if (prm.value - def).abs() > 1e-4 {
            transform.insert(k.into(), json!(r32(prm.value)));
        }
    }
    if !transform.is_empty() {
        o.insert("transform".into(), Value::Object(transform));
    }
    if !c.key_tracks.is_empty() {
        let mut anims = Map::new();
        for kt in &c.key_tracks {
            let scale = key_value_out(kt.prop, 1.0);
            anims.insert(kt.prop.id(), json!(kt.keys.iter().map(|kf| key_json(c, kf, scale)).collect::<Vec<_>>()));
        }
        o.insert("keyframes".into(), Value::Object(anims));
    }
    if let Some(t) = c.transition_in {
        o.insert("transition_in".into(), json!({ "type": id_of(t.kind), "duration": round3(t.duration) }));
    }
    if let Some(an) = c.anim_in {
        o.insert("anim_in".into(), json!({ "type": id_of(an.kind), "duration": round3(an.duration) }));
    }
    if let Some(an) = c.anim_out {
        o.insert("anim_out".into(), json!({ "type": id_of(an.kind), "duration": round3(an.duration) }));
    }
    if let Some(l) = c.anim_loop {
        o.insert("loop".into(), json!({ "type": id_of(l.kind), "speed": r32(l.speed), "amount": r32(l.amount) }));
    }
    if !c.effects.is_empty() {
        o.insert(
            "effects".into(),
            json!(c
                .effects
                .iter()
                .map(|e| json!({ "effect": id_of(e.kind), "intensity": r32(e.intensity), "speed": r32(e.speed), "enabled": e.enabled }))
                .collect::<Vec<_>>()),
        );
    }
    if c.filter != FilterPreset::None {
        o.insert("filter".into(), json!({ "type": id_of(c.filter), "strength": (c.filter_strength * 100.0).round() }));
    }
    if !c.color.is_neutral() {
        let a = &c.color;
        let mut m = Map::new();
        for (k, v) in [
            ("brightness", a.brightness),
            ("contrast", a.contrast),
            ("saturation", a.saturation),
            ("exposure", a.exposure),
            ("temperature", a.temperature),
            ("tint", a.tint),
            ("highlights", a.highlights),
            ("shadows", a.shadows),
            ("vignette", a.vignette),
        ] {
            if v != 0.0 {
                m.insert(k.into(), json!((v * 100.0).round()));
            }
        }
        o.insert("color_adjust".into(), Value::Object(m));
    }
    if c.blend != BlendMode::Normal {
        o.insert("blend".into(), json!(id_of(c.blend)));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_colours() {
        assert_eq!(snake("WhipLeft"), "whip_left");
        assert_eq!(id_of(EffectKind::RgbSplit), "rgb_split");
        assert_eq!(pick(&TransitionKind::ALL, TransitionKind::label, "whip-left", "t").unwrap(), TransitionKind::WhipLeft);
        assert_eq!(pick(&EffectKind::ALL, EffectKind::label, "Cinema Bars", "e").unwrap(), EffectKind::Letterbox);
        assert!(pick(&EffectKind::ALL, EffectKind::label, "nope", "e").is_err());
        assert_eq!(parse_color(&json!("#ff8000")).unwrap(), [255, 128, 0, 255]);
        assert_eq!(parse_color(&json!("#ff800080")).unwrap(), [255, 128, 0, 128]);
        assert_eq!(parse_color(&json!("white")).unwrap(), [255, 255, 255, 255]);
        assert_eq!(parse_color(&json!([1, 2, 3])).unwrap(), [1, 2, 3, 255]);
        assert_eq!(canvas_size("9:16", "1080p").unwrap(), (1080, 1920));
        assert_eq!(canvas_size("16:9", "720p").unwrap(), (1280, 720));
        assert_eq!(canvas_size("4:5", "1080p").unwrap(), (1080, 1350));
        assert_eq!(aspect_name(1920, 1080), "16:9");
    }

    #[test]
    fn schemas_are_objects_with_known_required_fields() {
        for t in definitions() {
            let s = &t["inputSchema"];
            assert_eq!(s["type"], "object", "{}", t["name"]);
            for r in s["required"].as_array().unwrap() {
                assert!(s["properties"].get(r.as_str().unwrap()).is_some(), "{} requires unknown {r}", t["name"]);
            }
        }
    }

    #[test]
    fn edit_flow_without_media() {
        let dir = std::env::temp_dir().join(format!("lumacut-mcp-test-{}", std::process::id()));
        let path = dir.join("t.lcp");
        let mut tools = Tools::new();
        let ok = |v: Value| {
            assert_eq!(v["isError"], false, "{v}");
            v
        };
        ok(tools.call("create_project", &json!({ "path": path, "aspect": "9:16", "overwrite": true })));
        let r = ok(tools.call("add_text", &json!({ "text": "Hello", "style": "neon", "start": 0.5, "duration": 2, "y": -0.2, "loop": "pulse" })));
        let text: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
        let tid = text["clip_id"].as_u64().unwrap();
        ok(tools.call("add_effect", &json!({ "effect": "vhs" })));
        ok(tools.call("add_effect", &json!({ "effect": "rgb_split", "clip_id": tid, "intensity": 0.5 })));
        ok(tools.call("update_clip", &json!({ "clip_id": tid, "text": "Hi!", "color": "#ff0000", "anim_in": "letters_pop" })));
        ok(tools.call("add_keyframe", &json!({ "clip_id": tid, "property": "scale", "time": 0.5, "value": 1.0 })));
        let r = ok(tools.call("add_element", &json!({ "element": "bar_chart", "title": "Sales", "values": [3, 5, 8], "labels": ["A", "B", "C"], "start": 0.5 })));
        let el: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
        let eid = el["clip_id"].as_u64().unwrap();
        assert_eq!(el["clip"]["element"]["values"], json!([3.0, 5.0, 8.0]));
        ok(tools.call("update_element", &json!({ "clip_id": eid, "accent": "#ff8800" })));
        ok(tools.call("apply_lut", &json!({ "clip_id": eid, "lut": "teal_orange", "strength": 0.5 })));
        assert!(tools.call("apply_lut", &json!({ "clip_id": eid, "lut": "nope" }))["isError"].as_bool().unwrap_or(false));
        assert!(tools.call("update_element", &json!({ "clip_id": tid, "title": "x" }))["isError"].as_bool().unwrap_or(false));
        ok(tools.call("add_keyframe", &json!({ "clip_id": tid, "property": "scale", "time": 2.5, "value": 1.4 })));
        // Keyframes on any property, with curves.
        ok(tools.call("add_keyframe", &json!({ "clip_id": tid, "property": "saturation", "time": 0.5, "value": -100, "ease": "bounce" })));
        ok(tools.call("add_keyframe", &json!({ "clip_id": tid, "property": "saturation", "time": 1.5, "value": 0, "curve": [0.2, 0.9, 0.3, 1.0] })));
        ok(tools.call("add_keyframe", &json!({ "clip_id": tid, "property": "effect_intensity", "effect_index": 0, "time": 1.0, "value": 0.2 })));
        assert!(tools.call("add_keyframe", &json!({ "clip_id": tid, "property": "effect_intensity", "effect_index": 7, "time": 1.0, "value": 0.2 }))["isError"].as_bool().unwrap_or(false));
        assert!(tools.call("add_keyframe", &json!({ "clip_id": tid, "property": "wobble", "time": 1.0, "value": 1 }))["isError"].as_bool().unwrap_or(false));
        let sat = tools.clip_json(tid).unwrap()["keyframes"]["saturation"].clone();
        assert_eq!(sat[0]["value"], json!(-100.0));
        assert_eq!(sat[0]["ease"], json!("bounce"));
        assert_eq!(sat[1]["curve"], json!([0.2, 0.9, 0.3, 1.0]));
        ok(tools.call("add_keyframe", &json!({ "clip_id": tid, "property": "effect_intensity", "effect_index": 0, "time": 2.0, "value": 0.9 })));
        ok(tools.call("remove_keyframe", &json!({ "clip_id": tid, "property": "effect_intensity", "effect_index": 0, "time": 2.0 })));
        // The file on disk is the source of truth.
        let disk = Project::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((disk.settings.width, disk.settings.height), (1080, 1920));
        let c = disk.clip(tid).unwrap();
        assert_eq!(c.effects.len(), 1);
        assert_eq!(c.transform.scale.keys.len(), 2);
        assert_eq!(c.keys(AnimProp::Saturation).len(), 2);
        assert_eq!(c.keys(AnimProp::Saturation)[0].ease, Ease::Bounce);
        assert_eq!(c.keys(AnimProp::EffectIntensity(0)).len(), 1);
        assert!(matches!(&c.content, ClipContent::Text(t) if t.text == "Hi!" && t.color == [255, 0, 0, 255]));
        assert!(disk.tracks.iter().flat_map(|t| &t.clips).any(|c| c.is_adjustment()));
        let ec = disk.clip(eid).unwrap();
        assert_eq!(ec.lut, Some(LutChoice::Builtin(LutLook::TealOrange)));
        assert!(matches!(&ec.content, ClipContent::Element(e) if e.accent == [255, 136, 0, 255] && e.title == "Sales"));
        // Errors are reported, not thrown.
        let r = tools.call("set_transition", &json!({ "clip_id": 99999, "transition": "glitch" }));
        assert_eq!(r["isError"], true);
        let r = tools.call("add_text", &json!({ "text": "x", "style": "nope" }));
        assert_eq!(r["isError"], true);
        // Undo walks back, and external edits are picked up.
        ok(tools.call("undo", &json!({})));
        let mut ext = Project::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
        ext.name = "Edited in app".into();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&path, ext.to_json().unwrap()).unwrap();
        let r = ok(tools.call("get_project", &json!({})));
        assert!(r["content"][0]["text"].as_str().unwrap().contains("Edited in app"));
        let r = ok(tools.call("list_catalog", &json!({ "category": "transitions" })));
        assert!(r["content"][0]["text"].as_str().unwrap().contains("whip_left"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
