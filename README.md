# Local Transcriber

**Offline video & audio transcription for Windows.** Whisper runs on your own GPU, so nothing is uploaded anywhere.

Built with Rust + [Tauri 2](https://tauri.app) (uses Windows' built-in WebView2, not Electron), [whisper.cpp](https://github.com/ggml-org/whisper.cpp) accelerated with **Vulkan**, and a bundled ffmpeg.

## Features

- Drag & drop videos/audio (MP4, MKV, MOV, WEBM, AVI, MP3, WAV, M4A, FLAC, …), pick several files at once, or **add whole folders** (subfolders included, natural order: *Lesson 2* before *Lesson 10*); batch queue with "file 3 of 12" progress
- Live transcript while it runs, progress bar, cancel
- Export **TXT, SRT, VTT, JSON, Markdown** next to each file or to a folder you choose
- **Markdown Library**: every transcript can be filed as a `.md` note; organise notes into folders, search everything, and read or edit them as rendered Markdown
- **`lt` command line** and **MCP server** so scripts and AI agents (Claude, Cursor, …) can transcribe and search your library too
- 99 languages with auto-detect, plus *translate → English*
- In-app model downloader (Tiny → Large v3); models are downloaded once and work offline after that
- GPU (Vulkan: NVIDIA / AMD / Intel) or CPU

Speed on an RTX 2060 with *Large v3 Turbo (compact)*: about **16× real-time** (3 min of audio in about 12 s).

## Install

1. Download the `.msi` from [Releases](../../releases/latest) and run it.
2. Open **Local Transcriber** and pick a model. Click **Download** once (recommended: *Large v3 Turbo (compact)*, 547 MB).
3. Drop in files or folders (or use **Browse files** / **Add folder**), choose formats, then **Start transcribing**.

When you add a folder and choose a **Save to** folder or a Library folder, its subfolder structure is kept (`Course\Week 1\Lesson 2.srt`).

Models are stored in `%APPDATA%\diy.digitalproducts.transcriber\models` and shared by the app, the CLI and the MCP server.

## Markdown Library

Turn on **Save to Library** (on by default) and pick a folder. Each transcript is saved as a Markdown note with a front-matter header (source, language, duration, model) and timestamped paragraphs. The **Library** tab gives you:

- a folder tree with note counts, plus **+ Folder**, **Rename**, **Move** and **Delete** (to the Recycle Bin)
- full-text search across all notes with highlighted snippets (`Ctrl+F`)
- a rendered Markdown viewer with metadata chips and **▶ Open source media**
- an editor (`Ctrl+S` to save, `Esc` to cancel)

The library is a plain folder (default `Documents\Local Transcriber`, change it with **Change**), so it also works with Obsidian, VS Code or any Markdown app.

## Command line (`lt`)

The installer puts `lt.exe` on your PATH (open a new terminal after installing).

```powershell
lt transcribe interview.mp4                 # writes interview.txt + interview.srt next to it
lt transcribe a.mp4 b.mkv -f srt,vtt,md -o subs
lt transcribe D:\Lectures -f srt -o subs        # whole folder + subfolders (structure mirrored into subs)
lt transcribe "D:\Lectures\Week 1\*.mp4"      # wildcards work in PowerShell too; --no-recurse to skip subfolders
lt transcribe talk.mp4 -l hi --translate     # Hindi speech -> English text
lt transcribe clip.mp4 --print --no-files    # transcript to stdout only
lt transcribe clip.mp4 --json --no-files -q  # machine-readable result for scripts/agents
lt transcribe call.mp4 --library Clients/Acme   # also file a Markdown note in the Library
lt library list
lt library search "pricing"
lt library read "Clients/Acme/call.md"
lt library path                              # or: lt library set-path D:\Notes\Transcripts
lt models list
lt models download turbo                     # turbo = large-v3-turbo-q5_0 (recommended)
lt doctor                                    # check ffmpeg, GPU, models
```

Formats: `txt`, `srt`, `vtt`, `json`, `md`. Progress goes to stderr; stdout stays clean. Exit codes: `0` ok, `1` error, `130` cancelled (Ctrl+C).

## MCP server (for AI agents)

`lt mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io) server over stdio. Tools:

| Tool | What it does |
|---|---|
| `transcribe` | `path` (absolute) plus optional `model`, `language`, `translate`, `formats`, `out_dir`, `include_segments`, `use_gpu`, `save_to_library`, `library_folder`. Returns text, language, duration and written files. Sends progress notifications and supports cancellation. |
| `library_list` | Notes in the Markdown Library (optionally one `folder`) plus the folder list |
| `library_search` | Full-text search with snippets |
| `library_read` | One note's Markdown and metadata |
| `list_models` | Catalogue, and which models are downloaded |
| `download_model` | Fetch a model once (`"turbo"` recommended), with progress |
| `system_info` | ffmpeg, GPU backend, threads, models folder |

**Claude Code**

```powershell
claude mcp add local-transcriber -- lt mcp
```

**Claude Desktop / Cursor / other clients** (`claude_desktop_config.json`, `.cursor/mcp.json`, …):

```json
{
  "mcpServers": {
    "local-transcriber": {
      "command": "C:\\Program Files\\Local Transcriber\\lt.exe",
      "args": ["mcp"]
    }
  }
}
```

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

- Build output goes to `C:\lt-build` (set in `.cargo/config.toml`), because whisper.cpp's Vulkan shader step breaks on paths containing spaces.
- whisper-rs uses bindgen 0.71, which mis-generates bindings with LLVM 23, so `build-env.ps1` points it at LLVM 18.
- whisper-rs 0.15.1's `set_abort_callback_safe` reads its closure as the wrong type and always aborts, so `engine.rs` wires the raw abort callback to an `AtomicBool`.
- Only the MSI bundle is enabled. Windows Defender flags Tauri's `nsis_tauri_utils` plugin, which the NSIS (.exe) installer needs.
- `npx tauri build` first builds `lt.exe` (via `scripts/build-cli.ps1`) and bundles it next to the app with ffmpeg.
- Quick engine test without the GUI: `cargo run -p lt-cli -- transcribe C:\path\video.mp4`.

## Project layout

```
crates/lt-core/     engine shared by everything
  engine.rs         ffmpeg decode -> whisper.cpp (Vulkan) with progress/segment events
  models.rs         model catalogue, aliases, downloader
  output.rs         TXT / SRT / VTT / JSON / MD writers
  media.rs          folder/wildcard expansion, natural sort
  library.rs        Markdown library: tree, search, read/write, move, rename, trash (path-safe)
  config.rs         shared settings (library location)
crates/lt-cli/      `lt` binary
  main.rs           CLI (clap)
  mcp.rs            MCP stdio server (rmcp)
src-tauri/          desktop app (Tauri commands -> lt-core)
ui/                 desktop frontend (plain HTML/CSS/JS; library.js = Library tab)
scripts/build-cli.ps1   builds lt.exe as a Tauri sidecar (runs automatically)
src-tauri/wix/path.wxs  adds the install folder to PATH
```

## Roadmap

- [x] Desktop app (v1.0)
- [x] CLI + MCP server (v1.1)
- [x] Markdown Library: folders, search, viewer and editor (v1.1)
- [x] Folder & batch import (v1.2)

## License

MIT. See [LICENSE](LICENSE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) (FFmpeg in the installer is GPL-3.0).
