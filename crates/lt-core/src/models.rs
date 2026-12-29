use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde::Serialize;
use tokio::io::AsyncWriteExt;

use crate::{tiny_models, Config};

/// Same folder the desktop app uses (%APPDATA%\diy.digitalproducts.transcriber\models).
pub const APP_ID: &str = "diy.digitalproducts.transcriber";

/// (file stem, label, approx size MB, note)
pub const CATALOG: &[(&str, &str, u32, &str)] = &[
    // size: worked out from the languages turned on
    (tiny_models::NAME, "TinyASR", 0, "Recommended: very fast without a GPU, small download. Can't translate."),
    ("tiny", "Tiny", 75, "Fastest, lowest accuracy."),
    ("base", "Base", 142, "Very fast, OK for clear speech."),
    ("small", "Small", 466, "Good balance on CPU."),
    ("medium", "Medium", 1500, "Accurate, slower."),
    ("large-v3-turbo-q5_0", "Large v3 Turbo (compact)", 547, "Best Whisper choice: near-best accuracy, fast on GPU. Can translate."),
    ("large-v3-turbo", "Large v3 Turbo", 1620, "Best speed/accuracy on GPU."),
    ("large-v3", "Large v3", 3100, "Highest accuracy, slowest. Needs ~4 GB VRAM."),
];

pub const DEFAULT_WHISPER: &str = "large-v3-turbo-q5_0";

/// TinyASR once downloaded; until then a Whisper model that is already there keeps working.
pub fn default_model(dir: &Path) -> &'static str {
    if is_downloaded(dir, tiny_models::NAME) {
        tiny_models::NAME
    } else {
        downloaded_whisper(dir).unwrap_or(tiny_models::NAME)
    }
}

/// The recommended Whisper model if it is downloaded, else the largest one that is.
pub fn downloaded_whisper(dir: &Path) -> Option<&'static str> {
    let there = |n: &&'static str| *n != tiny_models::NAME && is_downloaded(dir, n);
    Some(DEFAULT_WHISPER).filter(there).or_else(|| CATALOG.iter().rev().map(|m| m.0).find(there))
}

pub fn is_downloaded(dir: &Path, name: &str) -> bool {
    if name == tiny_models::NAME {
        return tiny_models::is_ready(dir, &Config::load().tinyasr_languages());
    }
    dir.join(format!("ggml-{name}.bin")).exists()
}
const BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub name: String,
    pub label: String,
    pub size_mb: u32,
    pub note: String,
    pub downloaded: bool,
    pub path: String,
}

pub fn default_models_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("LT_MODELS_DIR") {
        return PathBuf::from(dir);
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_ID)
        .join("models")
}

/// Accepts catalogue names plus friendly aliases.
pub fn resolve(name: &str) -> Result<&'static str, String> {
    let n = name.trim().to_ascii_lowercase();
    let n = n.strip_prefix("ggml-").unwrap_or(&n);
    let n = n.strip_suffix(".bin").unwrap_or(n);
    let alias = match n {
        "turbo" | "turbo-q5" | "large-v3-turbo-q5" => DEFAULT_WHISPER,
        "default" | "recommended" | "tiny-asr" => tiny_models::NAME,
        "large" => "large-v3",
        other => other,
    };
    CATALOG
        .iter()
        .find(|m| m.0 == alias)
        .map(|m| m.0)
        .ok_or_else(|| {
            let names: Vec<_> = CATALOG.iter().map(|m| m.0).collect();
            format!("Unknown model '{name}'. Available: {} (alias: turbo = {DEFAULT_WHISPER})", names.join(", "))
        })
}

pub fn model_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if resolve(name)? == tiny_models::NAME {
        return Ok(tiny_models::dir(dir));
    }
    Ok(dir.join(format!("ggml-{}.bin", resolve(name)?)))
}

pub fn list(dir: &Path) -> Vec<ModelInfo> {
    let langs = Config::load().tinyasr_languages();
    CATALOG
        .iter()
        .map(|(name, label, size, note)| {
            let tiny = *name == tiny_models::NAME;
            let p = if tiny { tiny_models::dir(dir) } else { dir.join(format!("ggml-{name}.bin")) };
            ModelInfo {
                name: name.to_string(),
                label: label.to_string(),
                size_mb: if tiny { tiny_models::size_mb(&langs) } else { *size },
                note: note.to_string(),
                downloaded: if tiny { tiny_models::is_ready(dir, &langs) } else { p.exists() },
                path: p.display().to_string(),
            }
        })
        .collect()
}

/// Download a model into `dir` (TinyASR: the files its enabled languages need). `on_progress(received, total)` is called every ~2 MB.
pub async fn download(
    dir: &Path,
    name: &str,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let name = resolve(name)?;
    if name == tiny_models::NAME {
        return tiny_models::download(dir, &Config::load().tinyasr_languages(), on_progress).await;
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let dest = dir.join(format!("ggml-{name}.bin"));
    let tmp = dest.with_extension("part");
    let url = format!("{BASE_URL}/ggml-{name}.bin");

    let client = reqwest::Client::builder()
        .user_agent(concat!("LocalTranscriber/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(&url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Couldn't reach model server: {e}"))?;
    let total = resp.content_length().unwrap_or(0);

    let mut file = tokio::fs::File::create(&tmp).await.map_err(|e| e.to_string())?;
    let (mut received, mut last) = (0u64, 0u64);
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Download interrupted: {e}"))?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        if received - last > 2_000_000 || received == total {
            last = received;
            on_progress(received, total);
        }
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    if total > 0 && received != total {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err("Download incomplete, please retry.".into());
    }
    tokio::fs::rename(&tmp, &dest).await.map_err(|e| e.to_string())?;
    Ok(dest)
}
