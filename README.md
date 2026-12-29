# Local Transcriber

**Turn videos, audio and your own voice into text on your Windows PC.** Free, offline, and private: your files are never uploaded.

Drop in a file, press **Start transcribing**, and get text, subtitles or notes. It detects the language for you, works in English, Hindi and 70+ other languages, and doesn't need a graphics card.

## Get started in 3 steps

1. **Install.** Download the `.msi` from [Releases](../../releases/latest) and run it.
2. **Download a model (once).** Open the app, keep **TinyASR** selected, and press **Download**. English and Hindi together are about 71 MB. After this, no internet is needed.
3. **Transcribe.** Drag in your videos, audio files or a whole folder, then press **Start transcribing**. The text appears as it works.

Your transcript is saved next to the original file, and as a note in the app's **Library** tab.

## What you can do with it

| You want to… | Do this |
|---|---|
| Add subtitles to a video | Tick **SRT** (or **VTT** for the web) under *Output formats* |
| Get plain text from a meeting or lecture | Tick **TXT** |
| Do a whole course at once | **Add folder**. Subfolders are included and kept in order |
| Write by speaking | Use the **Dictate** tab, or the hotkey in any app |
| Search everything you've transcribed | Open the **Library** tab and type in the search box |
| Turn Hindi speech into English text | Choose a **Whisper** model and **Translate → English** |
| Let an AI assistant transcribe for you | See [MCP server](#mcp-server-for-ai-agents) |

It reads MP4, MKV, MOV, WEBM, AVI, MP3, WAV, M4A, FLAC and more, and writes TXT, SRT, VTT, JSON and Markdown.

## Dictation: speak instead of typing

Open the **Dictate** tab, press **Start recording** and talk. Each sentence appears when you pause, and you can correct it, copy it or save it to the Library.

**To dictate into any other app** (Word, WhatsApp, your browser): click where the text should go, press **Ctrl + Alt + Space**, and speak. Press it again to stop. A high beep means it's listening, a low one means it has stopped. The app has to be open, and you can change the keys in the Dictate tab.

- It notices the language by itself, and checks again after each pause. To switch language, pause for a moment first.
- Mixed Hindi and English in one sentence is written by the Hindi model.
- Dictation always uses TinyASR and never leaves your PC.
- It can't type into apps that run as administrator, unless Local Transcriber does too.

## Which model should I pick?

| | **TinyASR** (recommended) | **Whisper** |
|---|---|---|
| Download | About 30–40 MB per language group | 75 MB to 3 GB (recommended: 547 MB) |
| Needs a graphics card | No | Works without one, but much slower |
| Languages | 70+ | 99 |
| Translate to English | No | Yes |

You can keep both. If you choose **Translate** while TinyASR is selected, the app uses your Whisper model for that job.

## Languages

With **Auto-detect**, you never pick a language per file. Open **Languages to detect** under the model and turn on the ones you use (English and Hindi to begin with), then press **Download** if the button appears.

- **Turn on only what you need.** Similar languages, such as Hindi and Urdu, can be confused when both are on.
- **Files that switch language** are handled: a clear stretch of English inside a Hindi recording is transcribed as English.
- **Hindi mixed with English words** (Hinglish) goes to the Hindi model, which can write common English words in English letters.
- **Hindi (Devanagari only)** is a separate choice meant for writing everything in Hindi script.

## Good to know

- **Accuracy varies.** Clear speech works best. Check names, numbers and anything important.
- **TinyASR's published error rates** are about 8% of words for English and 10% for Hindi on the FLEURS benchmark ([full results](https://dkaraush.github.io/tinyasr/benchmark.html)).
- **Where models are kept:** `%APPDATA%\diy.digitalproducts.transcriber\models`, shared by the app, the command line and the MCP server.
- **When it goes online:** only to download a model you ask for.

## The Library

Turn on **Save to Library** (on by default) and pick a folder. Each transcript becomes a Markdown note with its source, language, duration and timestamps. In the **Library** tab you can:

- organise notes into folders, rename, move and delete them (deleted notes go to the Recycle Bin)
- search every note (`Ctrl+F`)
- read, edit (`Ctrl+S` to save, `Esc` to cancel) and jump back to the original video with **▶ Open source media**

The Library is an ordinary folder (`Documents\Local Transcriber`, or wherever you choose), so Obsidian, VS Code and other Markdown apps can open it too.

## Command line (`lt`)

The installer puts `lt.exe` on your PATH (open a new terminal after installing).

```powershell
lt transcribe interview.mp4                  # writes interview.txt + interview.srt next to it
lt transcribe D:\Lectures -f srt -o subs    # whole folder, same subfolder structure
lt transcribe a.mp4 b.mkv -f srt,vtt,md      # several files and formats
lt transcribe "D:\Lectures\Week 1\*.mp4"   # wildcards; --no-recurse to skip subfolders
lt transcribe talk.mp4 -l hi                 # force a language instead of detecting it
lt transcribe talk.mp4 -l hi --translate     # Hindi speech -> English text (Whisper)
lt transcribe clip.mp4 --print --no-files    # transcript to stdout only
lt transcribe clip.mp4 --json --no-files -q  # machine-readable, for scripts and agents
lt transcribe call.mp4 --library Clients/Acme   # also file a note in the Library

lt models download tinyasr --languages en,hi    # TinyASR, and what auto-detect may choose
lt models languages                          # every TinyASR language and its code
lt models download turbo                     # recommended Whisper model
lt models list

lt library search "pricing"
lt library read "Clients/Acme/call.md"
lt library set-path D:\Notes\Transcripts
lt doctor                                    # check ffmpeg, GPU, models
```

Without `-m`, `lt` uses TinyASR if it's downloaded, otherwise your Whisper model. Progress goes to stderr, so stdout stays clean. Exit codes: `0` ok, `1` error, `130` cancelled (Ctrl+C).

## MCP server (for AI agents)

`lt mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io) server over stdio. Tools:

| Tool | What it does |
|---|---|
| `transcribe` | `path` (absolute) plus optional `model`, `language`, `translate`, `formats`, `out_dir`, `include_segments`, `use_gpu`, `save_to_library`, `library_folder`. Returns text, language, duration and written files. Sends progress notifications and supports cancellation. |
| `library_list` | Notes in the Markdown Library (optionally one `folder`) plus the folder list |
| `library_search` | Full-text search with snippets |
| `library_read` | One note's Markdown and metadata |
| `list_models` | Catalogue, and which models are downloaded |
| `download_model` | Fetch a model once (`"tinyasr"` or `"turbo"`), with progress; optional `languages` for TinyASR |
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

## How it works

ffmpeg turns any media file into 16 kHz audio, then one of two engines writes the text: [TinyASR](https://github.com/dkaraush/tinyasr) on the CPU, or [whisper.cpp](https://github.com/ggml-org/whisper.cpp) on the GPU through Vulkan. The app is Rust + [Tauri 2](https://tauri.app) and uses Windows' built-in WebView2.

```
crates/lt-core/     engine shared by everything
  engine.rs         ffmpeg decode -> TinyASR or whisper.cpp, with progress/segment events
  tiny.rs           TinyASR: language detection, switching, subtitle lines
  tiny_models.rs    TinyASR languages and checksummed downloads
  dictate.rs        live dictation: language after each pause, sentences as they finish
  resample.rs       microphone rate -> 16 kHz
  models.rs         model catalogue, aliases, Whisper downloader
  output.rs         TXT / SRT / VTT / JSON / MD writers
  media.rs          folder/wildcard expansion, natural sort
  library.rs        Markdown library: tree, search, read/write, move, rename, trash (path-safe)
  config.rs         shared settings (library location, TinyASR languages)
crates/lt-cli/      `lt` binary: main.rs (CLI), mcp.rs (MCP stdio server)
crates/lt-desktop/  microphone, typing into other apps, beeps
src-tauri/          desktop app (Tauri commands -> lt-core)
ui/                 desktop frontend (plain HTML/CSS/JS; library.js = Library tab, dictate.js = Dictate tab)
vendor/tinyasr/     TinyASR library source (unmodified)
```

## Roadmap

- [x] Desktop app, CLI, MCP server, Markdown Library, folder import (v1.0–1.2)
- [x] TinyASR engine with automatic language detection
- [x] Dictation: a Dictate tab, and a hotkey that types into any app
- [ ] macOS

## License

[GPL-3.0-or-later](LICENSE), because the app includes TinyASR, which is under that license. If you pass the app on, you must offer its source code under the same terms. Code up to v1.2.0 was released under [MIT](LICENSE-MIT). See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for everything else.
