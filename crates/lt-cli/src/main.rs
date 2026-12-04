//! `lt` — Local Transcriber command line and MCP server.

mod mcp;

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clap::{Parser, Subcommand};
use lt_core::{models, Event, Format, TranscribeOptions, Transcriber};

#[derive(Parser)]
#[command(
    name = "lt",
    version,
    about = "Local Transcriber: offline video & audio transcription with Whisper (GPU via Vulkan)",
    after_help = "Examples:\n  lt transcribe interview.mp4\n  lt transcribe *.mp4 -f srt,md -o subs\n  lt transcribe talk.mkv --print --no-files\n  lt models download turbo\n  lt mcp            (run as an MCP server for AI agents)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Transcribe one or more video/audio files
    #[command(visible_alias = "t")]
    Transcribe {
        /// Video or audio files
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Model name or alias (turbo = large-v3-turbo-q5_0)
        #[arg(short, long, default_value = "turbo")]
        model: String,
        /// Spoken language code (en, hi, es, ...) or auto
        #[arg(short, long, default_value = "auto")]
        language: String,
        /// Translate speech to English
        #[arg(long)]
        translate: bool,
        /// Output formats, comma separated: txt,srt,vtt,json,md
        #[arg(short, long, value_delimiter = ',', default_value = "txt,srt")]
        format: Vec<Format>,
        /// Output folder (default: next to each file)
        #[arg(short, long)]
        out_dir: Option<PathBuf>,
        /// Don't write any files (combine with --print or --json)
        #[arg(long)]
        no_files: bool,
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
    /// List or download Whisper models
    Models {
        #[command(subcommand)]
        cmd: ModelsCmd,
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
    /// Download a model (e.g. turbo, small, large-v3)
    Download { name: String },
    /// Print the models folder
    Path,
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
            println!("gpu:     Vulkan (whisper.cpp); use --cpu to disable");
            println!("threads: {}", lt_core::thread_count());
            println!("models:  {}", models_dir.display());
            for m in models::list(&models_dir).iter().filter(|m| m.downloaded) {
                println!("         ✓ {} ({} MB)", m.name, m.size_mb);
            }
            ExitCode::SUCCESS
        }
        Cmd::Models { cmd } => models_cmd(cmd, &models_dir).await,
        Cmd::Transcribe {
            files,
            model,
            language,
            translate,
            format,
            out_dir,
            no_files,
            print,
            json,
            cpu,
            quiet,
        } => {
            lt_core::quiet_logs();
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
            let total = files.len();
            let mut results = Vec::new();
            let mut failed = 0;

            for (i, file) in files.into_iter().enumerate() {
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
                    out_dir: out_dir.clone(),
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
                    Ok(Ok(r)) => {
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
                println!("\nDownload with: lt models download <name>   (alias: turbo)");
            }
            ExitCode::SUCCESS
        }
        ModelsCmd::Download { name } => {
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
