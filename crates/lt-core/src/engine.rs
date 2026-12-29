use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::{models, output, tiny_models, Config, Error, Result, Segment, TranscribeOptions, TranscribeResult};

const SAMPLE_RATE: f64 = 16_000.0;

/// Progress events emitted while a job runs.
#[derive(Debug, Clone)]
pub enum Event {
    /// Overall percent (0-100) and a human-readable stage.
    Progress { percent: f64, stage: String },
    /// A finished segment (arrives live during transcription).
    Segment(Segment),
}

pub type EventSink = Arc<dyn Fn(Event) + Send + Sync + 'static>;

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

/// ffmpeg next to the running exe (installed app / CLI), then `LT_FFMPEG`, then PATH.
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
    if let Ok(p) = std::env::var("LT_FFMPEG") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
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
pub fn decode_audio(path: &Path, cancel: &AtomicBool) -> Result<Vec<f32>> {
    if !path.is_file() {
        return Err(format!("File not found: {}", path.display()).into());
    }
    let ffmpeg = find_ffmpeg().ok_or("ffmpeg not found (install it or put ffmpeg.exe next to lt.exe)")?;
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
            return Err(Error::Cancelled);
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
        return Err(format!("Couldn't read the file: {msg}").into());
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

/// Holds the models directory and keeps the last loaded model in memory between jobs.
pub struct Transcriber {
    models_dir: PathBuf,
    cache: Mutex<Option<(PathBuf, bool, Arc<WhisperContext>)>>,
    tiny: crate::tiny::Tiny,
}

impl Transcriber {
    pub fn new(models_dir: PathBuf) -> Self {
        Self { models_dir, cache: Mutex::new(None), tiny: Default::default() }
    }

    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    fn load(&self, model: &str, use_gpu: bool) -> Result<Arc<WhisperContext>> {
        let path = models::model_path(&self.models_dir, model)?;
        if !path.exists() {
            return Err(format!(
                "Model '{}' isn't downloaded. Run: lt models download {}",
                models::resolve(model)?,
                models::resolve(model)?
            )
            .into());
        }
        let mut guard = self.cache.lock().map_err(|_| "model lock poisoned")?;
        if let Some((p, gpu, ctx)) = guard.as_ref() {
            if *p == path && *gpu == use_gpu {
                return Ok(ctx.clone());
            }
        }
        *guard = None; // free VRAM from the previous model first
        let mut params = WhisperContextParameters::default();
        params.use_gpu(use_gpu);
        params.flash_attn(use_gpu);
        let ctx = WhisperContext::new_with_params(&path.display().to_string(), params)
            .map_err(|e| format!("Couldn't load model: {e}"))?;
        let ctx = Arc::new(ctx);
        *guard = Some((path, use_gpu, ctx.clone()));
        Ok(ctx)
    }

    /// Live dictation (blocking), always with TinyASR. See [`crate::tiny::Tiny::dictate`].
    pub fn dictate(&self, audio: std::sync::mpsc::Receiver<Vec<f32>>, on: &mut dyn FnMut(crate::Dictated)) -> Result<()> {
        self.tiny.dictate(&self.models_dir, &Config::load().tinyasr_languages(), audio, on)
    }

    /// Run one job (blocking). Call from a worker thread.
    pub fn transcribe(
        &self,
        opts: &TranscribeOptions,
        cancel: Arc<AtomicBool>,
        events: EventSink,
    ) -> Result<TranscribeResult> {
        let started = Instant::now();
        let mut model = match opts.model.trim() {
            "" | "default" => models::default_model(&self.models_dir),
            m => models::resolve(m)?,
        };
        if opts.translate && model == tiny_models::NAME {
            model = models::downloaded_whisper(&self.models_dir)
                .ok_or("TinyASR can't translate. Download a Whisper model for that (recommended: turbo).")?;
        }
        let emit = |percent: f64, stage: &str| {
            events(Event::Progress { percent, stage: stage.to_string() })
        };

        emit(1.0, "Extracting audio…");
        let audio = decode_audio(&opts.path, &cancel)?;
        let duration = audio.len() as f64 / SAMPLE_RATE;

        emit(4.0, "Loading model…");
        let (language, segments) = if model == tiny_models::NAME {
            let enabled = Config::load().tinyasr_languages();
            self.tiny.transcribe(&self.models_dir, &audio, opts.language.trim(), &enabled, &cancel, &events)?
        } else {
            self.whisper(model, opts, &audio, &cancel, &events)?
        };

        let mut result = TranscribeResult {
            source: opts.path.clone(),
            model: model.to_string(),
            language,
            duration,
            elapsed: 0.0,
            segments,
            outputs: vec![],
        };
        emit(99.0, "Saving files…");
        result.outputs = output::write_all(&result, &opts.formats, opts.out_dir.as_deref(), opts.translate)?;
        result.elapsed = started.elapsed().as_secs_f64();
        Ok(result)
    }

    fn whisper(
        &self,
        model: &str,
        opts: &TranscribeOptions,
        audio: &[f32],
        cancel: &Arc<AtomicBool>,
        events: &EventSink,
    ) -> Result<(String, Vec<Segment>)> {
        let ctx = self.load(model, opts.use_gpu)?;
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled);
        }
        let mut state = ctx.create_state().map_err(|e| format!("Couldn't init model: {e}"))?;

        let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
        params.set_n_threads(thread_count() as i32);
        let lang = opts.language.trim().to_ascii_lowercase();
        params.set_language(Some(if lang.is_empty() { "auto" } else { lang.as_str() }));
        params.set_translate(opts.translate);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);

        let ev = events.clone();
        params.set_progress_callback_safe(move |p: i32| {
            ev(Event::Progress {
                percent: (5.0 + p as f64 * 0.95).min(99.0),
                stage: format!("Transcribing… {p}%"),
            })
        });
        let ev = events.clone();
        params.set_segment_callback_safe_lossy(move |seg: whisper_rs::SegmentCallbackData| {
            let text = seg.text.trim().to_string();
            if !text.is_empty() {
                ev(Event::Segment(Segment {
                    start: seg.start_timestamp as f64 / 100.0,
                    end: seg.end_timestamp as f64 / 100.0,
                    text,
                }))
            }
        });

        // whisper-rs 0.15.1's set_abort_callback_safe casts its boxed closure to the wrong
        // type (always aborts), so wire the raw callback straight to our AtomicBool.
        // `cancel` (an Arc) outlives `state.full()` below, so the pointer stays valid.
        unsafe extern "C" fn abort_trampoline(user_data: *mut std::ffi::c_void) -> bool {
            let flag = &*(user_data as *const AtomicBool);
            flag.load(Ordering::SeqCst)
        }
        unsafe {
            params.set_abort_callback(Some(abort_trampoline));
            params.set_abort_callback_user_data(Arc::as_ptr(cancel) as *mut std::ffi::c_void);
        }

        events(Event::Progress { percent: 5.0, stage: "Transcribing…".into() });
        let res = state.full(params, audio);
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled);
        }
        res.map_err(|e| format!("Transcription failed: {e}"))?;

        let mut segments = Vec::new();
        for seg in state.as_iter() {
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

        let language = if lang == "auto" || lang.is_empty() {
            whisper_rs::get_lang_str(state.full_lang_id_from_state())
                .unwrap_or("unknown")
                .to_string()
        } else {
            lang
        };
        Ok((language, segments))
    }
}
