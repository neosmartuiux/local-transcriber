//! What dictation needs from the desktop: the microphone, typing into the focused app, and sound cues.

use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use enigo::{Enigo, Keyboard, Settings};

/// Names of the microphones, as [`Mic::start`] takes them.
pub fn microphones() -> Vec<String> {
    let mut names: Vec<String> = cpal::default_host()
        .input_devices()
        .map(|d| d.filter_map(|d| device_name(&d)).collect())
        .unwrap_or_default();
    names.dedup();
    names
}

fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|d| d.name().to_string())
}

/// A running recording. Dropping it stops the microphone and closes the audio channel.
pub struct Mic {
    _stop: Sender<()>,
    /// Sample rate of the audio sent.
    pub rate: u32,
}

impl Mic {
    /// Record mono audio into `audio` until dropped. `name`: None or a missing device = Windows' default.
    pub fn start(name: Option<&str>, audio: Sender<Vec<f32>>) -> Result<Mic, String> {
        let name = name.map(str::to_string);
        let (stop, stopped) = channel::<()>();
        let (ready, is_ready) = channel::<Result<u32, String>>();
        // the stream has to live on the thread that made it
        std::thread::spawn(move || match open(name.as_deref(), audio) {
            Ok((stream, rate)) => {
                let _ = ready.send(Ok(rate));
                let _ = stopped.recv(); // until Mic is dropped
                drop(stream);
            }
            Err(e) => {
                let _ = ready.send(Err(e));
            }
        });
        let rate = is_ready
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| "The microphone didn't respond.".to_string())??;
        Ok(Mic { _stop: stop, rate })
    }
}

fn open(name: Option<&str>, audio: Sender<Vec<f32>>) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let device = name
        .and_then(|n| host.input_devices().ok()?.find(|d| device_name(d).as_deref() == Some(n)))
        .or_else(|| host.default_input_device())
        .ok_or("No microphone found. Plug one in, or turn it on in Windows Settings > System > Sound.")?;
    let blocked = |e: cpal::Error| {
        format!("Couldn't open the microphone ({e}). Check Windows Settings > Privacy & security > Microphone, and that desktop apps are allowed.")
    };
    let config = device.default_input_config().map_err(blocked)?;
    let rate = config.sample_rate();
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, audio),
        SampleFormat::I16 => build::<i16>(&device, config, audio),
        SampleFormat::I32 => build::<i32>(&device, config, audio),
        SampleFormat::U16 => build::<u16>(&device, config, audio),
        SampleFormat::U8 => build::<u8>(&device, config, audio),
        other => return Err(format!("This microphone uses an unsupported format ({other}).")),
    }
    .map_err(blocked)?;
    stream.play().map_err(blocked)?;
    Ok((stream, rate))
}

fn build<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::SupportedStreamConfig,
    audio: Sender<Vec<f32>>,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let channels = config.channels().max(1) as usize;
    device.build_input_stream(
        config.into(),
        move |data: &[T], _: &_| {
            let mono = data
                .chunks_exact(channels)
                .map(|f| f.iter().map(|&s| f32::from_sample(s)).sum::<f32>() / channels as f32)
                .collect();
            let _ = audio.send(mono);
        },
        |e| eprintln!("microphone: {e}"),
        None,
    )
}

/// Types text into whatever app has the focus.
pub struct Typist(Enigo);

impl Typist {
    pub fn new() -> Result<Self, String> {
        Enigo::new(&Settings::default()).map(Typist).map_err(|e| format!("Can't type into other apps: {e}"))
    }

    pub fn type_text(&mut self, text: &str) -> Result<(), String> {
        // with Ctrl or Alt still down from the hotkey, letters would be shortcuts
        let t = Instant::now();
        while modifiers_down() && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(15));
        }
        self.0.text(text).map_err(|e| format!("Couldn't type the text: {e}"))
    }
}

#[cfg(windows)]
fn modifiers_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT};
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        .any(|&k| unsafe { GetAsyncKeyState(k as i32) } < 0)
}
#[cfg(not(windows))]
fn modifiers_down() -> bool {
    false
}

/// A short tone: high = listening, low = stopped. Returns when it has played, so the microphone doesn't hear it.
pub fn beep(high: bool) {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::Beep(if high { 880 } else { 440 }, 90);
    }
    #[cfg(not(windows))]
    let _ = high;
}
