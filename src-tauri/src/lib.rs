use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lt_core::{models, Event, Format, TranscribeOptions, Transcriber};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub cancel: Arc<AtomicBool>,
    pub engine: Arc<Transcriber>,
}

#[derive(Deserialize)]
pub struct TranscribeRequest {
    pub id: u64,
    pub path: String,
    pub model: String,
    pub language: String,
    pub translate: bool,
    pub formats: Vec<Format>,
    pub out_dir: Option<String>,
    pub use_gpu: bool,
}

#[derive(Serialize)]
pub struct TranscribeResponse {
    pub outputs: Vec<String>,
    pub language: String,
    pub duration: f64,
    pub elapsed: f64,
}

#[derive(Serialize, Clone)]
struct Progress {
    id: u64,
    percent: f64,
    stage: String,
}

#[derive(Serialize, Clone)]
struct SegmentEvent {
    id: u64,
    start: f64,
    end: f64,
    text: String,
}

#[derive(Serialize, Clone)]
struct DownloadProgress {
    name: String,
    received: u64,
    total: u64,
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
        threads: lt_core::thread_count(),
        ffmpeg: lt_core::find_ffmpeg().map(|p| p.display().to_string()),
    }
}

#[tauri::command]
fn list_models(state: State<'_, AppState>) -> Vec<lt_core::ModelInfo> {
    models::list(state.engine.models_dir())
}

#[tauri::command]
async fn download_model(app: AppHandle, name: String) -> Result<(), String> {
    let dir = app.state::<AppState>().engine.models_dir().to_path_buf();
    let n = name.clone();
    models::download(&dir, &name, |received, total| {
        let _ = app.emit("download-progress", DownloadProgress { name: n.clone(), received, total });
    })
    .await
    .map(|_| ())
}

#[tauri::command]
fn cancel(state: State<'_, AppState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

fn run_job(app: &AppHandle, req: TranscribeRequest) -> Result<TranscribeResponse, String> {
    let st = app.state::<AppState>();
    let id = req.id;
    let opts = TranscribeOptions {
        path: PathBuf::from(&req.path),
        model: req.model,
        language: req.language,
        translate: req.translate,
        formats: req.formats,
        out_dir: req.out_dir.filter(|d| !d.is_empty()).map(PathBuf::from),
        use_gpu: req.use_gpu,
    };
    let app_ev = app.clone();
    let sink: lt_core::engine::EventSink = Arc::new(move |e| match e {
        Event::Progress { percent, stage } => {
            let _ = app_ev.emit("job-progress", Progress { id, percent, stage });
        }
        Event::Segment(s) => {
            let _ = app_ev.emit("job-segment", SegmentEvent { id, start: s.start, end: s.end, text: s.text });
        }
    });
    let r = st
        .engine
        .transcribe(&opts, st.cancel.clone(), sink)
        .map_err(|e| e.to_string())?;
    Ok(TranscribeResponse {
        outputs: r.outputs.iter().map(|p| p.display().to_string()).collect(),
        language: r.language,
        duration: r.duration,
        elapsed: r.elapsed,
    })
}

#[tauri::command]
async fn transcribe(app: AppHandle, req: TranscribeRequest) -> Result<TranscribeResponse, String> {
    app.state::<AppState>().cancel.store(false, Ordering::SeqCst);
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || run_job(&app2, req))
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
            engine: Arc::new(Transcriber::new(lt_core::default_models_dir())),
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
