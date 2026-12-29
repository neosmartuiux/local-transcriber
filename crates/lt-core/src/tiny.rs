//! The TinyASR engine: small INT4 models on the CPU, with automatic language detection (tinylid).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tinyasr::{lid, Models, Transcription, Word, DEFAULT_BEAM};

use crate::engine::{Event, EventSink};
use crate::{tiny_models as files, Error, Result, Segment};

const RATE: usize = 16_000;
/// Longest subtitle line, in seconds and characters.
const MAX_SECS: f64 = 6.0;
const MAX_CHARS: usize = 84;
/// A silence this long starts a new line.
const GAP_SECS: f64 = 1.2;
/// Language is checked on stretches of about this much audio.
const BLOCK_SECS: usize = 8;
/// A stretch leaves the recording's main language only with this much certainty and speech.
const SWITCH_P: f32 = 0.8;
const SWITCH_SECS: f32 = 1.5;

/// Keeps the models in use and the language detector in memory between jobs.
#[derive(Default)]
pub struct Tiny {
    models: Mutex<Vec<(PathBuf, Arc<Models>)>>,
    lid: Mutex<Option<Arc<lid::Model>>>,
}

/// TinyASR waits for its slowest thread, so more than the fast cores makes it slower.
fn threads() -> usize {
    (crate::thread_count() / 2).clamp(1, 6)
}

impl Tiny {
    pub(crate) fn model(&self, dir: &Path, lang: &str) -> Result<Arc<Models>> {
        let file = files::model_file(lang).ok_or_else(|| format!("TinyASR doesn't support '{lang}'"))?;
        let path = dir.join(file);
        if !path.is_file() {
            return Err(format!(
                "The TinyASR model for '{lang}' isn't downloaded. Turn the language on in Settings and press Download, or run: lt models download tinyasr --languages {lang}"
            )
            .into());
        }
        let mut cache = self.models.lock().map_err(|_| "model lock poisoned")?;
        if let Some(i) = cache.iter().position(|(p, _)| *p == path) {
            let hit = cache.remove(i);
            let m = hit.1.clone();
            cache.push(hit);
            return Ok(m);
        }
        let mut m = Models::load_file(&path, dir.join(files::VAD)).map_err(|e| format!("Couldn't load model: {e}"))?;
        m.set_threads(threads());
        let m = Arc::new(m);
        cache.push((path, m.clone()));
        if cache.len() > 3 {
            cache.remove(0); // ~45 MB each: keep the last few, for recordings that switch language
        }
        Ok(m)
    }

    pub(crate) fn lid(&self, dir: &Path) -> Result<Arc<lid::Model>> {
        let mut guard = self.lid.lock().map_err(|_| "model lock poisoned")?;
        if let Some(l) = guard.as_ref() {
            return Ok(l.clone());
        }
        let load = || -> std::result::Result<lid::Model, String> {
            let mut l = lid::Model::from_file(dir.join(files::LID))?;
            l.set_vad(&std::fs::read(dir.join(files::VAD)).map_err(|e| e.to_string())?)?;
            l.set_threads(threads());
            Ok(l)
        };
        let l = Arc::new(load().map_err(|e| format!("Couldn't load the language detector: {e}"))?);
        *guard = Some(l.clone());
        Ok(l)
    }

    /// Which of `candidates` is spoken where: stretches that cover all the audio, and the main language.
    /// None: no speech heard.
    fn detect(&self, dir: &Path, audio: &[f32], candidates: &[&str], cancel: &AtomicBool) -> Result<Option<(String, Vec<Run>)>> {
        let lid = self.lid(dir)?;
        let mut heard = Vec::new();
        for b in blocks(&lid.speech_ranges(audio).unwrap_or_default()) {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::Cancelled);
            }
            if let Some((lang, p)) = lid.detect(&audio[b.start..b.end], candidates) {
                heard.push(Heard { start: b.start, end: b.end, speech: b.speech as f32 / RATE as f32, lang, p });
            }
        }
        Ok(runs(heard, audio.len()))
    }

    /// Transcribe 16 kHz mono audio. `lang`: a code, or "auto" to choose among `enabled`.
    pub fn transcribe(
        &self,
        models_dir: &Path,
        audio: &[f32],
        lang: &str,
        enabled: &[String],
        cancel: &AtomicBool,
        events: &EventSink,
    ) -> Result<(String, Vec<Segment>)> {
        let dir = files::dir(models_dir);
        if !dir.join(files::VAD).is_file() || !dir.join(files::LID).is_file() {
            return Err("Model 'tinyasr' isn't downloaded. Run: lt models download tinyasr".into());
        }
        let whole = |lang: &str| (lang.to_string(), vec![Run { range: 0..audio.len(), lang: lang.to_string() }]);
        let (main, parts) = if lang.is_empty() || lang.eq_ignore_ascii_case("auto") {
            let have: Vec<&str> = enabled
                .iter()
                .map(String::as_str)
                .filter(|l| files::model_file(l).is_some_and(|f| dir.join(f).is_file()))
                .collect();
            match have.as_slice() {
                [] => return Err("None of the languages turned on for TinyASR are downloaded. Run: lt models download tinyasr".into()),
                [only] => whole(only),
                [first, ..] => {
                    events(Event::Progress { percent: 4.0, stage: "Detecting language…".into() });
                    self.detect(&dir, audio, &have, cancel)?.unwrap_or_else(|| whole(first))
                }
            }
        } else {
            whole(files::language_code(lang).ok_or_else(|| format!("TinyASR doesn't support '{lang}'. Use a Whisper model for it."))?)
        };

        let total = audio.len().max(1) as f64;
        let mut segments = Vec::new();
        events(Event::Progress { percent: 5.0, stage: "Transcribing…".into() });
        for part in parts {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::Cancelled);
            }
            let model = self.model(&dir, &part.lang)?;
            let offset = part.range.start as f64 / RATE as f64;
            let len = part.range.len() as f64 / RATE as f64;
            let mut job = Transcription::new(&model, &part.lang, DEFAULT_BEAM)?;
            job.push(&audio[part.range.clone()]);
            job.finish();
            // Each step decodes one sentence-sized piece (20 s at most), so cancelling is quick.
            while let Some(words) = job.next() {
                if cancel.load(Ordering::SeqCst) {
                    return Err(Error::Cancelled);
                }
                for mut s in lines(&words) {
                    s.start += offset;
                    s.end += offset;
                    events(Event::Segment(s.clone()));
                    segments.push(s);
                }
                let done = ((offset + (job.position() as f64).min(len)) * RATE as f64 / total).clamp(0.0, 1.0);
                events(Event::Progress {
                    percent: (5.0 + done * 94.0).min(99.0),
                    stage: format!("Transcribing… {:.0}%", done * 100.0),
                });
            }
        }
        Ok((main, segments))
    }
}

/// Audio (in samples) to recognize in one language.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    range: std::ops::Range<usize>,
    lang: String,
}

struct Heard {
    start: usize,
    end: usize,
    /// Seconds of speech in it.
    speech: f32,
    lang: String,
    p: f32,
}

struct Block {
    start: usize,
    end: usize,
    speech: usize,
}

/// Group stretches of speech into blocks long enough to tell the language, cut only at pauses.
fn blocks(speech: &[(usize, usize)]) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    for &(s, e) in speech {
        match out.last_mut() {
            // a clear pause may be a change of speaker, so it ends a block that has enough to go on
            Some(b) if e - b.start <= BLOCK_SECS * RATE && !(s - b.end > RATE / 2 && b.speech >= 2 * RATE) => {
                b.end = e;
                b.speech += e - s;
            }
            _ => out.push(Block { start: s, end: e, speech: e - s }),
        }
    }
    out
}

/// The main language, and the audio cut (in the middle of pauses) where another one is clearly spoken.
fn runs(heard: Vec<Heard>, len: usize) -> Option<(String, Vec<Run>)> {
    let mut votes: Vec<(&str, f32)> = Vec::new();
    for h in &heard {
        match votes.iter_mut().find(|v| v.0 == h.lang) {
            Some(v) => v.1 += h.p * h.speech,
            None => votes.push((&h.lang, h.p * h.speech)),
        }
    }
    let main = votes.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?.0.to_string();
    let mut out: Vec<Run> = Vec::new();
    let mut last_end = 0;
    for h in &heard {
        let lang = if h.p >= SWITCH_P && h.speech >= SWITCH_SECS { &h.lang } else { &main };
        if out.last().map(|r| &r.lang) != Some(lang) {
            let cut = if out.is_empty() { 0 } else { (last_end + h.start) / 2 };
            if let Some(r) = out.last_mut() {
                r.range.end = cut;
            }
            out.push(Run { range: cut..len, lang: lang.clone() });
        }
        last_end = h.end;
    }
    Some((main, out))
}

fn ends_sentence(w: &str) -> bool {
    w.trim_end_matches(['"', '\'', '”', '’', '»', ')', '」']).ends_with(['.', '?', '!', '…', '।', '॥', '۔', '؟', '。', '？', '！', '።', '။', '។'])
}

/// Subtitle-sized lines: split at sentence ends and silences, then long ones into even parts.
fn lines(words: &[Word]) -> Vec<Segment> {
    let words: Vec<&Word> = words.iter().filter(|w| !w.text.trim().is_empty()).collect();
    let mut out = Vec::new();
    let mut from = 0;
    for i in 0..words.len() {
        let last = i + 1 == words.len();
        if last || ends_sentence(words[i].text.trim()) || (words[i + 1].start - words[i].end) as f64 >= GAP_SECS {
            split(&words[from..=i], &mut out);
            from = i + 1;
        }
    }
    out
}

fn join(words: &[&Word]) -> Segment {
    let mut text = String::new();
    for w in words {
        if !w.join && !text.is_empty() {
            text.push(' ');
        }
        text.push_str(w.text.trim());
    }
    Segment { start: words[0].start as f64, end: words[words.len() - 1].end as f64, text }
}

/// Halve until it fits, at the pause or comma closest to the middle, so no line is left with a lone word.
fn split(words: &[&Word], out: &mut Vec<Segment>) {
    let s = join(words);
    if words.len() < 2 || (s.end - s.start <= MAX_SECS && s.text.chars().count() <= MAX_CHARS) {
        out.push(s);
        return;
    }
    let mid = (s.start + s.end) / 2.0;
    let half = ((s.end - s.start) / 2.0).max(0.1);
    let cost = |i: usize| {
        let (a, b) = (words[i - 1], words[i]);
        let off = ((a.end + b.start) as f64 / 2.0 - mid).abs() / half;
        let comma = a.text.trim_end().ends_with([',', '،', '、', '，', ';', ':']);
        off - if comma { 0.3 } else { 0.0 } - ((b.start - a.end) as f64).clamp(0.0, 0.5)
    };
    let cut = (1..words.len()).min_by(|&a, &b| cost(a).total_cmp(&cost(b))).unwrap_or(1);
    split(&words[..cut], out);
    split(&words[cut..], out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, start: f32, end: f32) -> Word {
        Word { text: text.into(), start, end, join: false }
    }

    #[test]
    fn splits_lines() {
        let l = lines(&[w("नमस्ते", 0.0, 0.4), w("दोस्तों।", 0.4, 0.9), w("file", 1.0, 1.2), w("है", 1.2, 1.4), w("ok", 3.0, 3.2)]);
        let t: Vec<_> = l.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(t, ["नमस्ते दोस्तों।", "file है", "ok"]);
        assert_eq!((l[1].start * 10.0).round(), 10.0);

        let many: Vec<_> = (0..60).map(|i| w("word", i as f32 * 0.3, i as f32 * 0.3 + 0.25)).collect();
        assert!(lines(&many).iter().all(|s| s.end - s.start <= MAX_SECS && s.text.chars().count() <= MAX_CHARS));
    }

    #[test]
    fn joined_characters_have_no_spaces() {
        let mut b = w("好", 0.2, 0.4);
        b.join = true;
        assert_eq!(lines(&[w("你", 0.0, 0.2), b])[0].text, "你好");
    }

    fn h(start: usize, end: usize, lang: &str, p: f32) -> Heard {
        Heard { start: start * RATE, end: end * RATE, speech: (end - start) as f32, lang: lang.into(), p }
    }

    #[test]
    fn switches_only_when_sure() {
        let (main, r) = runs(vec![h(1, 9, "en", 0.95), h(11, 19, "hi", 0.9), h(20, 28, "en", 0.6), h(29, 37, "hi", 0.9)], 40 * RATE).unwrap();
        assert_eq!(main, "hi");
        assert_eq!(r, [Run { range: 0..10 * RATE, lang: "en".into() }, Run { range: 10 * RATE..40 * RATE, lang: "hi".into() }]);
        assert!(runs(vec![], RATE).is_none());
    }

    #[test]
    fn blocks_cut_at_pauses() {
        let b = blocks(&[(0, 3 * RATE), (4 * RATE, 5 * RATE), (5 * RATE + 100, 7 * RATE), (30 * RATE, 50 * RATE)]);
        assert_eq!(b.iter().map(|b| (b.start, b.end)).collect::<Vec<_>>(), [(0, 3 * RATE), (4 * RATE, 7 * RATE), (30 * RATE, 50 * RATE)]);
    }
}
