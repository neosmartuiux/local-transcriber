mod engine;
mod models;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

pub struct AppState {
    pub cancel: Arc<AtomicBool>,
    /// Loaded model cached between files: (model path, use_gpu, context)
    pub ctx: Mutex<Option<(String, bool, Arc<whisper_rs::WhisperContext>)>>,
}

#[derive(Deserialize)]
pub struct TranscribeRequest {
    pub id: u64,
    pub path: String,
    pub model: String,
    pub language: String,
    pub translate: bool,
    pub formats: Vec<String>,
    pub out_dir: Option<String>,
    pub use_gpu: bool,
}

#[derive(Serialize)]
pub struct TranscribeResult {
    pub outputs: Vec<String>,
    pub language: String,
    pub duration: f64,
    pub elapsed: f64,
}

#[derive(Serialize)]
struct SystemInfo {
    gpu_backend: &'static str,
    threads: usize,
    ffmpeg: Option<String>,
}

#[tauri::command]
fn system_info() -> SystemInfo {
    SystemInfo {
        gpu_backend: "Vulkan",
        threads: engine::thread_count(),
        ffmpeg: engine::find_ffmpeg().map(|p| p.display().to_string()),
    }
}

#[tauri::command]
fn list_models(app: AppHandle) -> Result<Vec<models::ModelInfo>, String> {
    models::list(&app)
}

#[tauri::command]
async fn download_model(app: AppHandle, name: String) -> Result<(), String> {
    models::download(&app, &name).await
}

#[tauri::command]
fn cancel(state: State<'_, AppState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
async fn transcribe(app: AppHandle, req: TranscribeRequest) -> Result<TranscribeResult, String> {
    let st = app.state::<AppState>();
    st.cancel.store(false, Ordering::SeqCst);
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || engine::run_job(&app2, req))
        .await
        .map_err(|e| format!("Worker crashed: {e}"))?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            cancel: Arc::new(AtomicBool::new(false)),
            ctx: Mutex::new(None),
        })
        .setup(|app| {
            // Debug-only self-test: LT_SELFTEST=<media file> runs the real pipeline headlessly.
            #[cfg(debug_assertions)]
            if let Ok(file) = std::env::var("LT_SELFTEST") {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let model = std::env::var("LT_MODEL").unwrap_or("large-v3-turbo-q5_0".into());
                    let log = |m: String| eprintln!("[selftest] {m}");
                    if !models::model_path(&handle, &model).map(|p| p.exists()).unwrap_or(false) {
                        log(format!("downloading {model}…"));
                        if let Err(e) = models::download(&handle, &model).await {
                            log(format!("DOWNLOAD FAILED: {e}"));
                            handle.exit(1);
                            return;
                        }
                    }
                    let req = TranscribeRequest {
                        id: 1,
                        path: file,
                        model,
                        language: "auto".into(),
                        translate: false,
                        formats: vec!["txt".into(), "srt".into(), "vtt".into(), "json".into()],
                        out_dir: None,
                        use_gpu: std::env::var("LT_CPU").is_err(),
                    };
                    let h2 = handle.clone();
                    let res = tauri::async_runtime::spawn_blocking(move || engine::run_job(&h2, req)).await;
                    match res {
                        Ok(Ok(r)) => log(format!(
                            "OK lang={} audio={:.1}s elapsed={:.1}s outputs={:?}",
                            r.language, r.duration, r.elapsed, r.outputs
                        )),
                        Ok(Err(e)) => log(format!("FAILED: {e}")),
                        Err(e) => log(format!("PANIC: {e}")),
                    }
                    handle.exit(0);
                });
            }
            let _ = app;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            system_info,
            list_models,
            download_model,
            cancel,
            transcribe
        ])
        .run(tauri::generate_context!())
        .expect("error while running Local Transcriber");
}
