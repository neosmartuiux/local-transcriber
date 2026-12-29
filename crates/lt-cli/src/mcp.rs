//! MCP server (stdio) exposing Local Transcriber to AI agents.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lt_core::{models, Event, Format, TranscribeOptions, Transcriber};
use rmcp::{
    handler::server::{tool::ToolRouter, wrapper::Parameters},
    model::*,
    schemars, tool, tool_handler, tool_router,
    service::RequestContext,
    ErrorData as McpError, RoleServer, ServerHandler, ServiceExt,
};
use serde::Deserialize;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct TranscribeArgs {
    /// Absolute path to a video or audio file (mp4, mkv, mov, webm, mp3, wav, m4a, flac, ...).
    pub path: String,
    /// "tinyasr" (default once downloaded: very fast, CPU) or a Whisper model: "turbo" (recommended for translation and languages TinyASR lacks), "tiny", "base", "small", "medium", "large-v3-turbo", "large-v3".
    #[serde(default)]
    pub model: Option<String>,
    /// Spoken language as ISO code ("en", "hi", "es", ...) or "auto" (default). With tinyasr, auto chooses between the languages the user turned on.
    #[serde(default)]
    pub language: Option<String>,
    /// Translate the speech to English instead of transcribing it (needs a downloaded Whisper model). Default false.
    #[serde(default)]
    pub translate: Option<bool>,
    /// Files to write next to the media (or in out_dir): any of "txt", "srt", "vtt", "json", "md". Default: none (transcript is only returned).
    #[serde(default)]
    pub formats: Option<Vec<String>>,
    /// Folder for the output files. Default: same folder as the media file.
    #[serde(default)]
    pub out_dir: Option<String>,
    /// Include per-segment timestamps in the result. Default false.
    #[serde(default)]
    pub include_segments: Option<bool>,
    /// Use the GPU (Vulkan) for Whisper models. Default true.
    #[serde(default)]
    pub use_gpu: Option<bool>,
    /// Also save the transcript as a Markdown note in the user's Library. Default false.
    #[serde(default)]
    pub save_to_library: Option<bool>,
    /// Library sub-folder for the note, e.g. "Meetings/2026" (created if missing). Default: library root.
    #[serde(default)]
    pub library_folder: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LibraryListArgs {
    /// Only notes inside this library folder (e.g. "Clients"). Default: all notes.
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LibrarySearchArgs {
    /// Words to look for (case-insensitive) in note titles, paths and text.
    pub query: String,
    /// Max results. Default 20.
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LibraryReadArgs {
    /// Note path relative to the library, as returned by library_list / library_search (e.g. "Clients/call.md").
    pub path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DownloadArgs {
    /// Model name or alias, e.g. "tinyasr", "turbo", "small", "large-v3".
    pub name: String,
    /// tinyasr only: languages auto-detect may choose between, e.g. ["en","hi"]. Replaces the user's current choice. Default: keep it.
    #[serde(default)]
    pub languages: Option<Vec<String>>,
}

#[derive(Clone)]
pub struct LtServer {
    engine: Arc<Transcriber>,
    /// One GPU job at a time.
    busy: Arc<tokio::sync::Mutex<()>>,
    #[allow(dead_code)] // read by the #[tool_handler] macro
    tool_router: ToolRouter<Self>,
}

/// Re-read config on every call so a library moved in the desktop app is picked up.
fn library() -> lt_core::Library {
    lt_core::Library::new(lt_core::Config::load().library_dir())
}

fn text_result(v: serde_json::Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(
        serde_json::to_string_pretty(&v).unwrap_or_default(),
    )])
}

fn tool_error(msg: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(msg.into())])
}

#[tool_router]
impl LtServer {
    pub fn new(engine: Transcriber) -> Self {
        Self {
            engine: Arc::new(engine),
            busy: Arc::new(tokio::sync::Mutex::new(())),
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Transcribe (or translate to English) a local video/audio file, fully offline on this PC. Returns the transcript text, detected language, duration and any files written. Sends progress notifications when a progressToken is given; long files take a small fraction of their length."
    )]
    async fn transcribe(
        &self,
        Parameters(args): Parameters<TranscribeArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let mut formats = Vec::new();
        for f in args.formats.unwrap_or_default() {
            match f.parse::<Format>() {
                Ok(f) => formats.push(f),
                Err(e) => return Ok(tool_error(e)),
            }
        }
        let opts = TranscribeOptions {
            path: PathBuf::from(&args.path),
            model: args.model.unwrap_or_else(|| "default".into()),
            language: args.language.unwrap_or_else(|| "auto".into()),
            translate: args.translate.unwrap_or(false),
            formats,
            out_dir: args.out_dir.map(PathBuf::from),
            use_gpu: args.use_gpu.unwrap_or(true),
        };
        if !opts.path.is_absolute() {
            return Ok(tool_error(format!(
                "Please pass an absolute path (got '{}').",
                args.path
            )));
        }

        let _guard = self.busy.lock().await;

        // Cancellation from the client -> engine flag
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let (c, ct) = (cancel.clone(), ctx.ct.clone());
            tokio::spawn(async move {
                ct.cancelled().await;
                c.store(true, Ordering::SeqCst);
            });
        }

        // Progress notifications (only if the client asked for them)
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(f64, String)>();
        if let Some(token) = ctx.meta.get_progress_token() {
            let peer = ctx.peer.clone();
            tokio::spawn(async move {
                let mut last = -1.0;
                while let Some((pct, msg)) = rx.recv().await {
                    if pct - last < 1.0 && pct < 100.0 {
                        continue;
                    }
                    last = pct;
                    let _ = peer
                        .notify_progress(
                            ProgressNotificationParam::new(token.clone(), pct.round())
                                .with_total(100.0)
                                .with_message(msg),
                        )
                        .await;
                }
            });
        }
        let sink: lt_core::engine::EventSink = Arc::new(move |e| {
            if let Event::Progress { percent, stage } = e {
                let _ = tx.send((percent, stage));
            }
        });

        let r_translate = opts.translate;
        let engine = self.engine.clone();
        let res = tokio::task::spawn_blocking(move || engine.transcribe(&opts, cancel, sink))
            .await
            .map_err(|e| McpError::internal_error(format!("worker crashed: {e}"), None))?;

        match res {
            Ok(r) => {
                let library_path = if args.save_to_library.unwrap_or(false) || args.library_folder.is_some() {
                    let folder = args.library_folder.as_deref().unwrap_or("");
                    match library().save_transcript(folder, &r, r_translate) {
                        Ok(p) => Some(p),
                        Err(e) => return Ok(tool_error(format!("Transcribed, but saving to the library failed: {e}"))),
                    }
                } else {
                    None
                };
                let mut v = serde_json::json!({
                    "library_path": library_path,
                    "source": r.source,
                    "language": r.language,
                    "duration_seconds": (r.duration * 10.0).round() / 10.0,
                    "elapsed_seconds": (r.elapsed * 10.0).round() / 10.0,
                    "model": r.model,
                    "outputs": r.outputs,
                    "text": r.text(),
                });
                if args.include_segments.unwrap_or(false) {
                    v["segments"] = serde_json::to_value(&r.segments).unwrap_or_default();
                }
                Ok(text_result(v))
            }
            Err(lt_core::Error::Cancelled) => Ok(tool_error("Cancelled")),
            Err(e) => Ok(tool_error(e.to_string())),
        }
    }

    #[tool(description = "List the speech models this transcriber can use, their size and whether each is already downloaded, plus the languages turned on for TinyASR.")]
    async fn list_models(&self) -> Result<CallToolResult, McpError> {
        let list = models::list(self.engine.models_dir());
        Ok(text_result(serde_json::json!({
            "models_dir": self.engine.models_dir(),
            "default": models::default_model(self.engine.models_dir()),
            "tinyasr_languages": lt_core::Config::load().tinyasr_languages(),
            "models": list,
        })))
    }

    #[tool(description = "Download a speech model so it can be used offline (one-time). \"tinyasr\" is small (about 30-40 MB per language group); \"turbo\" is the recommended Whisper model (547 MB), needed for translation.")]
    async fn download_model(
        &self,
        Parameters(args): Parameters<DownloadArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        if let Some(langs) = args.languages.as_ref().filter(|l| !l.is_empty()) {
            if models::resolve(&args.name) != Ok(lt_core::tiny_models::NAME) {
                return Ok(tool_error("`languages` is only for tinyasr."));
            }
            let saved = lt_core::tiny_models::clean_languages(langs).and_then(|l| {
                let mut cfg = lt_core::Config::load();
                cfg.tinyasr_languages = l;
                cfg.save()
            });
            if let Err(e) = saved {
                return Ok(tool_error(e));
            }
        }
        let token = ctx.meta.get_progress_token();
        let peer = ctx.peer.clone();
        let dir = self.engine.models_dir().to_path_buf();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u64, u64)>();
        if let Some(token) = token {
            tokio::spawn(async move {
                while let Some((got, total)) = rx.recv().await {
                    let mut p = ProgressNotificationParam::new(token.clone(), got as f64);
                    if total > 0 {
                        p = p.with_total(total as f64);
                    }
                    let _ = peer.notify_progress(p).await;
                }
            });
        }
        match models::download(&dir, &args.name, |got, total| {
            let _ = tx.send((got, total));
        })
        .await
        {
            Ok(path) => Ok(text_result(serde_json::json!({ "downloaded": path }))),
            Err(e) => Ok(tool_error(e)),
        }
    }

    #[tool(description = "List the Markdown transcript notes in the user's Library (path relative to the library, title, last modified). Optionally limit to one folder.")]
    async fn library_list(&self, Parameters(args): Parameters<LibraryListArgs>) -> Result<CallToolResult, McpError> {
        let lib = library();
        let notes = match lib.notes() {
            Ok(n) => n,
            Err(e) => return Ok(tool_error(e)),
        };
        let prefix = args.folder.as_deref().map(|f| f.trim_matches('/').to_string()).filter(|f| !f.is_empty());
        let notes: Vec<_> = notes
            .into_iter()
            .filter(|n| prefix.as_ref().map_or(true, |p| n.path.starts_with(&format!("{p}/"))))
            .map(|n| serde_json::json!({ "path": n.path, "title": n.title, "modified": n.modified }))
            .collect();
        Ok(text_result(serde_json::json!({
            "library": lib.root(),
            "folders": lib.folders().unwrap_or_default(),
            "notes": notes,
        })))
    }

    #[tool(description = "Full-text search across the user's transcript Library. Returns matching notes with a text snippet, best matches first.")]
    async fn library_search(&self, Parameters(args): Parameters<LibrarySearchArgs>) -> Result<CallToolResult, McpError> {
        match library().search(&args.query, args.limit.unwrap_or(20).clamp(1, 100)) {
            Ok(hits) => Ok(text_result(serde_json::json!({ "query": args.query, "hits": hits }))),
            Err(e) => Ok(tool_error(e)),
        }
    }

    #[tool(description = "Read one transcript note from the Library as Markdown (with its metadata: source media, language, duration, model).")]
    async fn library_read(&self, Parameters(args): Parameters<LibraryReadArgs>) -> Result<CallToolResult, McpError> {
        match library().read(&args.path) {
            Ok(n) => Ok(text_result(serde_json::json!({
                "path": n.path, "title": n.title, "meta": n.meta, "markdown": n.body,
            }))),
            Err(e) => Ok(tool_error(e)),
        }
    }

    #[tool(description = "Check the transcriber setup: ffmpeg location, GPU backend, CPU threads and downloaded models.")]
    async fn system_info(&self) -> Result<CallToolResult, McpError> {
        let downloaded: Vec<_> = models::list(self.engine.models_dir())
            .into_iter()
            .filter(|m| m.downloaded)
            .map(|m| m.name)
            .collect();
        Ok(text_result(serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "ffmpeg": lt_core::find_ffmpeg(),
            "gpu_backend": "vulkan",
            "threads": lt_core::thread_count(),
            "models_dir": self.engine.models_dir(),
            "downloaded_models": downloaded,
        })))
    }
}

#[tool_handler]
impl ServerHandler for LtServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("local-transcriber", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Offline speech-to-text for local video/audio files on the user's PC (TinyASR or Whisper). \
                 Call `transcribe` with an absolute file path. If it reports a missing model, call \
                 `download_model` with name \"tinyasr\" first (or \"turbo\" to translate). Pass `formats` (e.g. [\"srt\",\"md\"]) to also save files, \
                 or `save_to_library: true` (+ optional `library_folder`) to file it in the user's Markdown Library. \
                 Use `library_search` / `library_list` / `library_read` to find and read past transcripts.",
            )
    }
}

pub async fn serve(engine: Transcriber) -> Result<(), Box<dyn std::error::Error>> {
    let service = LtServer::new(engine).serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
