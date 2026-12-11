//! Persistent application preferences (%APPDATA%\Lumacut\settings.json).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub fn config_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Lumacut")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Preview render height in pixels (lower = faster on old PCs).
    pub preview_height: u32,
    /// Use DXVA2/D3D11 hardware decoding.
    pub hwaccel: bool,
    /// Use proxy files for preview when available.
    pub use_proxies: bool,
    pub snap: bool,
    pub master_volume: f32,
    pub recent: Vec<String>,
    pub last_dir: Option<String>,
    pub last_export_dir: Option<String>,
    /// Put the first imported clip on the timeline automatically.
    pub auto_add_first: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            preview_height: 360,
            hwaccel: false,
            use_proxies: true,
            snap: true,
            master_volume: 1.0,
            recent: Vec::new(),
            last_dir: None,
            last_export_dir: None,
            auto_add_first: true,
        }
    }
}

impl AppSettings {
    fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(config_dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), s);
        }
    }

    pub fn push_recent(&mut self, p: &Path) {
        let s = p.to_string_lossy().to_string();
        self.recent.retain(|r| *r != s);
        self.recent.insert(0, s);
        self.recent.truncate(10);
        self.save();
    }
}
