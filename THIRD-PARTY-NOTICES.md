# Third-party notices

Local Transcriber's own code is MIT-licensed (see `LICENSE`). The Windows installer also ships or uses:

| Component | License | Notes |
|---|---|---|
| [FFmpeg](https://ffmpeg.org) (essentials build by [gyan.dev](https://www.gyan.dev/ffmpeg/builds/)) | GPL-3.0 | Shipped as a separate program (`ffmpeg.exe`) next to the app and run as a subprocess to extract audio. Source: https://ffmpeg.org/download.html |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) / ggml | MIT | Statically linked through [whisper-rs](https://codeberg.org/tazz4843/whisper-rs) (Unlicense). |
| [OpenAI Whisper models](https://github.com/openai/whisper) (ggml conversions from [huggingface.co/ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp)) | MIT | Not bundled; downloaded by the user from inside the app. |
| [Tauri](https://tauri.app) | MIT / Apache-2.0 | App framework. Uses the system Microsoft Edge WebView2 runtime. |
| Rust crates (serde, reqwest, tokio, futures, …) | MIT / Apache-2.0 | See `src-tauri/Cargo.lock`. |
