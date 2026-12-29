//! Live dictation: microphone audio in, sentences out, with the language found again after every pause.

use std::path::Path;
use std::sync::mpsc::Receiver;

use tinyasr::{Options, Session, Word};

use crate::tiny::Tiny;
use crate::{tiny_models as files, Result};

const RATE: usize = 16_000;
/// Speech wanted before the language is decided: this much if it's clear, else up to LONG.
const SHORT: usize = RATE;
const LONG: usize = 2 * RATE;
const CLEAR_P: f32 = 0.8;
/// Below this, after a short remark, the language before it is kept.
const KEEP_P: f32 = 0.6;
/// Silence that ends a remark too short for the above ("haan", "ok").
const PAUSE: usize = RATE * 6 / 10;

#[derive(Debug, Clone, PartialEq)]
pub enum Dictated {
    /// The language of the sentence being spoken.
    Language(String),
    /// What is heard so far of the current sentence; replaces the last one.
    Partial(String),
    /// Final text, to be appended as it is (it brings its own space).
    Final(String),
}

impl Tiny {
    /// Dictate from 16 kHz mono `audio` until its sender is gone; then the rest is written and this returns.
    pub fn dictate(&self, models_dir: &Path, enabled: &[String], audio: Receiver<Vec<f32>>, on: &mut dyn FnMut(Dictated)) -> Result<()> {
        let dir = files::dir(models_dir);
        let have: Vec<&str> = enabled
            .iter()
            .map(String::as_str)
            .filter(|l| files::model_file(l).is_some_and(|f| dir.join(f).is_file()))
            .collect();
        if have.is_empty() || !dir.join(files::VAD).is_file() || !dir.join(files::LID).is_file() {
            return Err("Download TinyASR first: dictation uses it.".into());
        }
        let lid = self.lid(&dir)?;
        let mut lang = have[0].to_string();
        let mut shown = String::new(); // the language last reported
        let mut pending: Vec<f32> = Vec::new(); // heard, not given to a session yet
        let mut open = true;

        while open {
            // 1. Wait for enough speech to tell the language.
            let ready = loop {
                let Some(more) = next(&audio) else {
                    open = false;
                    break !lid.speech_ranges(&pending).unwrap_or_default().is_empty();
                };
                pending.extend(more);
                let ranges = lid.speech_ranges(&pending).unwrap_or_default();
                let Some(&(_, end)) = ranges.last() else {
                    let old = pending.len().saturating_sub(RATE); // silence: keep the last second, a word may be starting
                    pending.drain(..old);
                    continue;
                };
                let speech: usize = ranges.iter().map(|(s, e)| e - s).sum();
                if have.len() == 1 || speech >= LONG || pending.len() - end >= PAUSE {
                    break true;
                }
                if speech >= SHORT && lid.detect(&pending, &have).is_some_and(|(_, p)| p >= CLEAR_P) {
                    break true;
                }
            };
            if !ready {
                break;
            }
            if have.len() > 1 {
                if let Some((l, p)) = lid.detect(&pending, &have) {
                    if p >= KEEP_P || shown.is_empty() {
                        lang = l;
                    }
                }
            }
            if lang != shown {
                on(Dictated::Language(lang.clone()));
                shown = lang.clone();
            }

            // 2. Recognize until the speaker pauses at the end of a sentence.
            let model = self.model(&dir, &lang)?;
            let mut s = Session::new(&model, &lang, Options::default())?;
            let mut fed = 0usize;
            let mut last_word = 0.0f32;
            let mut tail: Vec<f32> = Vec::new(); // the last seconds, for the next session
            let mut chunk = std::mem::take(&mut pending);
            // After a pause, new speech is held back until its language is known, so a sentence
            // broken off in one language can't swallow the next one in another.
            let mut recent: Vec<f32> = Vec::new();
            let mut hold = false;
            let mut switched = false;
            loop {
                fed += chunk.len();
                tail.extend_from_slice(&chunk);
                let old = tail.len().saturating_sub(8 * RATE); // more than is ever held back
                tail.drain(..old);
                let mut wrote = false;
                let mut empty = false;
                for e in s.push(&chunk) {
                    match e {
                        tinyasr::Event::Commit(w) => {
                            last_word = w.last().map_or(last_word, |w| w.end);
                            finish(&w, &lang, false, on);
                            (wrote, empty) = (true, true);
                        }
                        tinyasr::Event::Partial { open, tail } => {
                            empty = open.is_empty() && tail.is_empty();
                            on(Dictated::Partial(text(open.iter().chain(&tail))));
                        }
                        _ => {}
                    }
                }
                let quiet = (fed as f32 / RATE as f32 - last_word).max(0.0);
                if wrote && empty && quiet >= 0.3 && !hold {
                    // Silence after the last word goes on to the next sentence, in case it has begun.
                    let keep = ((quiet - 0.2).max(0.0) * RATE as f32) as usize;
                    pending = tail.split_off(tail.len().saturating_sub(keep));
                    break;
                }
                chunk = Vec::new();
                while chunk.is_empty() {
                    let Some(c) = next(&audio) else {
                        open = false;
                        break;
                    };
                    if have.len() == 1 {
                        chunk = c;
                        continue;
                    }
                    recent.extend_from_slice(&c);
                    let ranges = lid.speech_ranges(&recent).unwrap_or_default();
                    let speech: usize = ranges.iter().map(|(s, e)| e - s).sum();
                    if !hold {
                        chunk = c;
                        let end = ranges.last().map_or(0, |r| r.1);
                        hold = recent.len() - end >= PAUSE;
                        let old = if hold { recent.len() } else { recent.len().saturating_sub(RATE) };
                        recent.drain(..old);
                    } else if speech == 0 {
                        // still quiet: the recognizer needs the silence to end the sentence. The last bit
                        // stays here, as speech is only noticed once it has lasted a moment.
                        let give = recent.len().saturating_sub(RATE * 4 / 10);
                        chunk = recent.drain(..give).collect();
                    } else {
                        let quiet = recent.len() - ranges.last().map_or(0, |r| r.1);
                        if speech < SHORT && quiet < PAUSE {
                            continue;
                        }
                        let other = lid.detect(&recent, &have).filter(|(l, p)| *l != lang && *p >= CLEAR_P);
                        if other.is_some() {
                            switched = true;
                            break;
                        }
                        if speech < LONG && quiet < PAUSE && lid.detect(&recent, &[lang.as_str()]).is_none_or(|(_, p)| p < KEEP_P) {
                            continue;
                        }
                        hold = false;
                        chunk = std::mem::take(&mut recent);
                    }
                }
                if switched || !open {
                    break;
                }
            }
            if switched {
                pending = std::mem::take(&mut recent);
            } else if !open && !recent.is_empty() && hold {
                match lid.detect(&recent, &have) {
                    Some((l, p)) if l != lang && p >= CLEAR_P => {
                        // the last words are in another language: one more round, on what is held
                        pending = recent;
                        open = true;
                        switched = true;
                    }
                    _ => {
                        for e in s.push(&recent) {
                            if let tinyasr::Event::Commit(w) = e {
                                finish(&w, &lang, false, on);
                            }
                        }
                    }
                }
            }
            if switched || !open {
                for e in s.finish() {
                    if let tinyasr::Event::Commit(w) = e {
                        finish(&w, &lang, true, on);
                    }
                }
            }
        }
        on(Dictated::Partial(String::new()));
        Ok(())
    }
}

/// The next audio, with everything else that is waiting, so that falling behind is caught up. None: ended.
fn next(audio: &Receiver<Vec<f32>>) -> Option<Vec<f32>> {
    let mut x = audio.recv().ok()?;
    while x.len() < RATE / 10 {
        match audio.recv() {
            Ok(m) => x.extend(m),
            Err(_) => return Some(x),
        }
    }
    x.extend(audio.try_iter().flatten());
    Some(x)
}

fn finish(words: &[Word], lang: &str, stopped: bool, on: &mut dyn FnMut(Dictated)) {
    let mut t = text(words.iter());
    if stopped && t.ends_with("...") {
        t.truncate(t.len() - 3); // stopping mid-sentence isn't trailing off
    }
    if t.is_empty() {
        return;
    }
    let spaced = !["zh", "yue", "ja", "th", "lo", "km", "my"].contains(&lang.split('-').next().unwrap_or(lang));
    if spaced {
        t.push(' ');
    }
    on(Dictated::Final(t));
}

fn text<'a>(words: impl Iterator<Item = &'a Word>) -> String {
    let mut out = String::new();
    for w in words {
        if !w.join && !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w.text.trim());
    }
    out
}
