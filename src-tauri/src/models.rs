use std::path::PathBuf;

use futures_util::StreamExt;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;

/// (file stem, label, approx size MB, note)
const MODELS: &[(&str, &str, u32, &str)] = &[
    ("tiny", "Tiny", 75, "Fastest, lowest accuracy."),
    ("base", "Base", 142, "Very fast, OK for clear speech."),
    ("small", "Small", 466, "Good balance on CPU."),
    ("medium", "Medium", 1500, "Accurate, slower."),
    ("large-v3-turbo-q5_0", "Large v3 Turbo (compact)", 547, "Recommended: near-best accuracy, fast on GPU."),
    ("large-v3-turbo", "Large v3 Turbo", 1620, "Best speed/accuracy on GPU."),
    ("large-v3", "Large v3", 3100, "Highest accuracy, slowest. Needs ~4 GB VRAM."),
];

const BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

#[derive(Serialize)]
pub struct ModelInfo {
    name: String,
    label: String,
    size_mb: u32,
    note: String,
    downloaded: bool,
    path: String,
}

pub fn models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("models");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn model_path(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    if !MODELS.iter().any(|m| m.0 == name) {
        return Err(format!("Unknown model: {name}"));
    }
    Ok(models_dir(app)?.join(format!("ggml-{name}.bin")))
}

pub fn list(app: &AppHandle) -> Result<Vec<ModelInfo>, String> {
    MODELS
        .iter()
        .map(|(name, label, size, note)| {
            let p = model_path(app, name)?;
            Ok(ModelInfo {
                name: name.to_string(),
                label: label.to_string(),
                size_mb: *size,
                note: note.to_string(),
                downloaded: p.exists(),
                path: p.display().to_string(),
            })
        })
        .collect()
}

#[derive(Serialize, Clone)]
struct DownloadProgress {
    name: String,
    received: u64,
    total: u64,
}

pub async fn download(app: &AppHandle, name: &str) -> Result<(), String> {
    let dest = model_path(app, name)?;
    let tmp = dest.with_extension("part");
    let url = format!("{BASE_URL}/ggml-{name}.bin");

    let client = reqwest::Client::builder()
        .user_agent("LocalTranscriber/1.0")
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
    let mut received: u64 = 0;
    let mut last_emit: u64 = 0;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Download interrupted: {e}"))?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        if received - last_emit > 2_000_000 || received == total {
            last_emit = received;
            let _ = app.emit(
                "download-progress",
                DownloadProgress { name: name.into(), received, total },
            );
        }
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    if total > 0 && received != total {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err("Download incomplete, please retry.".into());
    }
    tokio::fs::rename(&tmp, &dest).await.map_err(|e| e.to_string())?;
    Ok(())
}
