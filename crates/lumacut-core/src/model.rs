//! Project data model. Everything here is plain data (serde) so a project
//! can be cloned cheaply for undo snapshots and sent to worker threads.

use serde::{Deserialize, Serialize};

pub type Id = u64;

pub const PROJECT_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub name: String,
    pub settings: ProjectSettings,
    pub media: Vec<MediaAsset>,
    /// Video tracks are composited in vector order (later = on top).
    /// Audio tracks are mixed. UI shows video tracks top-down in reverse order.
    pub tracks: Vec<Track>,
    pub next_id: Id,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProjectSettings {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub background: [u8; 3],
    pub sample_rate: u32,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self { width: 1920, height: 1080, fps: 30.0, background: [0, 0, 0], sample_rate: 48_000 }
    }
}

impl ProjectSettings {
    pub fn aspect(&self) -> f32 {
        self.width as f32 / self.height.max(1) as f32
    }
    pub fn frame_dur(&self) -> f64 {
        1.0 / self.fps.max(1.0)
    }
    /// Snap a time to the nearest frame boundary.
    pub fn snap(&self, t: f64) -> f64 {
        (t * self.fps).round() / self.fps
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaAsset {
    pub id: Id,
    pub path: String,
    pub name: String,
    pub kind: MediaKind,
    /// Seconds. Images report a nominal duration but are unbounded on the timeline.
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
    pub has_video: bool,
    /// Optional low-resolution proxy used for preview only.
    #[serde(default)]
    pub proxy_path: Option<String>,
}

impl MediaAsset {
    pub fn aspect(&self) -> f32 {
        if self.width == 0 || self.height == 0 {
            16.0 / 9.0
        } else {
            self.width as f32 / self.height as f32
        }
    }
    pub fn is_unbounded(&self) -> bool {
        self.kind == MediaKind::Image
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    pub kind: TrackKind,
    pub name: String,
    pub muted: bool,
    pub hidden: bool,
    pub locked: bool,
    /// Kept sorted by `start`, never overlapping.
    pub clips: Vec<Clip>,
}

impl Track {
    pub fn end(&self) -> f64 {
        self.clips.iter().map(|c| c.end()).fold(0.0, f64::max)
    }
    pub fn sort(&mut self) {
        self.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
}

// ---------------------------------------------------------------------------
// Clips
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Clip {
    pub id: Id,
    pub name: String,
    /// Timeline start (seconds).
    pub start: f64,
    /// Timeline duration (seconds).
    pub duration: f64,
    pub content: ClipContent,
    /// Playback speed (0.25 .. 4.0). Ignored for text / solid.
    pub speed: f64,
    /// Hold the first frame for the whole clip (freeze frame).
    #[serde(default)]
    pub freeze: bool,

    // ---- Audio -------------------------------------------------------------
    /// Linear gain, 0..=4 (1 = unity).
    pub volume: f32,
    pub audio_fade_in: f64,
    pub audio_fade_out: f64,
    #[serde(default)]
    pub denoise: bool,

    // ---- Visual ------------------------------------------------------------
    pub transform: Transform,
    #[serde(default)]
    pub crop: Crop,
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    #[serde(default)]
    pub color: ColorAdjust,
    #[serde(default)]
    pub filter: FilterPreset,
    #[serde(default = "one")]
    pub filter_strength: f32,
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default)]
    pub chroma_key: Option<ChromaKey>,
    #[serde(default)]
    pub transition_in: Option<Transition>,
    #[serde(default)]
    pub anim_in: Option<Animation>,
    #[serde(default)]
    pub anim_out: Option<Animation>,
    /// Repeating animation for the whole clip (pulse, float, wave, …).
    #[serde(default)]
    pub anim_loop: Option<LoopAnim>,
    /// Creative effects (glitch, VHS, blur, …), applied in order.
    #[serde(default)]
    pub effects: Vec<crate::effects::Effect>,
    /// Colour look-up table (built-in look or a .cube file).
    #[serde(default)]
    pub lut: Option<crate::lut::LutChoice>,
    #[serde(default = "one")]
    pub lut_strength: f32,
    /// Keyframes of non-transform properties (colour, strengths, volume,
    /// effect intensity). Transform keyframes live in `transform`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_tracks: Vec<crate::keys::KeyTrack>,
}

fn one() -> f32 {
    1.0
}

impl Clip {
    pub fn new(id: Id, name: impl Into<String>, start: f64, duration: f64, content: ClipContent) -> Self {
        Self {
            id,
            name: name.into(),
            start,
            duration,
            content,
            speed: 1.0,
            freeze: false,
            volume: 1.0,
            audio_fade_in: 0.0,
            audio_fade_out: 0.0,
            denoise: false,
            transform: Transform::default(),
            crop: Crop::default(),
            flip_h: false,
            flip_v: false,
            color: ColorAdjust::default(),
            filter: FilterPreset::None,
            filter_strength: 1.0,
            blend: BlendMode::Normal,
            chroma_key: None,
            transition_in: None,
            anim_in: None,
            anim_out: None,
            anim_loop: None,
            effects: Vec::new(),
            lut: None,
            lut_strength: 1.0,
            key_tracks: Vec::new(),
        }
    }

    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    pub fn media_id(&self) -> Option<Id> {
        match &self.content {
            ClipContent::Media { media_id, .. } => Some(*media_id),
            _ => None,
        }
    }

    pub fn in_point(&self) -> f64 {
        match &self.content {
            ClipContent::Media { in_point, .. } => *in_point,
            _ => 0.0,
        }
    }

    /// Source time for a timeline time (may be outside the clip; caller clamps).
    pub fn source_time(&self, t: f64) -> f64 {
        if self.freeze {
            self.in_point()
        } else {
            self.in_point() + (t - self.start) * self.speed
        }
    }

    /// Seconds of source media this clip consumes.
    pub fn source_span(&self) -> f64 {
        if self.freeze {
            0.0
        } else {
            self.duration * self.speed
        }
    }

    pub fn is_text(&self) -> bool {
        matches!(self.content, ClipContent::Text(_))
    }

    /// An effect layer: applies its effects/colour to everything below it.
    pub fn is_adjustment(&self) -> bool {
        matches!(self.content, ClipContent::Adjustment)
    }

    pub fn contains(&self, t: f64) -> bool {
        t >= self.start && t < self.end()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum ClipContent {
    Media { media_id: Id, in_point: f64 },
    Text(TextContent),
    Solid { color: [u8; 4] },
    /// Effect layer (CapCut "effect track"): no picture of its own; its
    /// effects, filter and colour apply to the layers below it.
    Adjustment,
    /// Procedural animated element (chart, lower third, background...).
    Element(crate::elements::ElementContent),
}

// ---------------------------------------------------------------------------
// Transform & keyframes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Ease {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Hold,
    /// Overshoots, then settles.
    Back,
    Bounce,
    Elastic,
}

impl Ease {
    /// Curve presets offered for keyframes.
    pub const ALL: [Ease; 8] = [Ease::Linear, Ease::EaseIn, Ease::EaseOut, Ease::EaseInOut, Ease::Back, Ease::Bounce, Ease::Elastic, Ease::Hold];

    pub fn label(self) -> &'static str {
        match self {
            Ease::Linear => "Linear",
            Ease::EaseIn => "Ease in",
            Ease::EaseOut => "Ease out",
            Ease::EaseInOut => "Ease in-out",
            Ease::Hold => "Hold",
            Ease::Back => "Overshoot",
            Ease::Bounce => "Bounce",
            Ease::Elastic => "Elastic",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Keyframe {
    /// Time relative to clip start (timeline seconds).
    pub t: f64,
    pub v: f32,
    /// Curve of the segment from this keyframe to the next.
    #[serde(default)]
    pub ease: Ease,
    /// Custom cubic-bezier(x1, y1, x2, y2); overrides `ease` when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<[f32; 4]>,
}

/// An animatable scalar. If `keys` is empty the static `value` is used.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Param {
    pub value: f32,
    #[serde(default)]
    pub keys: Vec<Keyframe>,
}

impl Param {
    pub fn new(v: f32) -> Self {
        Self { value: v, keys: Vec::new() }
    }
    pub fn is_animated(&self) -> bool {
        !self.keys.is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Transform {
    /// Center offset as a fraction of canvas width (0 = centered).
    pub x: Param,
    /// Center offset as a fraction of canvas height (0 = centered, + = down).
    pub y: Param,
    /// 1.0 = fit inside canvas.
    pub scale: Param,
    /// Degrees, clockwise.
    pub rotation: Param,
    /// 0..1
    pub opacity: Param,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            x: Param::new(0.0),
            y: Param::new(0.0),
            scale: Param::new(1.0),
            rotation: Param::new(0.0),
            opacity: Param::new(1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum TransformProp {
    X,
    Y,
    Scale,
    Rotation,
    Opacity,
}

impl TransformProp {
    pub const ALL: [TransformProp; 5] =
        [TransformProp::X, TransformProp::Y, TransformProp::Scale, TransformProp::Rotation, TransformProp::Opacity];
}

impl Transform {
    pub fn get(&self, p: TransformProp) -> &Param {
        match p {
            TransformProp::X => &self.x,
            TransformProp::Y => &self.y,
            TransformProp::Scale => &self.scale,
            TransformProp::Rotation => &self.rotation,
            TransformProp::Opacity => &self.opacity,
        }
    }
    pub fn get_mut(&mut self, p: TransformProp) -> &mut Param {
        match p {
            TransformProp::X => &mut self.x,
            TransformProp::Y => &mut self.y,
            TransformProp::Scale => &mut self.scale,
            TransformProp::Rotation => &mut self.rotation,
            TransformProp::Opacity => &mut self.opacity,
        }
    }
}

/// Fractions (0..0.49) cropped from each edge of the source.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Crop {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Crop {
    pub fn is_none(&self) -> bool {
        self.left <= 0.0 && self.right <= 0.0 && self.top <= 0.0 && self.bottom <= 0.0
    }
}

// ---------------------------------------------------------------------------
// Color & effects
// ---------------------------------------------------------------------------

/// All values are neutral at 0 and roughly range -1..1.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct ColorAdjust {
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub exposure: f32,
    pub temperature: f32,
    pub tint: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub vignette: f32,
}

impl ColorAdjust {
    pub fn is_neutral(&self) -> bool {
        *self == ColorAdjust::default()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default, Hash)]
pub enum FilterPreset {
    #[default]
    None,
    BlackWhite,
    Sepia,
    Vintage,
    Warm,
    Cool,
    Vivid,
    Cinematic,
    Fade,
    Noir,
    Teal,
    Invert,
}

impl FilterPreset {
    pub const ALL: [FilterPreset; 12] = [
        FilterPreset::None,
        FilterPreset::BlackWhite,
        FilterPreset::Sepia,
        FilterPreset::Vintage,
        FilterPreset::Warm,
        FilterPreset::Cool,
        FilterPreset::Vivid,
        FilterPreset::Cinematic,
        FilterPreset::Fade,
        FilterPreset::Noir,
        FilterPreset::Teal,
        FilterPreset::Invert,
    ];
    pub fn label(self) -> &'static str {
        match self {
            FilterPreset::None => "None",
            FilterPreset::BlackWhite => "B&W",
            FilterPreset::Sepia => "Sepia",
            FilterPreset::Vintage => "Vintage",
            FilterPreset::Warm => "Warm",
            FilterPreset::Cool => "Cool",
            FilterPreset::Vivid => "Vivid",
            FilterPreset::Cinematic => "Cinematic",
            FilterPreset::Fade => "Faded",
            FilterPreset::Noir => "Noir",
            FilterPreset::Teal => "Teal & Orange",
            FilterPreset::Invert => "Invert",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default, Hash)]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Screen,
    Multiply,
    Overlay,
    Darken,
    Lighten,
}

impl BlendMode {
    pub const ALL: [BlendMode; 7] = [
        BlendMode::Normal,
        BlendMode::Add,
        BlendMode::Screen,
        BlendMode::Multiply,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
    ];
    pub fn label(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Add => "Add",
            BlendMode::Screen => "Screen",
            BlendMode::Multiply => "Multiply",
            BlendMode::Overlay => "Overlay",
            BlendMode::Darken => "Darken",
            BlendMode::Lighten => "Lighten",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct ChromaKey {
    pub color: [u8; 3],
    /// 0..1 — how close to the key color is removed.
    pub similarity: f32,
    /// 0..1 — soft edge width.
    pub smoothness: f32,
    /// 0..1 — reduce color spill on edges.
    pub spill: f32,
}

impl Default for ChromaKey {
    fn default() -> Self {
        Self { color: [0, 255, 0], similarity: 0.35, smoothness: 0.1, spill: 0.5 }
    }
}

// ---------------------------------------------------------------------------
// Transitions & animations
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum TransitionKind {
    Dissolve,
    DipBlack,
    DipWhite,
    WipeLeft,
    WipeRight,
    WipeUp,
    WipeDown,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    PushLeft,
    PushRight,
    ZoomIn,
    Iris,
    // ---- creative ----
    ZoomOut,
    SpinIn,
    WhipLeft,
    WhipRight,
    Flash,
    Glitch,
    BlurDissolve,
    Pixelate,
    ClockWipe,
    BarnDoorH,
    BarnDoorV,
    DiagonalWipe,
    Blinds,
    Checker,
    DiamondIris,
    Heart,
    // ---- cinematic / 3D ----
    BlurSlide,
    PageFlip,
    Crosswarp,
    CrossZoom,
    Cube,
    DreamyZoom,
    FilmBurn,
    Flip,
    LinearBlur,
    Ripple,
    Swap,
    ZoomBlur,
    ZoomInOut,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 44] = [
        TransitionKind::Dissolve,
        TransitionKind::BlurDissolve,
        TransitionKind::LinearBlur,
        TransitionKind::ZoomBlur,
        TransitionKind::CrossZoom,
        TransitionKind::DreamyZoom,
        TransitionKind::ZoomInOut,
        TransitionKind::FilmBurn,
        TransitionKind::Ripple,
        TransitionKind::Crosswarp,
        TransitionKind::Cube,
        TransitionKind::Flip,
        TransitionKind::PageFlip,
        TransitionKind::Swap,
        TransitionKind::BlurSlide,
        TransitionKind::DipBlack,
        TransitionKind::DipWhite,
        TransitionKind::Flash,
        TransitionKind::Glitch,
        TransitionKind::Pixelate,
        TransitionKind::WhipLeft,
        TransitionKind::WhipRight,
        TransitionKind::ZoomIn,
        TransitionKind::ZoomOut,
        TransitionKind::SpinIn,
        TransitionKind::WipeLeft,
        TransitionKind::WipeRight,
        TransitionKind::WipeUp,
        TransitionKind::WipeDown,
        TransitionKind::DiagonalWipe,
        TransitionKind::ClockWipe,
        TransitionKind::BarnDoorH,
        TransitionKind::BarnDoorV,
        TransitionKind::Blinds,
        TransitionKind::Checker,
        TransitionKind::Iris,
        TransitionKind::DiamondIris,
        TransitionKind::Heart,
        TransitionKind::SlideLeft,
        TransitionKind::SlideRight,
        TransitionKind::SlideUp,
        TransitionKind::SlideDown,
        TransitionKind::PushLeft,
        TransitionKind::PushRight,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TransitionKind::Dissolve => "Dissolve",
            TransitionKind::DipBlack => "Dip to Black",
            TransitionKind::DipWhite => "Dip to White",
            TransitionKind::WipeLeft => "Wipe Left",
            TransitionKind::WipeRight => "Wipe Right",
            TransitionKind::WipeUp => "Wipe Up",
            TransitionKind::WipeDown => "Wipe Down",
            TransitionKind::SlideLeft => "Slide Left",
            TransitionKind::SlideRight => "Slide Right",
            TransitionKind::SlideUp => "Slide Up",
            TransitionKind::SlideDown => "Slide Down",
            TransitionKind::PushLeft => "Push Left",
            TransitionKind::PushRight => "Push Right",
            TransitionKind::ZoomIn => "Zoom In",
            TransitionKind::Iris => "Iris",
            TransitionKind::ZoomOut => "Zoom Out",
            TransitionKind::SpinIn => "Spin",
            TransitionKind::WhipLeft => "Whip Left",
            TransitionKind::WhipRight => "Whip Right",
            TransitionKind::Flash => "Flash",
            TransitionKind::Glitch => "Glitch",
            TransitionKind::BlurDissolve => "Blur",
            TransitionKind::Pixelate => "Pixelate",
            TransitionKind::ClockWipe => "Clock Wipe",
            TransitionKind::BarnDoorH => "Barn Door",
            TransitionKind::BarnDoorV => "Barn Door V",
            TransitionKind::DiagonalWipe => "Diagonal",
            TransitionKind::Blinds => "Blinds",
            TransitionKind::Checker => "Mosaic",
            TransitionKind::DiamondIris => "Diamond",
            TransitionKind::Heart => "Heart",
            TransitionKind::BlurSlide => "Blur Slide",
            TransitionKind::PageFlip => "Page Flip",
            TransitionKind::Crosswarp => "Crosswarp",
            TransitionKind::CrossZoom => "Cross Zoom",
            TransitionKind::Cube => "Cube",
            TransitionKind::DreamyZoom => "Dreamy Zoom",
            TransitionKind::FilmBurn => "Film Burn",
            TransitionKind::Flip => "Flip",
            TransitionKind::LinearBlur => "Linear Blur",
            TransitionKind::Ripple => "Ripple",
            TransitionKind::Swap => "Swap",
            TransitionKind::ZoomBlur => "Zoom Blur",
            TransitionKind::ZoomInOut => "Zoom In-Out",
        }
    }
    /// One-line description (UI tooltips, MCP catalog).
    pub fn description(self) -> &'static str {
        match self {
            TransitionKind::Dissolve => "Cross-fade from the previous clip",
            TransitionKind::DipBlack => "Fade through black",
            TransitionKind::DipWhite => "Fade through white",
            TransitionKind::WipeLeft | TransitionKind::WipeRight | TransitionKind::WipeUp | TransitionKind::WipeDown => {
                "Hard-edged wipe in one direction"
            }
            TransitionKind::SlideLeft | TransitionKind::SlideRight | TransitionKind::SlideUp | TransitionKind::SlideDown => {
                "New clip slides in over the old one"
            }
            TransitionKind::PushLeft | TransitionKind::PushRight => "New clip pushes the old one off screen",
            TransitionKind::ZoomIn => "New clip zooms in from small",
            TransitionKind::Iris => "Circle opens from the centre",
            TransitionKind::ZoomOut => "New clip shrinks in from oversized",
            TransitionKind::SpinIn => "New clip spins and grows in",
            TransitionKind::WhipLeft | TransitionKind::WhipRight => "Fast whip-pan with motion blur",
            TransitionKind::Flash => "Bright camera-flash cut",
            TransitionKind::Glitch => "Digital glitch with RGB split and flicker",
            TransitionKind::BlurDissolve => "Defocus the old clip, refocus on the new one",
            TransitionKind::Pixelate => "Pixelate out and back in",
            TransitionKind::ClockWipe => "Radial sweep like a clock hand",
            TransitionKind::BarnDoorH => "Opens from the centre to the sides",
            TransitionKind::BarnDoorV => "Opens from the centre to top and bottom",
            TransitionKind::DiagonalWipe => "Soft diagonal wipe",
            TransitionKind::Blinds => "Venetian blinds",
            TransitionKind::Checker => "Random tiles reveal the new clip",
            TransitionKind::DiamondIris => "Diamond shape opens from the centre",
            TransitionKind::Heart => "Heart shape opens from the centre",
            TransitionKind::BlurSlide => "Slide across with a motion-blurred smear",
            TransitionKind::PageFlip => "New clip turns in like a book page",
            TransitionKind::Crosswarp => "Stretch-warp from one clip into the next",
            TransitionKind::CrossZoom => "Zoom into the old clip and out of the new one, with radial blur",
            TransitionKind::Cube => "3D cube rotation between the clips",
            TransitionKind::DreamyZoom => "Soft rotating zoom with a dreamy glow",
            TransitionKind::FilmBurn => "Film burns away with glowing edges to reveal the new clip",
            TransitionKind::Flip => "3D card flip",
            TransitionKind::LinearBlur => "Cross-fade through a horizontal blur",
            TransitionKind::Ripple => "Water ripple dissolve",
            TransitionKind::Swap => "Clips swap places, one passing in front of the other",
            TransitionKind::ZoomBlur => "Radial zoom-blur dissolve",
            TransitionKind::ZoomInOut => "Old clip zooms away, new clip zooms in",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AnimKind {
    Fade,
    ZoomIn,
    ZoomOut,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    Spin,
    Pop,
    /// Text only: reveal characters progressively.
    Typewriter,
    Bounce,
    Drop,
    BlurIn,
    GlitchIn,
    Wipe,
    /// Text only: letters rise into place one after another.
    LettersRise,
    /// Text only: letters fade in one after another.
    LettersFade,
    /// Text only: letters pop in one after another.
    LettersPop,
}

impl AnimKind {
    pub const ALL: [AnimKind; 18] = [
        AnimKind::Fade,
        AnimKind::ZoomIn,
        AnimKind::ZoomOut,
        AnimKind::SlideLeft,
        AnimKind::SlideRight,
        AnimKind::SlideUp,
        AnimKind::SlideDown,
        AnimKind::Spin,
        AnimKind::Pop,
        AnimKind::Bounce,
        AnimKind::Drop,
        AnimKind::BlurIn,
        AnimKind::GlitchIn,
        AnimKind::Wipe,
        AnimKind::Typewriter,
        AnimKind::LettersRise,
        AnimKind::LettersFade,
        AnimKind::LettersPop,
    ];
    pub fn label(self) -> &'static str {
        match self {
            AnimKind::Fade => "Fade",
            AnimKind::ZoomIn => "Zoom In",
            AnimKind::ZoomOut => "Zoom Out",
            AnimKind::SlideLeft => "Slide Left",
            AnimKind::SlideRight => "Slide Right",
            AnimKind::SlideUp => "Slide Up",
            AnimKind::SlideDown => "Slide Down",
            AnimKind::Spin => "Spin",
            AnimKind::Pop => "Pop",
            AnimKind::Typewriter => "Typewriter",
            AnimKind::Bounce => "Bounce",
            AnimKind::Drop => "Drop",
            AnimKind::BlurIn => "Blur",
            AnimKind::GlitchIn => "Glitch",
            AnimKind::Wipe => "Wipe",
            AnimKind::LettersRise => "Letters Rise",
            AnimKind::LettersFade => "Letters Fade",
            AnimKind::LettersPop => "Letters Pop",
        }
    }
    /// Animations that only make sense on text clips.
    pub fn text_only(self) -> bool {
        matches!(self, AnimKind::Typewriter | AnimKind::LettersRise | AnimKind::LettersFade | AnimKind::LettersPop)
    }
}

/// Repeating ("combo"/"loop") animations.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum LoopKind {
    Pulse,
    Heartbeat,
    Float,
    Wiggle,
    Shake,
    Blink,
    Spin,
    /// Text: letters ride a wave. Other clips: gentle float.
    Wave,
}

impl LoopKind {
    pub const ALL: [LoopKind; 8] = [
        LoopKind::Pulse,
        LoopKind::Heartbeat,
        LoopKind::Float,
        LoopKind::Wiggle,
        LoopKind::Shake,
        LoopKind::Blink,
        LoopKind::Spin,
        LoopKind::Wave,
    ];
    pub fn label(self) -> &'static str {
        match self {
            LoopKind::Pulse => "Pulse",
            LoopKind::Heartbeat => "Heartbeat",
            LoopKind::Float => "Float",
            LoopKind::Wiggle => "Wiggle",
            LoopKind::Shake => "Shake",
            LoopKind::Blink => "Blink",
            LoopKind::Spin => "Spin",
            LoopKind::Wave => "Wave",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct LoopAnim {
    pub kind: LoopKind,
    /// Cycles-per-second multiplier (1 = default tempo).
    #[serde(default = "one")]
    pub speed: f32,
    /// Strength multiplier (1 = default).
    #[serde(default = "one")]
    pub amount: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Animation {
    pub kind: AnimKind,
    pub duration: f64,
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default, Hash)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TextContent {
    pub text: String,
    /// Font family key (see `text::FontRegistry`).
    pub font: String,
    /// Pixel size on a 1080-pixel-high canvas (scaled for other sizes).
    pub size: f32,
    pub color: [u8; 4],
    pub align: TextAlign,
    pub line_spacing: f32,
    pub outline_width: f32,
    pub outline_color: [u8; 4],
    pub shadow: bool,
    pub shadow_color: [u8; 4],
    pub background: Option<[u8; 4]>,
    /// Extra spacing between letters, in em (0 = normal).
    #[serde(default)]
    pub letter_spacing: f32,
    /// Vertical gradient: fill goes from `color` (top) to this (bottom).
    #[serde(default)]
    pub gradient: Option<[u8; 4]>,
    /// Glow radius on a 1080p canvas (0 = off).
    #[serde(default)]
    pub glow: f32,
    #[serde(default = "default_glow_color")]
    pub glow_color: [u8; 4],
}

fn default_glow_color() -> [u8; 4] {
    [0, 220, 255, 255]
}

impl Default for TextContent {
    fn default() -> Self {
        Self {
            text: "Your text".into(),
            font: "Arial Bold".into(),
            size: 96.0,
            color: [255, 255, 255, 255],
            align: TextAlign::Center,
            line_spacing: 1.15,
            outline_width: 0.0,
            outline_color: [0, 0, 0, 255],
            shadow: true,
            shadow_color: [0, 0, 0, 160],
            background: None,
            letter_spacing: 0.0,
            gradient: None,
            glow: 0.0,
            glow_color: default_glow_color(),
        }
    }
}

// ---------------------------------------------------------------------------
// Project helpers
// ---------------------------------------------------------------------------

impl Project {
    pub fn new(name: impl Into<String>, settings: ProjectSettings) -> Self {
        let mut p = Self {
            version: PROJECT_VERSION,
            name: name.into(),
            settings,
            media: Vec::new(),
            tracks: Vec::new(),
            next_id: 1,
        };
        let v = p.alloc_id();
        p.tracks.push(Track {
            id: v,
            kind: TrackKind::Video,
            name: "Main".into(),
            muted: false,
            hidden: false,
            locked: false,
            clips: Vec::new(),
        });
        let a = p.alloc_id();
        p.tracks.push(Track {
            id: a,
            kind: TrackKind::Audio,
            name: "Audio 1".into(),
            muted: false,
            hidden: false,
            locked: false,
            clips: Vec::new(),
        });
        p
    }

    pub fn alloc_id(&mut self) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn duration(&self) -> f64 {
        self.tracks.iter().map(|t| t.end()).fold(0.0, f64::max)
    }

    pub fn media(&self, id: Id) -> Option<&MediaAsset> {
        self.media.iter().find(|m| m.id == id)
    }

    pub fn track(&self, id: Id) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: Id) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn track_index(&self, id: Id) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    /// Returns (track index, clip index).
    pub fn find_clip(&self, clip_id: Id) -> Option<(usize, usize)> {
        for (ti, t) in self.tracks.iter().enumerate() {
            if let Some(ci) = t.clips.iter().position(|c| c.id == clip_id) {
                return Some((ti, ci));
            }
        }
        None
    }

    pub fn clip(&self, clip_id: Id) -> Option<&Clip> {
        self.find_clip(clip_id).map(|(t, c)| &self.tracks[t].clips[c])
    }

    pub fn clip_mut(&mut self, clip_id: Id) -> Option<&mut Clip> {
        let (t, c) = self.find_clip(clip_id)?;
        Some(&mut self.tracks[t].clips[c])
    }

    pub fn clip_track_id(&self, clip_id: Id) -> Option<Id> {
        self.find_clip(clip_id).map(|(t, _)| self.tracks[t].id)
    }

    pub fn to_json(&self) -> anyhow::Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(s: &str) -> anyhow::Result<Self> {
        let p: Project = serde_json::from_str(s)?;
        if p.version > PROJECT_VERSION {
            anyhow::bail!("project was saved by a newer version of Lumacut");
        }
        Ok(p)
    }
}
