mod dictation;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lt_core::library::{self, Library, Node, SearchHit};
use lt_core::{models, tiny_models, Config, Event, Format, TranscribeOptions, Transcriber};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub cancel: Arc<AtomicBool>,
    pub engine: Arc<Transcriber>,
    pub config: Mutex<Config>,
}

impl AppState {
    fn library(&self) -> Library {
        let root = self.config.lock().map(|c| c.library_dir()).unwrap_or_else(|_| lt_core::config::default_library_dir());
        Library::new(root)
    }
}

// ---------------- library commands ----------------

#[derive(Serialize)]
struct LibraryInfo {
    root: String,
    default_root: String,
}

#[derive(Serialize)]
struct NoteView {
    #[serde(flatten)]
    note: library::Note,
    html: String,
    abs_path: String,
}

#[tauri::command]
fn library_info(state: State<'_, AppState>) -> Result<LibraryInfo, String> {
    let lib = state.library();
    lib.ensure_root()?;
    Ok(LibraryInfo {
        root: lib.root().display().to_string(),
        default_root: lt_core::config::default_library_dir().display().to_string(),
    })
}

#[tauri::command]
fn library_set_root(state: State<'_, AppState>, path: Option<String>) -> Result<String, String> {
    let mut cfg = state.config.lock().map_err(|_| "config lock")?;
    cfg.library_dir = path.filter(|p| !p.trim().is_empty()).map(PathBuf::from);
    cfg.save()?;
    let root = cfg.library_dir();
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    Ok(root.display().to_string())
}

#[tauri::command]
fn library_tree(state: State<'_, AppState>) -> Result<Node, String> {
    state.library().tree()
}

fn note_view(lib: &Library, rel: &str) -> Result<NoteView, String> {
    let note = lib.read(rel)?;
    Ok(NoteView {
        html: library::render_html(&note.body),
        abs_path: lib.resolve(&note.path)?.display().to_string(),
        note,
    })
}

#[tauri::command]
fn library_read(state: State<'_, AppState>, path: String) -> Result<NoteView, String> {
    note_view(&state.library(), &path)
}

#[tauri::command]
fn library_write(state: State<'_, AppState>, path: String, content: String) -> Result<NoteView, String> {
    let lib = state.library();
    lib.write(&path, &content)?;
    note_view(&lib, &path)
}

#[tauri::command]
fn library_mkdir(state: State<'_, AppState>, parent: String, name: String) -> Result<String, String> {
    state.library().mkdir(&parent, &name)
}

#[tauri::command]
fn library_rename(state: State<'_, AppState>, path: String, new_name: String) -> Result<String, String> {
    state.library().rename(&path, &new_name)
}

#[tauri::command]
fn library_move(state: State<'_, AppState>, path: String, dest: String) -> Result<String, String> {
    state.library().move_to(&path, &dest)
}

#[tauri::command]
fn library_delete(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state.library().delete(&path)
}

#[tauri::command]
fn library_search(state: State<'_, AppState>, query: String) -> Result<Vec<SearchHit>, String> {
    state.library().search(&query, 50)
}

#[tauri::command]
fn library_abs(state: State<'_, AppState>, path: String) -> Result<String, String> {
    Ok(state.library().resolve(&path)?.display().to_string())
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
    /// Also save a Markdown note into this library folder ("" = root). None = don't.
    #[serde(default)]
    pub library_folder: Option<String>,
    /// Subfolder the file came from inside an added folder ("a/b"); mirrored into
    /// the output folder and the library folder.
    #[serde(default)]
    pub sub_dir: Option<String>,
}

#[derive(Serialize)]
pub struct TranscribeResponse {
    pub outputs: Vec<String>,
    pub library_path: Option<String>,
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

/// Expand dropped/picked files and folders into media files (folders walked recursively).
#[tauri::command]
async fn expand_paths(paths: Vec<String>, recursive: Option<bool>) -> Result<lt_core::media::Collected, String> {
    tauri::async_runtime::spawn_blocking(move || lt_core::media::collect(&paths, recursive.unwrap_or(true)))
        .await
        .map_err(|e| e.to_string())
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
fn tinyasr_languages(state: State<'_, AppState>) -> Result<Vec<tiny_models::Language>, String> {
    let cfg = state.config.lock().map_err(|_| "config lock")?;
    Ok(tiny_models::languages(state.engine.models_dir(), &cfg.tinyasr_languages()))
}

#[tauri::command]
fn set_tinyasr_languages(state: State<'_, AppState>, codes: Vec<String>) -> Result<(), String> {
    let codes = tiny_models::clean_languages(&codes)?;
    let mut cfg = state.config.lock().map_err(|_| "config lock")?;
    cfg.tinyasr_languages = codes;
    cfg.save()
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
    let sub = req.sub_dir.as_deref().unwrap_or("").trim_matches('/');
    let opts = TranscribeOptions {
        path: PathBuf::from(&req.path),
        model: req.model,
        language: req.language,
        translate: req.translate,
        formats: req.formats,
        out_dir: req
            .out_dir
            .filter(|d| !d.is_empty())
            .map(|d| if sub.is_empty() { PathBuf::from(d) } else { PathBuf::from(d).join(sub) }),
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
    let library_path = match &req.library_folder {
        Some(folder) => {
            let folder = [folder.trim_matches('/'), sub].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("/");
            Some(st.library().save_transcript(&folder, &r, opts.translate)?)
        }
        None => None,
    };
    Ok(TranscribeResponse {
        library_path,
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
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        dictation::toggle(app);
                    }
                })
                .build(),
        )
        .manage(dictation::Dictation::default())
        .setup(|app| {
            dictation::register_hotkey(app.handle());
            Ok(())
        })
        .manage(AppState {
            cancel: Arc::new(AtomicBool::new(false)),
            engine: Arc::new(Transcriber::new(lt_core::default_models_dir())),
            config: Mutex::new(Config::load()),
        })
        .invoke_handler(tauri::generate_handler![
            expand_paths,
            system_info,
            list_models,
            download_model,
            tinyasr_languages,
            set_tinyasr_languages,
            cancel,
            transcribe,
            library_info,
            library_set_root,
            library_tree,
            library_read,
            library_write,
            library_mkdir,
            library_rename,
            library_move,
            library_delete,
            library_search,
            library_abs,
            dictation::dictation_info,
            dictation::dictation_start,
            dictation::dictation_stop,
            dictation::dictation_set_mic,
            dictation::dictation_set_hotkey,
            dictation::library_save_text
        ])
        .run(tauri::generate_context!())
        .expect("error while running Local Transcriber");
}
