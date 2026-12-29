//! `lt` — Local Transcriber command line and MCP server.

mod mcp;

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clap::{Parser, Subcommand};
use lt_core::{models, tiny_models, Config, Event, Format, Library, TranscribeOptions, Transcriber};

#[derive(Parser)]
#[command(
    name = "lt",
    version,
    about = "Local Transcriber: offline video & audio transcription with TinyASR (CPU) or Whisper (GPU via Vulkan)",
    after_help = "Examples:\n  lt transcribe interview.mp4\n  lt transcribe *.mp4 -f srt,md -o subs\n  lt transcribe D:\\Lectures --library Lectures   (whole folder)\n  lt transcribe talk.mkv --print --no-files\n  lt transcribe call.mp4 --library Clients/Acme\n  lt library search \"pricing\"\n  lt models download tinyasr --languages en,hi\n  lt models download turbo\n  lt mcp            (run as an MCP server for AI agents)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Transcribe video/audio files or whole folders
    #[command(visible_alias = "t")]
    Transcribe {
        /// Video/audio files, wildcards (*.mp4) or folders (subfolders included)
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Don't look inside subfolders of the folders given
        #[arg(long)]
        no_recurse: bool,
        /// tinyasr, or a Whisper model (turbo = large-v3-turbo-q5_0). Default: tinyasr if downloaded, else your Whisper model
        #[arg(short, long, default_value = "default")]
        model: String,
        /// Spoken language code (en, hi, es, ...) or auto
        #[arg(short, long, default_value = "auto")]
        language: String,
        /// Translate speech to English (always uses a Whisper model)
        #[arg(long)]
        translate: bool,
        /// Output formats, comma separated: txt,srt,vtt,json,md
        #[arg(short, long, value_delimiter = ',', default_value = "txt,srt")]
        format: Vec<Format>,
        /// Output folder (default: next to each file). Subfolders of a given folder are mirrored
        #[arg(short, long)]
        out_dir: Option<PathBuf>,
        /// Don't write any files (combine with --print or --json)
        #[arg(long)]
        no_files: bool,
        /// Also save a Markdown note to the Library (optionally into FOLDER, e.g. "Clients/Acme"; subfolders are mirrored)
        #[arg(long, value_name = "FOLDER", num_args = 0..=1, default_missing_value = "")]
        library: Option<String>,
        /// Print the transcript text to stdout
        #[arg(long)]
        print: bool,
        /// Print machine-readable JSON results to stdout
        #[arg(long)]
        json: bool,
        /// Run on CPU instead of GPU
        #[arg(long)]
        cpu: bool,
        /// No progress output on stderr
        #[arg(short, long)]
        quiet: bool,
    },
    /// List or download speech models
    Models {
        #[command(subcommand)]
        cmd: ModelsCmd,
    },
    /// Browse and search the Markdown transcript library
    #[command(visible_alias = "lib")]
    Library {
        #[command(subcommand)]
        cmd: LibraryCmd,
    },
    /// Run as a Model Context Protocol server over stdio (for AI agents)
    Mcp,
    /// Check ffmpeg, GPU backend and installed models
    Doctor,
}

#[derive(Subcommand)]
enum ModelsCmd {
    /// Show available models and which are downloaded
    List {
        #[arg(long)]
        json: bool,
    },
    /// Download a model (tinyasr, turbo, small, large-v3, ...)
    Download {
        name: String,
        /// TinyASR only: languages auto-detect may choose between, e.g. en,hi,ta (replaces the current choice)
        #[arg(short, long, value_delimiter = ',')]
        languages: Vec<String>,
    },
    /// Show TinyASR's languages (● = auto-detect may choose it, ✓ = downloaded)
    Languages {
        #[arg(long)]
        json: bool,
    },
    /// Print the models folder
    Path,
}

#[derive(Subcommand)]
enum LibraryCmd {
    /// Print the library folder
    Path,
    /// Change the library folder (shared with the desktop app)
    SetPath { dir: PathBuf },
    /// List all notes
    List {
        #[arg(long)]
        json: bool,
    },
    /// Full-text search
    Search {
        query: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Print a note's Markdown (path relative to the library)
    Read { path: String },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let code = rt.block_on(run(cli));
    // whisper/ggml background threads must not keep the process alive
    rt.shutdown_background();
    code
}

async fn run(cli: Cli) -> ExitCode {
    let models_dir = lt_core::default_models_dir();
    match cli.cmd {
        Cmd::Mcp => {
            lt_core::quiet_logs();
            match mcp::serve(Transcriber::new(models_dir)).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("lt mcp: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Cmd::Doctor => {
            println!("lt {}", env!("CARGO_PKG_VERSION"));
            match lt_core::find_ffmpeg() {
                Some(p) => println!("ffmpeg:  {}", p.display()),
                None => println!("ffmpeg:  NOT FOUND (put ffmpeg.exe next to lt.exe or on PATH)"),
            }
            println!("gpu:     Vulkan, for Whisper models (--cpu to disable). TinyASR always runs on the CPU");
            println!("threads: {}", lt_core::thread_count());
            println!("models:  {}", models_dir.display());
            for m in models::list(&models_dir).iter().filter(|m| m.downloaded) {
                println!("         ✓ {} ({} MB)", m.name, m.size_mb);
            }
            ExitCode::SUCCESS
        }
        Cmd::Models { cmd } => models_cmd(cmd, &models_dir).await,
        Cmd::Library { cmd } => library_cmd(cmd),
        Cmd::Transcribe {
            files,
            no_recurse,
            model,
            language,
            translate,
            format,
            out_dir,
            no_files,
            library,
            print,
            json,
            cpu,
            quiet,
        } => {
            lt_core::quiet_logs();
            let lib = Library::new(Config::load().library_dir());
            let engine = Arc::new(Transcriber::new(models_dir));
            let cancel = Arc::new(AtomicBool::new(false));
            {
                let c = cancel.clone();
                tokio::spawn(async move {
                    if tokio::signal::ctrl_c().await.is_ok() {
                        c.store(true, Ordering::SeqCst);
                        eprintln!("\nCancelling…");
                    }
                });
            }
            let show = !quiet && std::io::stderr().is_terminal();
            let inputs: Vec<PathBuf> = files.iter().flat_map(|f| lt_core::media::expand_wildcards(f)).collect();
            let missing: Vec<_> = inputs.iter().filter(|p| !p.exists()).collect();
            if inputs.is_empty() || !missing.is_empty() {
                let what = missing.first().map(|p| p.display().to_string()).unwrap_or_else(|| "nothing matched".into());
                eprintln!("error: not found: {what}");
                return ExitCode::from(1);
            }
            let found = lt_core::media::collect(&inputs, !no_recurse);
            if found.files.is_empty() {
                eprintln!("error: no video or audio files found");
                return ExitCode::from(1);
            }
            if !quiet && (found.folders > 0 || found.skipped > 0 || found.truncated) {
                eprintln!(
                    "Found {} file(s){}{}{}",
                    found.files.len(),
                    if found.folders > 0 { format!(" in {} folder(s)", found.folders) } else { String::new() },
                    if found.skipped > 0 { format!(", skipped {} non-media", found.skipped) } else { String::new() },
                    if found.truncated { format!(" (stopped at {})", lt_core::media::MAX_FILES) } else { String::new() },
                );
            }
            let total = found.files.len();
            let mut results = Vec::new();
            let mut failed = 0;

            for (i, lt_core::media::MediaFile { path: file, sub_dir }) in found.files.into_iter().enumerate() {
                if cancel.load(Ordering::SeqCst) {
                    break;
                }
                let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let label = if total > 1 { format!("[{}/{}] {name}", i + 1, total) } else { name.clone() };
                let opts = TranscribeOptions {
                    path: file.clone(),
                    model: model.clone(),
                    language: language.clone(),
                    translate,
                    formats: if no_files { vec![] } else { format.clone() },
                    out_dir: out_dir.as_ref().map(|d| if sub_dir.is_empty() { d.clone() } else { d.join(&sub_dir) }),
                    use_gpu: !cpu,
                };
                let lbl = label.clone();
                let sink: lt_core::engine::EventSink = Arc::new(move |e| {
                    if let Event::Progress { percent, stage } = e {
                        if show {
                            eprint!("\r\x1b[2K{lbl}  {:>3.0}%  {stage}", percent);
                            let _ = std::io::stderr().flush();
                        }
                    }
                });
                let (eng, c) = (engine.clone(), cancel.clone());
                let res = tokio::task::spawn_blocking(move || eng.transcribe(&opts, c, sink)).await;
                if show {
                    eprint!("\r\x1b[2K");
                }
                match res {
                    Ok(Ok(mut r)) => {
                        if let Some(folder) = &library {
                            let folder = [folder.trim_matches('/'), sub_dir.as_str()]
                                .iter()
                                .filter(|s| !s.is_empty())
                                .copied()
                                .collect::<Vec<_>>()
                                .join("/");
                            match lib.save_transcript(&folder, &r, translate) {
                                Ok(rel) => r.outputs.push(rel.split('/').fold(lib.root().to_path_buf(), |p, c| p.join(c))),
                                Err(e) => {
                                    eprintln!("✗ {label}: couldn't save to library: {e}");
                                    failed += 1;
                                }
                            }
                        }
                        if !quiet {
                            eprintln!(
                                "✓ {label}  {:.0}s audio in {:.1}s  lang={}",
                                r.duration, r.elapsed, r.language
                            );
                            for o in &r.outputs {
                                eprintln!("    {}", o.display());
                            }
                        }
                        if print {
                            println!("{}", r.text());
                        }
                        results.push(r);
                    }
                    Ok(Err(lt_core::Error::Cancelled)) => {
                        eprintln!("✗ {label}: cancelled");
                        return ExitCode::from(130);
                    }
                    Ok(Err(e)) => {
                        eprintln!("✗ {label}: {e}");
                        failed += 1;
                    }
                    Err(e) => {
                        eprintln!("✗ {label}: worker crashed: {e}");
                        failed += 1;
                    }
                }
            }
            if json {
                let out: Vec<_> = results
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "source": r.source, "model": r.model, "language": r.language,
                            "duration": r.duration, "elapsed": r.elapsed,
                            "outputs": r.outputs, "text": r.text(), "segments": r.segments,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            }
            if failed > 0 {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
    }
}

fn library_cmd(cmd: LibraryCmd) -> ExitCode {
    let fail = |e: String| {
        eprintln!("{e}");
        ExitCode::FAILURE
    };
    let mut cfg = Config::load();
    let lib = Library::new(cfg.library_dir());
    match cmd {
        LibraryCmd::Path => {
            println!("{}", lib.root().display());
            ExitCode::SUCCESS
        }
        LibraryCmd::SetPath { dir } => {
            let dir = std::path::absolute(&dir).unwrap_or(dir);
            cfg.library_dir = Some(dir.clone());
            if let Err(e) = cfg.save().and_then(|_| std::fs::create_dir_all(&dir).map_err(|e| e.to_string())) {
                return fail(e);
            }
            println!("{}", dir.display());
            ExitCode::SUCCESS
        }
        LibraryCmd::List { json } => match lib.notes() {
            Ok(notes) if json => {
                println!("{}", serde_json::to_string_pretty(&notes).unwrap_or_default());
                ExitCode::SUCCESS
            }
            Ok(notes) => {
                for n in &notes {
                    println!("{:<50}  {}", n.path, n.title.as_deref().unwrap_or(""));
                }
                eprintln!("{} note(s) in {}", notes.len(), lib.root().display());
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        LibraryCmd::Search { query, limit, json } => match lib.search(&query, limit) {
            Ok(hits) if json => {
                println!("{}", serde_json::to_string_pretty(&hits).unwrap_or_default());
                ExitCode::SUCCESS
            }
            Ok(hits) => {
                for h in &hits {
                    println!("{}  ({} match{})\n    {}\n", h.path, h.matches, if h.matches == 1 { "" } else { "es" }, h.snippet);
                }
                if hits.is_empty() {
                    eprintln!("No matches.");
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
        LibraryCmd::Read { path } => match lib.read(&path) {
            Ok(n) => {
                print!("{}", n.raw);
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        },
    }
}

async fn models_cmd(cmd: ModelsCmd, dir: &std::path::Path) -> ExitCode {
    match cmd {
        ModelsCmd::Path => {
            println!("{}", dir.display());
            ExitCode::SUCCESS
        }
        ModelsCmd::List { json } => {
            let list = models::list(dir);
            if json {
                println!("{}", serde_json::to_string_pretty(&list).unwrap_or_default());
            } else {
                for m in list {
                    let mark = if m.downloaded { "✓" } else { " " };
                    println!("{mark} {:<22} {:>5} MB  {}", m.name, m.size_mb, m.note);
                }
                println!("\nDownload with: lt models download <name>   (turbo = {})", models::DEFAULT_WHISPER);
                println!("TinyASR languages: lt models languages");
            }
            ExitCode::SUCCESS
        }
        ModelsCmd::Languages { json } => {
            let list = tiny_models::languages(dir, &Config::load().tinyasr_languages());
            if json {
                println!("{}", serde_json::to_string_pretty(&list).unwrap_or_default());
            } else {
                for l in list {
                    println!("{} {} {:<12} {}", if l.enabled { "●" } else { " " }, if l.downloaded { "✓" } else { " " }, l.code, l.name);
                }
                println!("\nChoose with: lt models download tinyasr --languages en,hi");
            }
            ExitCode::SUCCESS
        }
        ModelsCmd::Download { name, languages } => {
            if !languages.is_empty() {
                let saved = match models::resolve(&name) {
                    Ok(tiny_models::NAME) => tiny_models::clean_languages(&languages).and_then(|l| {
                        let mut cfg = Config::load();
                        cfg.tinyasr_languages = l;
                        cfg.save()
                    }),
                    Ok(_) => Err("--languages is only for tinyasr (Whisper models know all their languages).".into()),
                    Err(e) => Err(e),
                };
                if let Err(e) = saved {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            }
            let show = std::io::stderr().is_terminal();
            let res = models::download(dir, &name, |got, total| {
                if show && total > 0 {
                    eprint!(
                        "\r\x1b[2KDownloading {name}: {:.0} / {:.0} MB ({:.0}%)",
                        got as f64 / 1e6,
                        total as f64 / 1e6,
                        got as f64 * 100.0 / total as f64
                    );
                }
            })
            .await;
            if show {
                eprintln!();
            }
            match res {
                Ok(p) => {
                    println!("{}", p.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Download failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}
