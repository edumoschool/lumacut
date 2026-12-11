//! FFmpeg-backed media layer: probing, streaming decode, audio mixing,
//! thumbnails/waveforms/proxies and export.

pub mod assets;
pub mod audio;
pub mod export;
pub mod ffmpeg;
pub mod probe;
pub mod video;

pub use audio::AudioMixer;
pub use export::{start_export, ExportFormat, ExportSettings, ExportStatus, Quality, Speed};
pub use video::{DecodeOptions, MediaFrameSource};
