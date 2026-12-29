//! Local Transcriber core engine, shared by the desktop app, the `lt` CLI and the MCP server.
//!
//! Pipeline: ffmpeg (decode any media to 16 kHz mono f32) -> tinyasr (CPU) or whisper.cpp (Vulkan or CPU)
//! -> TXT / SRT / VTT / JSON / MD writers.

pub mod config;
pub mod dictate;
pub mod engine;
pub mod library;
pub mod media;
pub mod models;
pub mod output;
pub mod resample;
pub mod tiny;
pub mod tiny_models;

pub use config::Config;
pub use dictate::Dictated;
pub use engine::{find_ffmpeg, thread_count, Event, Transcriber};
pub use library::Library;
pub use models::{default_models_dir, ModelInfo};
pub use output::Format;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One transcription job.
#[derive(Debug, Clone, Deserialize)]
pub struct TranscribeOptions {
    /// Media file (video or audio).
    pub path: PathBuf,
    /// Model name from the catalogue (or alias like "turbo"). "" or "default" = [`models::default_model`].
    pub model: String,
    /// ISO code ("en", "hi", ...) or "auto".
    #[serde(default = "auto")]
    pub language: String,
    /// Translate speech to English instead of transcribing.
    #[serde(default)]
    pub translate: bool,
    /// Files to write. Empty = write nothing (result is still returned).
    #[serde(default)]
    pub formats: Vec<Format>,
    /// Where to write outputs. None = next to the media file.
    #[serde(default)]
    pub out_dir: Option<PathBuf>,
    #[serde(default = "yes")]
    pub use_gpu: bool,
}

fn auto() -> String {
    "auto".into()
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    /// Seconds.
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscribeResult {
    pub source: PathBuf,
    pub model: String,
    pub language: String,
    /// Audio length in seconds.
    pub duration: f64,
    /// Wall-clock seconds spent.
    pub elapsed: f64,
    pub segments: Vec<Segment>,
    /// Paths of the files written.
    pub outputs: Vec<PathBuf>,
}

impl TranscribeResult {
    /// Plain text, one segment per line.
    pub fn text(&self) -> String {
        self.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n")
    }
}

#[derive(Debug)]
pub enum Error {
    Cancelled,
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => write!(f, "Cancelled"),
            Error::Other(s) => write!(f, "{s}"),
        }
    }
}
impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(s: String) -> Self {
        Error::Other(s)
    }
}
impl From<&str> for Error {
    fn from(s: &str) -> Self {
        Error::Other(s.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Silence whisper.cpp / ggml log output (keeps stdout clean for CLI/MCP).
pub fn quiet_logs() {
    whisper_rs::install_logging_hooks();
}
