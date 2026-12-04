use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{Segment, TranscribeResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Txt,
    Srt,
    Vtt,
    Json,
    Md,
}

impl Format {
    pub const ALL: [Format; 5] = [Format::Txt, Format::Srt, Format::Vtt, Format::Json, Format::Md];

    pub fn ext(self) -> &'static str {
        match self {
            Format::Txt => "txt",
            Format::Srt => "srt",
            Format::Vtt => "vtt",
            Format::Json => "json",
            Format::Md => "md",
        }
    }
}

impl FromStr for Format {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "txt" | "text" => Ok(Format::Txt),
            "srt" => Ok(Format::Srt),
            "vtt" | "webvtt" => Ok(Format::Vtt),
            "json" => Ok(Format::Json),
            "md" | "markdown" => Ok(Format::Md),
            other => Err(format!("unknown format '{other}' (use txt, srt, vtt, json, md)")),
        }
    }
}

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

fn clock(sec: f64) -> String {
    let s = sec.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

pub fn render(fmt: Format, r: &TranscribeResult, translate: bool) -> String {
    let segs: &[Segment] = &r.segments;
    match fmt {
        Format::Txt => r.text() + "\n",
        Format::Srt => segs
            .iter()
            .enumerate()
            .map(|(i, s)| format!("{}\n{} --> {}\n{}\n", i + 1, ts(s.start, ','), ts(s.end, ','), s.text))
            .collect::<Vec<_>>()
            .join("\n"),
        Format::Vtt => {
            let body = segs
                .iter()
                .map(|s| format!("{} --> {}\n{}\n", ts(s.start, '.'), ts(s.end, '.'), s.text))
                .collect::<Vec<_>>()
                .join("\n");
            format!("WEBVTT\n\n{body}")
        }
        Format::Json => serde_json::to_string_pretty(&serde_json::json!({
            "source": r.source,
            "language": r.language,
            "duration": r.duration,
            "model": r.model,
            "task": if translate { "translate" } else { "transcribe" },
            "segments": segs,
        }))
        .unwrap_or_default(),
        Format::Md => {
            let title = r
                .source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Transcript");
            let mut md = format!(
                "---\ntitle: \"{}\"\nsource: \"{}\"\nlanguage: {}\nduration: {}\nmodel: {}\n---\n\n# {}\n\n",
                title.replace('"', "'"),
                r.source.display().to_string().replace('\\', "/").replace('"', "'"),
                r.language,
                clock(r.duration),
                r.model,
                title
            );
            for s in segs {
                md.push_str(&format!("**[{}]** {}\n\n", clock(s.start), s.text));
            }
            md
        }
    }
}

pub fn write_all(
    r: &TranscribeResult,
    formats: &[Format],
    out_dir: Option<&Path>,
    translate: bool,
) -> Result<Vec<PathBuf>, String> {
    if formats.is_empty() {
        return Ok(vec![]);
    }
    let stem = r.source.file_stem().and_then(|s| s.to_str()).unwrap_or("transcript");
    let dir = match out_dir {
        Some(d) => d.to_path_buf(),
        None => r
            .source
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")),
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for &fmt in formats {
        let p = dir.join(format!("{stem}.{}", fmt.ext()));
        std::fs::write(&p, render(fmt, r, translate))
            .map_err(|e| format!("Couldn't save {}: {e}", p.display()))?;
        out.push(p);
    }
    Ok(out)
}
