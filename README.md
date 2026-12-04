# Local Transcriber

**Offline video & audio transcription for Windows.** Whisper runs on your own GPU, so nothing is uploaded anywhere.

Built with Rust + [Tauri 2](https://tauri.app) (uses Windows' built-in WebView2, not Electron), [whisper.cpp](https://github.com/ggml-org/whisper.cpp) accelerated with **Vulkan**, and a bundled ffmpeg.

## Features

- Drag & drop videos/audio (MP4, MKV, MOV, WEBM, AVI, MP3, WAV, M4A, FLAC, …) or browse; batch queue
- Live transcript while it runs, progress bar, cancel
- Export **TXT, SRT, VTT, JSON** next to each file or to a folder you choose
- 99 languages with auto-detect, plus *translate → English*
- In-app model downloader (Tiny → Large v3); models are downloaded once and work offline after that
- GPU (Vulkan: NVIDIA / AMD / Intel) or CPU

Speed on an RTX 2060 with *Large v3 Turbo (compact)*: about **16× real-time** (3 min of audio in about 12 s).

## Install

1. Download the `.msi` from [Releases](../../releases/latest) and run it.
2. Open **Local Transcriber** and pick a model. Click **Download** once (recommended: *Large v3 Turbo (compact)*, 547 MB).
3. Drop in files, choose formats, then **Start transcribing**.

Models are stored in `%APPDATA%\diy.digitalproducts.transcriber\models`.

## Build from source

Requirements: Rust (stable, MSVC), Node 18+, Visual Studio 2022 Build Tools (C++), CMake, **LLVM 18** at `C:\LLVM18`, the Vulkan SDK, and an `ffmpeg.exe` copied to `src-tauri/binaries/ffmpeg-x86_64-pc-windows-msvc.exe`.

```powershell
winget install Kitware.CMake KhronosGroup.VulkanSDK Gyan.FFmpeg.Essentials
winget install LLVM.LLVM --version 18.1.8 --location C:\LLVM18
. .\build-env.ps1
npm install
npx tauri dev      # run in development
npx tauri build    # MSI -> C:\lt-build\target\release\bundle\msi
```

### Build notes

- Build output goes to `C:\lt-build` (set in `src-tauri/.cargo/config.toml`), because whisper.cpp's Vulkan shader step breaks on paths containing spaces.
- whisper-rs uses bindgen 0.71, which mis-generates bindings with LLVM 23, so `build-env.ps1` points it at LLVM 18.
- whisper-rs 0.15.1's `set_abort_callback_safe` reads its closure as the wrong type and always aborts, so `engine.rs` wires the raw abort callback to an `AtomicBool`.
- Only the MSI bundle is enabled. Windows Defender flags Tauri's `nsis_tauri_utils` plugin, which the NSIS (.exe) installer needs.
- Debug builds include a headless self-test: `$env:LT_SELFTEST="C:\path\video.mp4"`, then run the debug exe.

## Project layout

```
ui/                 frontend (plain HTML/CSS/JS)
src-tauri/src/
  lib.rs            Tauri commands & app state
  engine.rs         ffmpeg decode -> whisper -> TXT/SRT/VTT/JSON
  models.rs         model catalogue + downloader
```

## Roadmap

- CLI (`local-transcriber transcribe video.mp4`)
- MCP server so AI agents can transcribe files
- Markdown library: organize transcripts into folders and read them as Markdown

## License

MIT. See [LICENSE](LICENSE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) (FFmpeg in the installer is GPL-3.0).
