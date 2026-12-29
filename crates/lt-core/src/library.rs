//! Markdown library: a folder of `.md` transcripts that can be organised into sub-folders.
//!
//! All paths given to / returned from this module are *relative to the library root*
//! and use `/` separators. Every path is validated so nothing can escape the root.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::{output, Format, TranscribeResult};

pub struct Library {
    root: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct Node {
    pub name: String,
    /// Relative path ("" for the root).
    pub path: String,
    pub kind: NodeKind,
    /// Note title from front matter (files only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Unix seconds.
    pub modified: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Dir,
    File,
}

#[derive(Debug, Clone, Serialize)]
pub struct Note {
    pub path: String,
    pub title: String,
    /// Front matter key/values.
    pub meta: BTreeMap<String, String>,
    /// Markdown without the front matter.
    pub body: String,
    /// Full file contents.
    pub raw: String,
    pub modified: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub path: String,
    pub title: String,
    pub snippet: String,
    pub matches: usize,
}

fn mtime(p: &Path) -> u64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_md(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
        .unwrap_or(false)
}

/// Characters Windows doesn't allow in file names.
fn valid_name(name: &str) -> Result<String, String> {
    let n = name.trim().trim_end_matches('.').to_string();
    if n.is_empty() {
        return Err("Name can't be empty.".into());
    }
    if n.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()) {
        return Err("Name can't contain < > : \" / \\ | ? *".into());
    }
    if n == "." || n == ".." || n.starts_with('.') {
        return Err("Name can't start with a dot.".into());
    }
    Ok(n)
}

/// Split front matter (`---\nkey: value\n---`) from the body.
pub fn parse_front_matter(raw: &str) -> (BTreeMap<String, String>, &str) {
    let mut meta = BTreeMap::new();
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let Some(rest) = text.strip_prefix("---") else { return (meta, text) };
    let rest = rest.trim_start_matches([' ', '\t']);
    let Some(rest) = rest.strip_prefix('\n').or_else(|| rest.strip_prefix("\r\n")) else {
        return (meta, text);
    };
    // find closing ---
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            let body = &rest[offset + line.len()..];
            return (meta, body.trim_start_matches(['\r', '\n']));
        }
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim().trim_matches('"').to_string();
            meta.insert(k.trim().to_string(), v);
        }
        offset += line.len();
    }
    (BTreeMap::new(), text)
}

/// Replace the `title:` line inside existing front matter. None if there's no front matter title.
pub fn set_front_matter_title(raw: &str, title: &str) -> Option<String> {
    if !raw.trim_start_matches('\u{feff}').starts_with("---") {
        return None;
    }
    let mut out = String::with_capacity(raw.len() + title.len());
    let mut in_fm = false;
    let mut done = false;
    for (i, line) in raw.split_inclusive('\n').enumerate() {
        let t = line.trim_end();
        if i == 0 {
            in_fm = t.trim_start_matches('\u{feff}') == "---";
            out.push_str(line);
            continue;
        }
        if in_fm && !done && t == "---" {
            in_fm = false;
        }
        if in_fm && !done && t.starts_with("title:") {
            let eol = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
            out.push_str(&format!("title: \"{}\"{eol}", title.replace('"', "'")));
            done = true;
            continue;
        }
        out.push_str(line);
    }
    done.then_some(out)
}

/// Render Markdown to HTML. Raw HTML in the source is shown as text (never executed).
pub fn render_html(markdown: &str) -> String {
    use pulldown_cmark::{html, Event, Options, Parser};
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let parser = Parser::new_ext(markdown, opts).map(|ev| match ev {
        Event::Html(s) | Event::InlineHtml(s) => Event::Text(s),
        other => other,
    });
    let mut out = String::new();
    html::push_html(&mut out, parser);
    out
}

impl Library {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn ensure_root(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.root)
            .map_err(|e| format!("Couldn't create library folder {}: {e}", self.root.display()))
    }

    /// Resolve a relative library path to an absolute one, refusing anything outside the root.
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, String> {
        let rel = rel.trim().replace('\\', "/");
        let mut out = self.root.clone();
        for c in Path::new(&rel).components() {
            match c {
                Component::Normal(s) => out.push(s),
                Component::CurDir => {}
                _ => return Err(format!("Invalid library path '{rel}'")),
            }
        }
        // Belt and braces for symlinks/junctions.
        if out.exists() {
            let (Ok(a), Ok(b)) = (out.canonicalize(), self.root.canonicalize()) else {
                return Err(format!("Invalid library path '{rel}'"));
            };
            if !a.starts_with(&b) {
                return Err(format!("'{rel}' is outside the library"));
            }
        }
        Ok(out)
    }

    pub fn relative(&self, abs: &Path) -> String {
        abs.strip_prefix(&self.root)
            .unwrap_or(abs)
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => s.to_str(),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/")
    }

    fn read_title(p: &Path) -> Option<String> {
        use std::io::Read;
        let mut buf = vec![0u8; 2048];
        let n = std::fs::File::open(p).and_then(|mut f| f.read(&mut buf)).ok()?;
        let head = String::from_utf8_lossy(&buf[..n]);
        let (meta, body) = parse_front_matter(&head);
        meta.get("title")
            .cloned()
            .or_else(|| body.lines().find_map(|l| l.strip_prefix("# ").map(|t| t.trim().to_string())))
    }

    fn walk(&self, dir: &Path) -> Vec<Node> {
        let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                dirs.push(Node {
                    path: self.relative(&p),
                    children: self.walk(&p),
                    name,
                    kind: NodeKind::Dir,
                    title: None,
                    modified: mtime(&p),
                });
            } else if is_md(&p) {
                files.push(Node {
                    path: self.relative(&p),
                    title: Self::read_title(&p),
                    name,
                    kind: NodeKind::File,
                    modified: mtime(&p),
                    children: vec![],
                });
            }
        }
        let key = |n: &Node| n.name.to_lowercase();
        dirs.sort_by_key(key);
        files.sort_by_key(key);
        dirs.extend(files);
        dirs
    }

    /// The whole library as a tree (folders first, then notes, alphabetical).
    pub fn tree(&self) -> Result<Node, String> {
        self.ensure_root()?;
        Ok(Node {
            name: self.root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            path: String::new(),
            kind: NodeKind::Dir,
            title: None,
            modified: mtime(&self.root),
            children: self.walk(&self.root),
        })
    }

    /// Every note, flattened (handy for agents).
    pub fn notes(&self) -> Result<Vec<Node>, String> {
        fn flat(n: Node, out: &mut Vec<Node>) {
            for c in n.children {
                match c.kind {
                    NodeKind::File => out.push(c),
                    NodeKind::Dir => flat(c, out),
                }
            }
        }
        let mut out = Vec::new();
        flat(self.tree()?, &mut out);
        Ok(out)
    }

    /// All folder paths ("" = root), for pickers.
    pub fn folders(&self) -> Result<Vec<String>, String> {
        fn collect(n: &Node, out: &mut Vec<String>) {
            if n.kind == NodeKind::Dir {
                out.push(n.path.clone());
                for c in &n.children {
                    collect(c, out);
                }
            }
        }
        let mut out = Vec::new();
        collect(&self.tree()?, &mut out);
        Ok(out)
    }

    pub fn read(&self, rel: &str) -> Result<Note, String> {
        let p = self.resolve(rel)?;
        if !p.is_file() || !is_md(&p) {
            return Err(format!("Note not found: {rel}"));
        }
        let raw = std::fs::read_to_string(&p).map_err(|e| format!("Couldn't read {rel}: {e}"))?;
        let (meta, body) = parse_front_matter(&raw);
        let title = meta
            .get("title")
            .cloned()
            .or_else(|| body.lines().find_map(|l| l.strip_prefix("# ").map(|t| t.trim().to_string())))
            .unwrap_or_else(|| p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        Ok(Note {
            path: self.relative(&p),
            title,
            body: body.to_string(),
            meta,
            modified: mtime(&p),
            raw,
        })
    }

    pub fn write(&self, rel: &str, content: &str) -> Result<(), String> {
        let p = self.resolve(rel)?;
        if !is_md(&p) {
            return Err("Only .md files can be saved in the library.".into());
        }
        std::fs::write(&p, content).map_err(|e| format!("Couldn't save {rel}: {e}"))
    }

    /// Create `parent/name`. Returns the new folder's relative path.
    pub fn mkdir(&self, parent: &str, name: &str) -> Result<String, String> {
        let name = valid_name(name)?;
        let p = self.resolve(parent)?.join(&name);
        if p.exists() {
            return Err(format!("'{name}' already exists."));
        }
        std::fs::create_dir_all(&p).map_err(|e| e.to_string())?;
        Ok(self.relative(&p))
    }

    /// Rename a note or folder in place. Notes keep their `.md` extension.
    pub fn rename(&self, rel: &str, new_name: &str) -> Result<String, String> {
        let from = self.resolve(rel)?;
        if from == self.root {
            return Err("Can't rename the library root.".into());
        }
        if !from.exists() {
            return Err(format!("Not found: {rel}"));
        }
        let mut name = valid_name(new_name)?;
        if from.is_file() && !is_md(Path::new(&name)) {
            name.push_str(".md");
        }
        let to = from.parent().unwrap_or(&self.root).join(&name);
        if to.exists() && to != from {
            return Err(format!("'{name}' already exists here."));
        }
        std::fs::rename(&from, &to).map_err(|e| e.to_string())?;
        // Keep the displayed title in sync with the new file name.
        if to.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&to) {
                let title = name.trim_end_matches(".md").trim_end_matches(".markdown");
                if let Some(updated) = set_front_matter_title(&raw, title) {
                    let _ = std::fs::write(&to, updated);
                }
            }
        }
        Ok(self.relative(&to))
    }

    /// Move a note or folder into `dest_folder` ("" = root).
    pub fn move_to(&self, rel: &str, dest_folder: &str) -> Result<String, String> {
        let from = self.resolve(rel)?;
        if from == self.root || !from.exists() {
            return Err(format!("Can't move '{rel}'"));
        }
        let dest = self.resolve(dest_folder)?;
        if !dest.is_dir() {
            return Err(format!("Folder not found: {dest_folder}"));
        }
        if from.is_dir() && dest.starts_with(&from) {
            return Err("Can't move a folder into itself.".into());
        }
        let name = from.file_name().ok_or("bad path")?;
        let to = dest.join(name);
        if to == from {
            return Ok(self.relative(&to));
        }
        if to.exists() {
            return Err(format!("'{}' already exists in that folder.", name.to_string_lossy()));
        }
        std::fs::rename(&from, &to).map_err(|e| e.to_string())?;
        Ok(self.relative(&to))
    }

    /// Send a note or folder to the Recycle Bin.
    pub fn delete(&self, rel: &str) -> Result<(), String> {
        let p = self.resolve(rel)?;
        if p == self.root {
            return Err("Can't delete the library root.".into());
        }
        if !p.exists() {
            return Err(format!("Not found: {rel}"));
        }
        trash::delete(&p).map_err(|e| format!("Couldn't move to Recycle Bin: {e}"))
    }

    /// Case-insensitive full-text search over file names, titles and contents.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, String> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut hits = Vec::new();
        for n in self.notes()? {
            let Ok(raw) = std::fs::read_to_string(self.resolve(&n.path)?) else { continue };
            let (_, body) = parse_front_matter(&raw);
            let title = n.title.clone().unwrap_or_else(|| n.name.trim_end_matches(".md").to_string());
            let lower = body.to_lowercase();
            let matches = lower.matches(&q).count();
            let name_hit = n.path.to_lowercase().contains(&q) || title.to_lowercase().contains(&q);
            if matches == 0 && !name_hit {
                continue;
            }
            let snippet = match lower.find(&q) {
                Some(li) => {
                    // `li` is a byte index into the lowercased text; map it to the original
                    // via the character count so non-ASCII text (Hindi, accents...) is safe.
                    let ci = lower[..li].chars().count();
                    let i = body.char_indices().nth(ci).map(|(j, _)| j).unwrap_or(body.len());
                    let start = body[..i].char_indices().rev().nth(60).map(|(j, _)| j).unwrap_or(0);
                    let end = body[i..].char_indices().nth(q.chars().count() + 80).map(|(j, _)| i + j).unwrap_or(body.len());
                    let s = body.get(start..end).unwrap_or("").replace(['\n', '\r'], " ");
                    format!("{}{}{}", if start > 0 { "…" } else { "" }, s.trim(), if end < body.len() { "…" } else { "" })
                }
                None => body.chars().take(140).collect::<String>().replace(['\n', '\r'], " "),
            };
            // readable snippet: drop Markdown emphasis/heading marks, collapse whitespace
            let snippet = snippet
                .replace("**", "")
                .replace("__", "")
                .replace("# ", "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            hits.push(SearchHit { path: n.path, title, snippet, matches: matches + name_hit as usize });
        }
        hits.sort_by(|a, b| b.matches.cmp(&a.matches));
        hits.truncate(limit);
        Ok(hits)
    }

    /// Save a transcription result as a Markdown note in `folder` ("" = root).
    /// Picks "name (2).md" etc. if the name is taken. Returns the note's relative path.
    pub fn save_transcript(&self, folder: &str, r: &TranscribeResult, translate: bool) -> Result<String, String> {
        self.ensure_root()?;
        let dir = self.resolve(folder)?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stem = r.source.file_stem().and_then(|s| s.to_str()).unwrap_or("Transcript");
        self.save_new(&dir, stem, &output::render(Format::Md, r, translate))
    }

    /// Save dictated text as a new note.
    pub fn save_text(&self, folder: &str, title: &str, text: &str) -> Result<String, String> {
        self.ensure_root()?;
        let dir = self.resolve(folder)?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let title = title.trim().replace('"', "'").replace(['\n', '\r'], " ");
        let title = if title.is_empty() { "Dictation" } else { &title };
        self.save_new(&dir, title, &format!("---\ntitle: \"{title}\"\nmodel: tinyasr\n---\n\n# {title}\n\n{}\n", text.trim()))
    }

    /// Write `md` under a name that isn't taken yet.
    fn save_new(&self, dir: &Path, stem: &str, md: &str) -> Result<String, String> {
        let stem = valid_name(stem).unwrap_or_else(|_| "Transcript".into());
        let mut p = dir.join(format!("{stem}.md"));
        let mut i = 2;
        while p.exists() {
            p = dir.join(format!("{stem} ({i}).md"));
            i += 1;
        }
        std::fs::write(&p, md).map_err(|e| e.to_string())?;
        Ok(self.relative(&p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> Library {
        let d = std::env::temp_dir().join(format!("lt-lib-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Library::new(d)
    }

    #[test]
    fn refuses_escape() {
        let lib = tmp("t0");
        assert!(lib.resolve("../x.md").is_err());
        assert!(lib.resolve("C:/Windows/x.md").is_err());
        assert!(lib.resolve("a/../../x.md").is_err());
        assert!(lib.resolve("a/b.md").is_ok());
    }

    #[test]
    fn saves_dictation() {
        let lib = tmp("t9");
        let a = lib.save_text("Stories", "मेरी \"कहानी\"", " नमस्ते world ").unwrap();
        let b = lib.save_text("Stories", "मेरी \"कहानी\"", "x").unwrap();
        assert_ne!(a, b);
        let n = lib.read(&a).unwrap();
        assert_eq!(n.title, "मेरी 'कहानी'");
        assert!(n.body.contains("नमस्ते world"));
        assert!(lib.save_text("../out", "t", "x").is_err());
    }

    #[test]
    fn crud_and_search() {
        let lib = tmp("t1");
        let f = lib.mkdir("", "Clients").unwrap();
        lib.write("note.md", "---\ntitle: \"Hello\"\n---\n\n# Hello\n\nThe quick brown fox.").unwrap();
        assert_eq!(lib.read("note.md").unwrap().title, "Hello");
        let moved = lib.move_to("note.md", &f).unwrap();
        assert_eq!(moved, "Clients/note.md");
        let renamed = lib.rename(&moved, "fox").unwrap();
        assert_eq!(renamed, "Clients/fox.md");
        assert_eq!(lib.read(&renamed).unwrap().title, "fox");
        assert!(lib.read(&renamed).unwrap().raw.contains("# Hello")); // body untouched
        let hits = lib.search("BROWN", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("brown"));
        assert!(lib.move_to("Clients", "Clients").is_err());
        assert_eq!(lib.folders().unwrap(), vec!["".to_string(), "Clients".to_string()]);
        let _ = std::fs::remove_dir_all(lib.root());
    }

    #[test]
    fn search_non_ascii() {
        let lib = tmp("t2");
        lib.write("hi.md", "# नमस्ते\n\nयह एक परीक्षण है। Ünïcödé ÄÖÜ text with İstanbul and the word target here.").unwrap();
        let hits = lib.search("target", 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("target"));
        assert_eq!(lib.search("परीक्षण", 5).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(lib.root());
    }

    #[test]
    fn front_matter() {
        let (m, body) = parse_front_matter("---\ntitle: \"A: B\"\nlanguage: en\n---\n\n# A\n");
        assert_eq!(m.get("title").unwrap(), "A: B");
        assert_eq!(m.get("language").unwrap(), "en");
        assert_eq!(body, "# A\n");
    }

    #[test]
    fn html_is_escaped() {
        let h = render_html("hi <script>alert(1)</script>");
        assert!(!h.contains("<script>"));
    }
}
