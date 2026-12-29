# Third-party notices

Local Transcriber is GPL-3.0-or-later (see `LICENSE`); its code up to v1.2.0 was released under MIT (see `LICENSE-MIT`). The Windows installer also ships or uses:

| Component | License | Notes |
|---|---|---|
| [FFmpeg](https://ffmpeg.org) (essentials build by [gyan.dev](https://www.gyan.dev/ffmpeg/builds/)) | GPL-3.0 | Shipped as a separate program (`ffmpeg.exe`) next to the app and run as a subprocess to extract audio. Source: https://ffmpeg.org/download.html |
| [tinyasr](https://github.com/dkaraush/tinyasr) (library and models) | GPL-3.0-or-later, with an app-store exception | Source in `vendor/tinyasr`, statically linked. Models are not bundled; the app downloads them on request. Trained mainly on [YODAS v3](https://huggingface.co/datasets/espnet/yodas3) (CC BY 3.0). |
| [Silero VAD](https://github.com/snakers4/silero-vad) | MIT | Finds speech for TinyASR; downloaded with its models. |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) / ggml | MIT | Statically linked through [whisper-rs](https://codeberg.org/tazz4843/whisper-rs) (Unlicense). |
| [OpenAI Whisper models](https://github.com/openai/whisper) (ggml conversions from [huggingface.co/ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp)) | MIT | Not bundled; downloaded by the user from inside the app. |
| [Tauri](https://tauri.app) | MIT / Apache-2.0 | App framework. Uses the system Microsoft Edge WebView2 runtime. |
| [cpal](https://github.com/RustAudio/cpal), [enigo](https://github.com/enigo-rs/enigo) | Apache-2.0; MIT | Microphone input; typing dictated text into other apps. |
| Rust crates (serde, reqwest, tokio, futures, …) | MIT / Apache-2.0 | See `src-tauri/Cargo.lock`. |
