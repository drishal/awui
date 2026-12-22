//! A bounded in-memory cache of parsed transcripts, keyed by file path, size and mtime.
//!
//! Hover preview then open, or reopening a saved session, used to parse the same file
//! again each time. The cache holds at most sixteen transcripts and about 32 MiB of
//! serialized items; a changed file (size or mtime) misses and re-parses. It is a
//! process-local speed layer only: the harness file stays the record, and a miss is
//! always a fresh read of it.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use serde_json::Value;

const MAX_ENTRIES: usize = 16;
const MAX_BYTES: usize = 32 * 1024 * 1024;

struct Entry {
    path: PathBuf,
    size: u64,
    mtime_ns: i128,
    bytes: usize,
    items: Arc<Vec<Value>>,
    meta_cwd: Option<String>,
}

/// One cached transcript: its items, and the folder its file says it ran in (the Claude
/// reader check; other readers pass None).
pub struct CachedTranscript {
    pub items: Vec<Value>,
    pub meta_cwd: Option<String>,
}

fn stamp(file: &Path) -> Option<(u64, i128)> {
    let metadata = file.metadata().ok()?;
    let mtime_ns = metadata
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos() as i128);
    Some((metadata.len(), mtime_ns))
}

/// The process-wide cache the file readers share.
pub struct TranscriptCache {
    entries: Mutex<Vec<Entry>>,
}

impl TranscriptCache {
    pub fn new() -> Self {
        Self { entries: Mutex::new(Vec::new()) }
    }

    /// The cached items for a file unchanged since it was stored, or None on any miss.
    pub fn get(&self, file: &Path) -> Option<CachedTranscript> {
        let (size, mtime_ns) = stamp(file)?;
        let mut held = self.entries.lock().ok()?;
        let at = held.iter().position(|entry| entry.path == file && entry.size == size && entry.mtime_ns == mtime_ns)?;
        // A hit is the newest use: move it to the back so eviction takes the coldest first.
        let entry = held.remove(at);
        let out = CachedTranscript { items: (*entry.items).clone(), meta_cwd: entry.meta_cwd.clone() };
        held.push(entry);
        Some(out)
    }

    /// Store a transcript under the file stamp it was read from. An item set over the byte
    /// cap is never stored; storing past either cap evicts the coldest entries first.
    pub fn put(&self, file: &Path, items: Vec<Value>, meta_cwd: Option<String>) {
        let Some((size, mtime_ns)) = stamp(file) else { return };
        let bytes = serde_json::to_string(&items).map(|text| text.len()).unwrap_or(usize::MAX);
        if bytes > MAX_BYTES { return; }
        let Ok(mut held) = self.entries.lock() else { return };
        held.retain(|entry| entry.path != file);
        held.push(Entry { path: file.to_path_buf(), size, mtime_ns, bytes, items: Arc::new(items), meta_cwd });
        let mut total: usize = held.iter().map(|entry| entry.bytes).sum();
        while held.len() > MAX_ENTRIES || total > MAX_BYTES {
            let evicted = held.remove(0);
            total -= evicted.bytes;
        }
    }
}

fn global() -> &'static TranscriptCache {
    static CACHE: OnceLock<TranscriptCache> = OnceLock::new();
    CACHE.get_or_init(TranscriptCache::new)
}

/// The shared cache entry for a file, if its stamp still matches.
pub fn get(file: &Path) -> Option<CachedTranscript> {
    global().get(file)
}

/// Store a transcript in the shared cache under its file stamp.
pub fn put(file: &Path, items: Vec<Value>, meta_cwd: Option<String>) {
    global().put(file, items, meta_cwd);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("awui-transcript-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        std::fs::write(&file, body).unwrap();
        file
    }

    #[test]
    fn a_hit_needs_the_same_size_and_mtime() {
        let cache = TranscriptCache::new();
        let file = scratch("a.jsonl", "one");
        cache.put(&file, vec![json!({"kind": "user", "text": "one"})], Some("/w".to_string()));
        let hit = cache.get(&file).expect("the stored stamp hits");
        assert_eq!(hit.items[0]["text"], "one");
        assert_eq!(hit.meta_cwd.as_deref(), Some("/w"));
        std::fs::write(&file, "one, but longer").unwrap();
        assert!(cache.get(&file).is_none(), "a grown file misses");
    }

    #[test]
    fn the_cache_evicts_past_sixteen_entries() {
        let cache = TranscriptCache::new();
        let mut files = Vec::new();
        for at in 0..(MAX_ENTRIES + 1) {
            let file = scratch(&format!("f{at}.jsonl"), "x");
            cache.put(&file, vec![json!(at)], None);
            files.push(file);
        }
        assert!(cache.get(&files[0]).is_none(), "the coldest entry is evicted");
        assert!(cache.get(files.last().unwrap()).is_some(), "the newest entry stays");
    }
}
