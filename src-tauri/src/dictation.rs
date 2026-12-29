//! The Dictate tab and the global hotkey: microphone -> TinyASR -> the tab, or whatever app has the focus.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lt_core::{resample::Resampler, tiny_models, Config, Dictated};
use lt_desktop::{beep, microphones, Mic, Typist};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::AppState;

/// The first one no other app has taken is used, until the user picks one.
const DEFAULT_HOTKEYS: [&str; 2] = ["Ctrl+Alt+Space", "Ctrl+Alt+D"];

#[derive(Default)]
pub struct Dictation {
    /// Set to stop; present while a dictation is running or finishing.
    stop: Mutex<Option<Arc<AtomicBool>>>,
    /// The hotkey in effect, and why there is none.
    hotkey: Mutex<(Option<String>, Option<String>)>,
}

#[derive(Serialize, Clone)]
struct Update<'a> {
    kind: &'a str,
    text: &'a str,
    level: f32,
    /// Started by the hotkey: text goes to the focused app.
    typing: bool,
}

#[derive(Serialize)]
pub struct Info {
    ready: bool,
    running: bool,
    size_mb: u32,
    languages: Vec<String>,
    hotkey: Option<String>,
    hotkey_error: Option<String>,
    microphones: Vec<String>,
    microphone: Option<String>,
}

fn send(app: &AppHandle, kind: &str, text: &str, level: f32, typing: bool) {
    let _ = app.emit("dictation", Update { kind, text, level, typing });
}

fn start(app: &AppHandle, typing: bool) -> Result<(), String> {
    let stop = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<Dictation>();
        let mut running = state.stop.lock().map_err(|_| "dictation lock")?;
        if running.is_some() {
            return Ok(()); // running, or still writing the last words
        }
        *running = Some(stop.clone());
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&app, typing, &stop)))
            .unwrap_or_else(|_| Err("Dictation stopped unexpectedly.".into()));
        if let Ok(mut running) = app.state::<Dictation>().stop.lock() {
            *running = None;
        }
        title(&app, false);
        if let Err(e) = &done {
            send(&app, "error", e, 0.0, typing);
        }
        if typing {
            beep(false);
        }
        send(&app, "stopped", "", 0.0, typing);
    });
    Ok(())
}

fn title(app: &AppHandle, recording: bool) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_title(if recording { "● Dictating - Local Transcriber" } else { "Local Transcriber" });
    }
}

fn run(app: &AppHandle, typing: bool, stop: &Arc<AtomicBool>) -> Result<(), String> {
    let cfg = Config::load();
    if !tiny_models::is_ready(app.state::<AppState>().engine.models_dir(), &cfg.tinyasr_languages()) {
        return Err("Download TinyASR first: dictation uses it.".into());
    }
    let mut typist = if typing { Some(Typist::new()?) } else { None };
    if typing {
        beep(true);
    }
    let (raw_tx, raw) = channel::<Vec<f32>>();
    let mic = Mic::start(cfg.dictation_mic.as_deref(), raw_tx)?;
    title(app, true);
    send(app, "started", "", 0.0, typing);

    // microphone audio -> 16 kHz, with the level for the meter; ends when stopped or the microphone goes away
    let (tx, rx) = channel::<Vec<f32>>();
    let feeder = {
        let (app, stop) = (app.clone(), stop.clone());
        std::thread::spawn(move || -> Result<(), String> {
            let mut to16k = Resampler::new(mic.rate);
            let (mut sum, mut n, mut quiet_for) = (0f32, 0usize, 0u32);
            while !stop.load(Ordering::SeqCst) {
                let x = match raw.recv_timeout(Duration::from_millis(100)) {
                    Ok(x) => x,
                    Err(RecvTimeoutError::Timeout) => {
                        quiet_for += 1;
                        if quiet_for > 50 {
                            return Err("The microphone stopped sending sound. Check that it's still connected.".into());
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return Err("The microphone was disconnected.".into()),
                };
                quiet_for = 0;
                sum += x.iter().map(|v| v * v).sum::<f32>();
                n += x.len();
                if n >= mic.rate as usize / 10 {
                    send(&app, "level", "", (sum / n as f32).sqrt(), typing);
                    (sum, n) = (0.0, 0);
                }
                if tx.send(to16k.push(&x)).is_err() {
                    break;
                }
            }
            drop(mic);
            // the end of the last word is still on its way
            for x in raw.try_iter() {
                let _ = tx.send(to16k.push(&x));
            }
            let _ = tx.send(to16k.push(&vec![0.0; 200]));
            Ok(())
        })
    };

    let engine = app.state::<AppState>().engine.clone();
    let mut typing_error = None;
    let res = engine.dictate(rx, &mut |d| match d {
        Dictated::Language(l) => send(app, "language", tiny_models::language_name(&l), 0.0, typing),
        Dictated::Partial(t) => send(app, "partial", &t, 0.0, typing),
        Dictated::Final(t) => {
            // our own window shows the text anyway
            let own = app.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false);
            if let Some(k) = typist.as_mut().filter(|_| !own && typing_error.is_none()) {
                typing_error = k.type_text(&t).err();
            }
            send(app, "final", &t, 0.0, typing);
        }
    });
    stop.store(true, Ordering::SeqCst);
    let fed = feeder.join().unwrap_or_else(|_| Err("Recording stopped unexpectedly.".into()));
    res.map_err(|e| e.to_string())?;
    fed?;
    typing_error.map_or(Ok(()), Err)
}

/// Pressed once: start. Pressed again: stop.
pub fn toggle(app: &AppHandle) {
    let running = app.state::<Dictation>().stop.lock().ok().and_then(|s| s.clone());
    match running {
        Some(stop) => stop.store(true, Ordering::SeqCst),
        None => {
            if let Err(e) = start(app, true) {
                send(app, "error", &e, 0.0, true);
            }
        }
    }
}

/// Register the saved hotkey, or the first free default. Failing only leaves the app without one.
pub fn register_hotkey(app: &AppHandle) {
    let wanted = Config::load().dictation_hotkey;
    let result = match &wanted {
        Some(k) if k.is_empty() => (None, None),
        Some(k) => match register(app, k) {
            Ok(()) => (Some(k.clone()), None),
            Err(e) => (None, Some(e)),
        },
        None => match DEFAULT_HOTKEYS.iter().find(|k| register(app, k).is_ok()) {
            Some(k) => (Some(k.to_string()), None),
            None => (None, Some("Other apps are using the usual hotkeys. Choose another one.".into())),
        },
    };
    if let Ok(mut h) = app.state::<Dictation>().hotkey.lock() {
        *h = result;
    }
}

fn register(app: &AppHandle, keys: &str) -> Result<(), String> {
    let s: Shortcut = keys.parse().map_err(|_| format!("'{keys}' can't be used as a hotkey."))?;
    app.global_shortcut().register(s).map_err(|_| format!("Another app is already using {keys}."))
}

#[tauri::command]
pub fn dictation_info(app: AppHandle, state: State<'_, Dictation>, st: State<'_, AppState>) -> Result<Info, String> {
    let _ = app;
    let cfg = Config::load();
    let langs = cfg.tinyasr_languages();
    let (hotkey, hotkey_error) = state.hotkey.lock().map_err(|_| "hotkey lock")?.clone();
    let running = state.stop.lock().map_err(|_| "dictation lock")?.is_some();
    Ok(Info {
        ready: tiny_models::is_ready(st.engine.models_dir(), &langs),
        running,
        size_mb: tiny_models::size_mb(&langs),
        languages: langs.iter().map(|l| tiny_models::language_name(l).to_string()).collect(),
        hotkey,
        hotkey_error,
        microphones: microphones(),
        microphone: cfg.dictation_mic,
    })
}

#[tauri::command]
pub fn dictation_start(app: AppHandle) -> Result<(), String> {
    start(&app, false)
}

#[tauri::command]
pub fn dictation_stop(state: State<'_, Dictation>) -> Result<(), String> {
    if let Some(stop) = state.stop.lock().map_err(|_| "dictation lock")?.as_ref() {
        stop.store(true, Ordering::SeqCst);
    }
    Ok(())
}

#[tauri::command]
pub fn dictation_set_mic(st: State<'_, AppState>, name: Option<String>) -> Result<(), String> {
    let mut cfg = st.config.lock().map_err(|_| "config lock")?;
    cfg.dictation_mic = name.filter(|n| !n.is_empty());
    cfg.save()
}

/// Change the hotkey ("" = off). The old one stays if the new one can't be used.
#[tauri::command]
pub fn dictation_set_hotkey(app: AppHandle, state: State<'_, Dictation>, st: State<'_, AppState>, keys: String) -> Result<(), String> {
    let mut current = state.hotkey.lock().map_err(|_| "hotkey lock")?;
    if current.0.as_deref() == Some(keys.as_str()) {
        return Ok(());
    }
    if !keys.is_empty() {
        register(&app, &keys)?;
    }
    if let Some(old) = current.0.as_deref().and_then(|k| k.parse::<Shortcut>().ok()) {
        let _ = app.global_shortcut().unregister(old);
    }
    *current = (Some(keys.clone()).filter(|k| !k.is_empty()), None);
    let mut cfg = st.config.lock().map_err(|_| "config lock")?;
    cfg.dictation_hotkey = Some(keys);
    cfg.save()
}

#[tauri::command]
pub fn library_save_text(st: State<'_, AppState>, folder: String, title: String, text: String) -> Result<String, String> {
    st.library().save_text(&folder, &title, &text)
}
