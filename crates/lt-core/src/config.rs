//! Settings shared by the desktop app, CLI and MCP server
//! (%APPDATA%\diy.digitalproducts.transcriber\config.json).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::models::APP_ID;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    /// Root folder of the Markdown library. None = default (Documents\Local Transcriber).
    #[serde(default)]
    pub library_dir: Option<PathBuf>,
    /// Languages TinyASR's auto-detection chooses between. Empty = the defaults.
    #[serde(default)]
    pub tinyasr_languages: Vec<String>,
    /// Global dictation hotkey, e.g. "Ctrl+Alt+Space". None = the default, "" = off.
    #[serde(default)]
    pub dictation_hotkey: Option<String>,
    /// Microphone for dictation. None = the system default.
    #[serde(default)]
    pub dictation_mic: Option<String>,
}

fn config_path() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_ID)
        .join("config.json")
}

pub fn default_library_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Local Transcriber")
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let p = config_path();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&p, json).map_err(|e| e.to_string())
    }

    /// Languages TinyASR may detect.
    pub fn tinyasr_languages(&self) -> Vec<String> {
        crate::tiny_models::clean_languages(&self.tinyasr_languages).unwrap_or_else(|_| crate::tiny_models::default_languages())
    }

    /// Effective library root (`LT_LIBRARY_DIR` env var wins, then config, then default).
    pub fn library_dir(&self) -> PathBuf {
        if let Ok(d) = std::env::var("LT_LIBRARY_DIR") {
            return PathBuf::from(d);
        }
        self.library_dir.clone().unwrap_or_else(default_library_dir)
    }
}
