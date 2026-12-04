use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde::Serialize;
use tokio::io::AsyncWriteExt;

/// Same folder the desktop app uses (%APPDATA%\diy.digitalproducts.transcriber\models).
pub const APP_ID: &str = "diy.digitalproducts.transcriber";

/// (file stem, label, approx size MB, note)
pub const CATALOG: &[(&str, &str, u32, &str)] = &[
    ("tiny", "Tiny", 75, "Fastest, lowest accuracy."),
    ("base", "Base", 142, "Very fast, OK for clear speech."),
    ("small", "Small", 466, "Good balance on CPU."),
    ("medium", "Medium", 1500, "Accurate, slower."),
    ("large-v3-turbo-q5_0", "Large v3 Turbo (compact)", 547, "Recommended: near-best accuracy, fast on GPU."),
    ("large-v3-turbo", "Large v3 Turbo", 1620, "Best speed/accuracy on GPU."),
    ("large-v3", "Large v3", 3100, "Highest accuracy, slowest. Needs ~4 GB VRAM."),
];

pub const DEFAULT_MODEL: &str = "large-v3-turbo-q5_0";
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
        "turbo" | "default" | "recommended" | "turbo-q5" | "large-v3-turbo-q5" => DEFAULT_MODEL,
        "large" => "large-v3",
        other => other,
    };
    CATALOG
        .iter()
        .find(|m| m.0 == alias)
        .map(|m| m.0)
        .ok_or_else(|| {
            let names: Vec<_> = CATALOG.iter().map(|m| m.0).collect();
            format!("Unknown model '{name}'. Available: {} (alias: turbo)", names.join(", "))
        })
}

pub fn model_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(dir.join(format!("ggml-{}.bin", resolve(name)?)))
}

pub fn list(dir: &Path) -> Vec<ModelInfo> {
    CATALOG
        .iter()
        .map(|(name, label, size, note)| {
            let p = dir.join(format!("ggml-{name}.bin"));
            ModelInfo {
                name: name.to_string(),
                label: label.to_string(),
                size_mb: *size,
                note: note.to_string(),
                downloaded: p.exists(),
                path: p.display().to_string(),
            }
        })
        .collect()
}

/// Download a model into `dir`. `on_progress(received, total)` is called every ~2 MB.
pub async fn download(
    dir: &Path,
    name: &str,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let name = resolve(name)?;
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
