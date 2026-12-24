//! The archive tier over the memory book (src/server/book/archive.ts): pi's own past session
//! JSONL files, searched in place and never copied or rewritten. Sessions belong to a project
//! when the session header's cwd maps to the same project id; search is BM25 over bounded
//! windows of consecutive messages. Only the `memory` tool's `history` action reaches it.
//! Window sizes and clips count UTF-16 code units, as the TypeScript strings do.
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use super::book::project_id;
use super::recall::{slice_utf16, utf16_len};
use super::search::tokenize;

#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveHit {
    pub file: String,
    pub date: String,
    pub score: f64,
    pub text: String,
}

const WINDOW_CHARS: usize = 1600;
const TOOL_CHARS: usize = 400;
const TEXT_CHARS: usize = 1200;
/// Parsed sessions kept between searches; the newest-used stay. A project's whole history parsed is tens of MB.
const CACHED_FILES: usize = 64;
/// A longer session is skipped: this runs inside a tool call, on the server's own thread.
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// pi writes the session header first; it is a few hundred bytes.
const HEADER_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
struct Window {
    date: String,
    text: String,
    tokens: Vec<String>,
}

#[derive(Default)]
struct Cache {
    ids: HashMap<String, String>,
    files: Vec<(PathBuf, SystemTime, Arc<Vec<Window>>)>,
}

/// The archive over one sessions folder; its parsed-file cache and cwd-to-project map live
/// across calls (a shared handle held by the service).
pub struct Archive {
    root: PathBuf,
    cache: Mutex<Cache>,
}

impl Archive {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), cache: Mutex::new(Cache::default()) }
    }

    fn id_of(cache: &mut Cache, cwd: &str) -> String {
        if let Some(id) = cache.ids.get(cwd) {
            return id.clone();
        }
        let id = if Path::new(cwd).exists() { project_id(cwd) } else { String::new() };
        cache.ids.insert(cwd.to_string(), id.clone());
        id
    }

    /// The folder a session ran in, from its first line alone.
    fn cwd_of(file: &Path) -> String {
        let Ok(mut handle) = File::open(file) else { return String::new() };
        let mut head = vec![0u8; HEADER_BYTES];
        let count = handle.read(&mut head).unwrap_or(0);
        head.truncate(count);
        let text = String::from_utf8_lossy(&head);
        let line = text.split('\n').next().unwrap_or("");
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else { return String::new() };
        if entry.get("type").and_then(|v| v.as_str()) != Some("session") {
            return String::new();
        }
        entry.get("cwd").and_then(|v| v.as_str()).unwrap_or("").to_string()
    }

    /// Session files whose cwd is this project, newest first; `exclude` is a session id, which pi puts in the file's name.
    fn files(&self, project: &str, exclude: Option<&str>) -> Vec<PathBuf> {
        let mut out: Vec<(PathBuf, String)> = Vec::new();
        let Ok(entries) = fs::read_dir(&self.root) else { return Vec::new() };
        let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        dirs.sort();
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        for dir in dirs {
            let Ok(listing) = fs::read_dir(&dir) else { continue };
            let mut names: Vec<String> = listing
                .filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.ends_with(".jsonl"))
                .collect();
            if names.is_empty() {
                continue;
            }
            names.sort();
            // One header read decides the whole directory: pi keeps one directory per cwd.
            let cwd = Self::cwd_of(&dir.join(&names[0]));
            if cwd.is_empty() || Self::id_of(&mut cache, &cwd) != project {
                continue;
            }
            for n in names {
                if exclude.is_none_or(|id| !n.contains(id)) {
                    out.push((dir.join(&n), n));
                }
            }
        }
        out.sort_by(|a, b| b.1.cmp(&a.1));
        out.into_iter().map(|(file, _)| file).collect()
    }

    fn load(cache: &mut Cache, file: &Path) -> Option<Arc<Vec<Window>>> {
        let stat = fs::metadata(file).ok()?;
        let mtime = stat.modified().ok()?;
        if let Some(at) = cache.files.iter().position(|(path, stamp, _)| path == file && *stamp == mtime) {
            let entry = cache.files.remove(at);
            let windows = Arc::clone(&entry.2);
            cache.files.push(entry);
            return Some(windows);
        }
        if stat.len() > MAX_FILE_BYTES {
            return None;
        }
        let raw = fs::read_to_string(file).ok()?;
        let mut windows: Vec<Window> = Vec::new();
        let mut buf: Vec<String> = Vec::new();
        let mut size = 0usize;
        let mut date = String::new();
        let flush = |buf: &mut Vec<String>, size: &mut usize, date: &str, windows: &mut Vec<Window>| {
            if buf.is_empty() {
                return;
            }
            let text = buf.join("\n");
            windows.push(Window { date: date.to_string(), text: text.clone(), tokens: tokenize(&text) });
            buf.clear();
            *size = 0;
        };
        for line in raw.split('\n') {
            if line.is_empty() {
                continue;
            }
            let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            let Some(m) = entry.get("message").filter(|m| m.is_object()) else { continue };
            let content = m.get("content");
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("");
            let mut piece = String::new();
            if role == "user" {
                piece = format!("User: {}", clip(&text_of(content), TEXT_CHARS));
            } else if role == "assistant" {
                let t = text_of(content).trim().to_string();
                let tools: Vec<String> = content
                    .and_then(|c| c.as_array())
                    .map(|parts| {
                        parts
                            .iter()
                            .filter(|p| p.get("type").and_then(|v| v.as_str()) == Some("toolCall"))
                            .filter_map(|p| p.get("name").and_then(|v| v.as_str()).map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut parts: Vec<String> = Vec::new();
                if !t.is_empty() {
                    parts.push(format!("Assistant: {}", clip(&t, TEXT_CHARS)));
                }
                if !tools.is_empty() {
                    parts.push(format!("[tools: {}]", tools.join(", ")));
                }
                piece = parts.join("\n");
            } else if role == "toolResult" {
                let t = text_of(content).trim().to_string();
                if !t.is_empty() {
                    let collapsed = t.split_whitespace().collect::<Vec<_>>().join(" ");
                    let name = m.get("toolName").and_then(|v| v.as_str()).unwrap_or("tool");
                    piece = format!("[{name} → {}]", clip(&collapsed, TOOL_CHARS));
                }
            }
            if piece.trim().is_empty() {
                continue;
            }
            if size + utf16_len(&piece) > WINDOW_CHARS {
                flush(&mut buf, &mut size, &date, &mut windows);
            }
            if buf.is_empty() {
                date = slice_utf16(entry.get("timestamp").and_then(|v| v.as_str()).unwrap_or(""), 10);
            }
            size += utf16_len(&piece) + 1;
            buf.push(piece);
        }
        flush(&mut buf, &mut size, &date, &mut windows);
        let windows = Arc::new(windows);
        if let Some(at) = cache.files.iter().position(|(path, _, _)| path == file) {
            cache.files.remove(at);
        }
        cache.files.push((file.to_path_buf(), mtime, Arc::clone(&windows)));
        while cache.files.len() > CACHED_FILES {
            cache.files.remove(0);
        }
        Some(windows)
    }

    /// BM25 over the windows of the project's sessions; `deadline` stops reading new files.
    pub fn search(&self, query: &str, project: &str, k: usize, exclude: Option<&str>, deadline: Option<Instant>) -> Vec<ArchiveHit> {
        let mut q: Vec<String> = Vec::new();
        for token in tokenize(query) {
            if !q.contains(&token) {
                q.push(token);
            }
        }
        if q.is_empty() {
            return Vec::new();
        }
        let files = self.files(project, exclude);
        let mut read: Vec<(PathBuf, Arc<Vec<Window>>)> = Vec::new();
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        for file in files {
            if deadline.is_some_and(|limit| Instant::now() > limit) {
                break;
            }
            if let Some(windows) = Self::load(&mut cache, &file) {
                read.push((file, windows));
            }
        }
        drop(cache);
        let all: Vec<(&PathBuf, &Window)> = read.iter().flat_map(|(file, windows)| windows.iter().map(move |window| (file, window))).collect();
        if all.is_empty() {
            return Vec::new();
        }
        let total: usize = all.iter().map(|(_, w)| w.tokens.len()).sum();
        let avg = if total == 0 { 1.0 } else { total as f64 / all.len() as f64 };
        let mut df: HashMap<String, usize> = HashMap::new();
        for (_, w) in &all {
            let mut seen: HashSet<&str> = HashSet::new();
            for t in &w.tokens {
                if q.iter().any(|query_token| query_token == t) && seen.insert(t.as_str()) {
                    *df.entry(t.clone()).or_insert(0) += 1;
                }
            }
        }
        let n_docs = all.len() as f64;
        let mut scored: Vec<ArchiveHit> = Vec::new();
        for (file, w) in &all {
            let mut tf: HashMap<&str, usize> = HashMap::new();
            for t in &w.tokens {
                if df.contains_key(t) {
                    *tf.entry(t.as_str()).or_insert(0) += 1;
                }
            }
            let mut score = 0.0;
            for (t, f) in tf {
                let n = *df.get(t).unwrap_or(&0) as f64;
                let idf = (1.0 + (n_docs - n + 0.5) / (n + 0.5)).ln();
                let f = f as f64;
                score += idf * ((f * 2.2) / (f + 1.2 * (0.25 + (0.75 * w.tokens.len() as f64) / avg)));
            }
            if score > 0.0 {
                scored.push(ArchiveHit {
                    file: file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    date: w.date.clone(),
                    score,
                    text: w.text.clone(),
                });
            }
        }
        scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(k);
        scored
    }
}

fn text_of(content: Option<&serde_json::Value>) -> String {
    match content {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Array(parts)) => parts
            .iter()
            .filter(|p| p.get("type").and_then(|v| v.as_str()) == Some("text"))
            .filter_map(|p| p.get("text").and_then(|v| v.as_str()))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn clip(s: &str, n: usize) -> String {
    if utf16_len(s) > n {
        format!("{} …", slice_utf16(s, n))
    } else {
        s.to_string()
    }
}

