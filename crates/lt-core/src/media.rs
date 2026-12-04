//! Finding media files: expands folders (recursively) into a sorted, de-duplicated file list.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// File extensions treated as video/audio.
pub const MEDIA_EXT: &[&str] = &[
    "mp4", "mkv", "mov", "webm", "avi", "wmv", "flv", "m4v", "mpg", "mpeg", "ts", "3gp", "mp3", "wav",
    "m4a", "aac", "flac", "ogg", "opus", "wma", "aiff",
];

/// Safety cap so dropping a whole drive doesn't hang the app.
pub const MAX_FILES: usize = 5000;

pub fn is_media(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| MEDIA_EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// A media file found by [`collect`].
#[derive(Debug, Clone, serde::Serialize)]
pub struct MediaFile {
    pub path: PathBuf,
    /// Subfolder below the folder it was found in, with `/` separators ("" for files
    /// given directly or sitting at the top of that folder). Used to mirror folder
    /// structure into an output folder or the Library.
    pub sub_dir: String,
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct Collected {
    /// Media files, folders expanded, in natural order (ep2 before ep10).
    pub files: Vec<MediaFile>,
    /// Non-media files that were given directly or found in folders.
    pub skipped: usize,
    /// Folders that were expanded.
    pub folders: usize,
    /// Stopped at MAX_FILES.
    pub truncated: bool,
}

/// Expand files and folders into media files. Folders are walked recursively when
/// `recursive` is set; hidden/system folders and symlinked folders are skipped.
pub fn collect<P: AsRef<Path>>(inputs: &[P], recursive: bool) -> Collected {
    let mut out = Collected::default();
    let mut seen = HashSet::new();
    for input in inputs {
        let p = input.as_ref();
        if p.is_dir() {
            out.folders += 1;
            let mut found = Vec::new();
            walk(p, recursive, &mut found, &mut out.skipped, &mut out.truncated);
            found.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
            for f in found {
                let sub_dir = f
                    .parent()
                    .and_then(|d| d.strip_prefix(p).ok())
                    .map(|r| r.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
                    .unwrap_or_default();
                push(&mut out, &mut seen, MediaFile { path: f, sub_dir });
            }
        } else if is_media(p) {
            push(&mut out, &mut seen, MediaFile { path: p.to_path_buf(), sub_dir: String::new() });
        } else {
            out.skipped += 1;
        }
        if out.files.len() >= MAX_FILES {
            out.truncated = true;
            break;
        }
    }
    out
}

fn push(out: &mut Collected, seen: &mut HashSet<String>, f: MediaFile) {
    if out.files.len() >= MAX_FILES {
        out.truncated = true;
        return;
    }
    // Windows paths are case-insensitive and accept both slash styles.
    if seen.insert(f.path.to_string_lossy().replace('/', "\\").to_lowercase()) {
        out.files.push(f);
    }
}

fn walk(dir: &Path, recursive: bool, found: &mut Vec<PathBuf>, skipped: &mut usize, truncated: &mut bool) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        if found.len() >= MAX_FILES {
            *truncated = true;
            return;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(ft) = entry.file_type() else { continue }; // does not follow symlinks
        let path = entry.path();
        if ft.is_dir() {
            if recursive && !name.starts_with('.') && !name.starts_with('$') && !name.eq_ignore_ascii_case("System Volume Information") {
                walk(&path, recursive, found, skipped, truncated);
            }
        } else if ft.is_file() {
            if is_media(&path) {
                found.push(path);
            } else {
                *skipped += 1;
            }
        }
    }
}

/// Expand `*` / `?` in the file-name part of a path (Windows shells don't do this for us).
/// Paths without wildcards are returned unchanged; a pattern matching nothing returns nothing.
pub fn expand_wildcards(arg: &Path) -> Vec<PathBuf> {
    let Some(name) = arg.file_name().map(|n| n.to_string_lossy().to_string()) else { return vec![arg.to_path_buf()] };
    if !name.contains(['*', '?']) {
        return vec![arg.to_path_buf()];
    }
    let dir = match arg.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let pat: Vec<char> = name.to_lowercase().chars().collect();
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n: Vec<char> = e.file_name().to_string_lossy().to_lowercase().chars().collect();
            wild_match(&pat, &n)
        })
        .map(|e| e.path())
        .collect();
    out.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    out
}

fn wild_match(p: &[char], s: &[char]) -> bool {
    let (mut pi, mut si, mut star, mut mark) = (0, 0, None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Case-insensitive compare where digit runs compare by value ("ep2" < "ep10").
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut n1 = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    n1.push(c);
                    x.next();
                }
                let mut n2 = String::new();
                while let Some(d) = y.peek().copied().filter(char::is_ascii_digit) {
                    n2.push(d);
                    y.next();
                }
                let (t1, t2) = (n1.trim_start_matches('0'), n2.trim_start_matches('0'));
                let o = t1.len().cmp(&t2.len()).then_with(|| t1.cmp(t2)).then_with(|| n1.len().cmp(&n2.len()));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(&d);
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["Ep10.mp4", "ep2.mp4", "ep1.mp4", "Intro.mp4"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["ep1.mp4", "ep2.mp4", "Ep10.mp4", "Intro.mp4"]);
    }

    #[test]
    fn wildcards() {
        let m = |p: &str, s: &str| wild_match(&p.chars().collect::<Vec<_>>(), &s.chars().collect::<Vec<_>>());
        assert!(m("*.mp4", "a.mp4"));
        assert!(m("ep?.mkv", "ep1.mkv"));
        assert!(!m("ep?.mkv", "ep10.mkv"));
        assert!(m("*a*b*", "xxaYYb"));
        assert!(!m("*.mp4", "a.mp3"));
    }

    #[test]
    fn collects_folders() {
        let root = std::env::temp_dir().join(format!("lt-media-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("season/extra")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        for f in ["season/ep10.mkv", "season/ep2.MP4", "season/notes.txt", "season/extra/bonus.mp3", ".hidden/x.mp4", "loose.wav"] {
            std::fs::write(root.join(f), b"").unwrap();
        }
        let flat = collect(&[root.join("season")], false);
        assert_eq!(flat.files.len(), 2);
        assert!(flat.files[0].path.ends_with("ep2.MP4"));
        assert_eq!(flat.skipped, 1);

        let deep = collect(&[root.join("season"), root.join("loose.wav"), root.join("season/ep2.MP4")], true);
        let names: Vec<_> = deep.files.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["ep2.MP4", "ep10.mkv", "bonus.mp3", "loose.wav"]); // duplicate ep2 dropped

        let subs: Vec<_> = deep.files.iter().map(|f| f.sub_dir.as_str()).collect();
        assert_eq!(subs, ["", "", "extra", ""]);

        let all = collect(&[root.clone()], true);
        assert!(!all.files.iter().any(|f| f.path.to_string_lossy().contains(".hidden")));
        assert!(all.files.iter().any(|f| f.sub_dir == "season/extra"));

        let w = expand_wildcards(&root.join("season").join("EP*"));
        assert_eq!(w.len(), 2);
        assert!(w[0].ends_with("ep2.MP4"));
        assert!(expand_wildcards(&root.join("nope*.mp4")).is_empty());
        assert_eq!(all.folders, 1);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
