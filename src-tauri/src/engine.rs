use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::{models, AppState, TranscribeRequest, TranscribeResult};

const SAMPLE_RATE: f64 = 16_000.0;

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
struct Segment {
    start: f64,
    end: f64,
    text: String,
}

pub fn thread_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 16)
}

fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Bundled sidecar next to the exe first, then anything on PATH.
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in ["ffmpeg.exe", "ffmpeg-x86_64-pc-windows-msvc.exe", "ffmpeg"] {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let ok = no_window(&mut Command::new("ffmpeg"))
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    ok.then(|| PathBuf::from("ffmpeg"))
}

/// Decode any audio/video file to 16 kHz mono f32 PCM via ffmpeg.
fn decode_audio(path: &str, cancel: &std::sync::atomic::AtomicBool) -> Result<Vec<f32>, String> {
    let ffmpeg = find_ffmpeg().ok_or("ffmpeg not found")?;
    let mut child = no_window(&mut Command::new(ffmpeg))
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Couldn't start ffmpeg: {e}"))?;

    let mut stderr = child.stderr.take().unwrap();
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });

    let mut stdout = child.stdout.take().unwrap();
    let mut bytes = Vec::with_capacity(16_000 * 4 * 60);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            return Err("Cancelled".into());
        }
        let n = stdout.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let err = err_thread.join().unwrap_or_default();
    if !status.success() {
        let msg = err.lines().last().unwrap_or("unknown error").to_string();
        return Err(format!("Couldn't read the file: {msg}"));
    }
    let samples: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    if samples.len() < 1600 {
        return Err("No audio track found in this file.".into());
    }
    Ok(samples)
}

fn load_context(app: &AppHandle, model: &str, use_gpu: bool) -> Result<Arc<WhisperContext>, String> {
    let path = models::model_path(app, model)?;
    if !path.exists() {
        return Err(format!("Model '{model}' isn't downloaded."));
    }
    let key = path.display().to_string();
    let st = app.state::<AppState>();
    let mut guard = st.ctx.lock().map_err(|_| "model lock poisoned")?;
    if let Some((k, gpu, ctx)) = guard.as_ref() {
        if *k == key && *gpu == use_gpu {
            return Ok(ctx.clone());
        }
    }
    *guard = None; // free VRAM from the old model first
    let mut params = WhisperContextParameters::default();
    params.use_gpu(use_gpu);
    params.flash_attn(use_gpu);
    let ctx = WhisperContext::new_with_params(&key, params)
        .map_err(|e| format!("Couldn't load model: {e}"))?;
    let ctx = Arc::new(ctx);
    *guard = Some((key, use_gpu, ctx.clone()));
    Ok(ctx)
}

pub fn run_job(app: &AppHandle, req: TranscribeRequest) -> Result<TranscribeResult, String> {
    let started = Instant::now();
    let st = app.state::<AppState>();
    let cancel = st.cancel.clone();
    let id = req.id;
    let emit = |percent: f64, stage: &str| {
        let _ = app.emit("job-progress", Progress { id, percent, stage: stage.into() });
    };

    emit(1.0, "Extracting audio…");
    let audio = decode_audio(&req.path, &cancel)?;
    let duration = audio.len() as f64 / SAMPLE_RATE;

    emit(4.0, "Loading model…");
    let ctx = load_context(app, &req.model, req.use_gpu)?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Cancelled".into());
    }
    let mut wstate = ctx.create_state().map_err(|e| format!("Couldn't init model: {e}"))?;

    let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
    params.set_n_threads(thread_count() as i32);
    params.set_language(Some(req.language.as_str()));
    params.set_translate(req.translate);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_suppress_blank(true);
    params.set_token_timestamps(false);

    let app_p = app.clone();
    params.set_progress_callback_safe(move |p: i32| {
        let pct = 5.0 + (p as f64) * 0.95;
        let _ = app_p.emit(
            "job-progress",
            Progress { id, percent: pct.min(99.0), stage: format!("Transcribing… {p}%") },
        );
    });

    let app_s = app.clone();
    params.set_segment_callback_safe_lossy(move |seg: whisper_rs::SegmentCallbackData| {
        let _ = app_s.emit(
            "job-segment",
            SegmentEvent {
                id,
                start: seg.start_timestamp as f64 / 100.0,
                end: seg.end_timestamp as f64 / 100.0,
                text: seg.text.trim().to_string(),
            },
        );
    });

    // whisper-rs 0.15.1's set_abort_callback_safe casts its boxed closure to the wrong
    // type (always aborts), so wire the raw callback straight to our AtomicBool.
    // `cancel` (an Arc) outlives `wstate.full()` below, so the pointer stays valid.
    unsafe extern "C" fn abort_trampoline(user_data: *mut std::ffi::c_void) -> bool {
        let flag = &*(user_data as *const std::sync::atomic::AtomicBool);
        flag.load(Ordering::SeqCst)
    }
    unsafe {
        params.set_abort_callback(Some(abort_trampoline));
        params.set_abort_callback_user_data(Arc::as_ptr(&cancel) as *mut std::ffi::c_void);
    }

    emit(5.0, "Transcribing…");
    let res = wstate.full(params, &audio);
    if cancel.load(Ordering::SeqCst) {
        return Err("Cancelled".into());
    }
    res.map_err(|e| format!("Transcription failed: {e}"))?;

    // Collect segments
    let mut segments = Vec::new();
    for seg in wstate.as_iter() {
        let text = seg.to_str_lossy().map_err(|e| e.to_string())?.trim().to_string();
        if text.is_empty() {
            continue;
        }
        segments.push(Segment {
            start: seg.start_timestamp() as f64 / 100.0,
            end: seg.end_timestamp() as f64 / 100.0,
            text,
        });
    }

    let language = if req.language == "auto" {
        let lid = wstate.full_lang_id_from_state();
        whisper_rs::get_lang_str(lid).unwrap_or("unknown").to_string()
    } else {
        req.language.clone()
    };

    emit(99.0, "Saving files…");
    let outputs = write_outputs(&req, &segments, &language, duration)?;

    Ok(TranscribeResult {
        outputs,
        language,
        duration,
        elapsed: started.elapsed().as_secs_f64(),
    })
}

// ---------------- output writers ----------------

fn ts(sec: f64, sep: char) -> String {
    let ms = (sec * 1000.0).round().max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}{}{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        sep,
        ms % 1000
    )
}

fn write_outputs(
    req: &TranscribeRequest,
    segs: &[Segment],
    language: &str,
    duration: f64,
) -> Result<Vec<String>, String> {
    let src = Path::new(&req.path);
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("transcript");
    let dir = match &req.out_dir {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => src.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")),
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for fmt in &req.formats {
        let content = match fmt.as_str() {
            "txt" => segs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n") + "\n",
            "srt" => segs
                .iter()
                .enumerate()
                .map(|(i, s)| format!("{}\n{} --> {}\n{}\n", i + 1, ts(s.start, ','), ts(s.end, ','), s.text))
                .collect::<Vec<_>>()
                .join("\n"),
            "vtt" => {
                let body = segs
                    .iter()
                    .map(|s| format!("{} --> {}\n{}\n", ts(s.start, '.'), ts(s.end, '.'), s.text))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("WEBVTT\n\n{body}")
            }
            "json" => serde_json::to_string_pretty(&serde_json::json!({
                "source": req.path,
                "language": language,
                "duration": duration,
                "model": req.model,
                "task": if req.translate { "translate" } else { "transcribe" },
                "segments": segs,
            }))
            .map_err(|e| e.to_string())?,
            _ => continue,
        };
        let p = dir.join(format!("{stem}.{fmt}"));
        std::fs::write(&p, content).map_err(|e| format!("Couldn't save {}: {e}", p.display()))?;
        out.push(p.display().to_string());
    }
    Ok(out)
}
