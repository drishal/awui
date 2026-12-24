//! A bounded in-memory cache of parsed transcripts, keyed by file path, size and mtime.
//!
//! Hover preview then open, or reopening a saved session, used to parse the same file
//! again each time. The cache holds at most sixty-four transcripts and about 32 MiB of
//! serialized items; a changed file (size or mtime) misses and re-parses. It is a
//! process-local speed layer only: the harness file stays the record, and a miss is
//! always a fresh read of it.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use serde_json::Value;

const MAX_ENTRIES: usize = 64;
const MAX_BYTES: usize = 32 * 1024 * 1024;

struct Entry {
    path: PathBuf,
    size: u64,
    mtime_ns: i128,
    bytes: usize,
    items: Arc<Vec<Value>>,
    /// The pictures the items name: a hit is only good while the image store still has them.
    images: Vec<String>,
    meta_cwd: Option<String>,
}

/// One cached transcript: its shared items, and the folder its file says it ran in (the Claude
/// reader check; other readers pass None). Sharing the items avoids deep-cloning the whole tree
/// on every cache hit.
pub struct CachedTranscript {
    pub items: Arc<Vec<Value>>,
    pub meta_cwd: Option<String>,
}

/// A file's size and mtime. Taken before the read it stands for: a file that grows during the
/// read is then kept under the older stamp and misses, never a short transcript under the new one.
pub type Stamp = (u64, i128);

/// The ids of every picture reference (`{id, mimeType}`) inside the items.
pub(crate) fn image_ids(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::Array(items) => for item in items { image_ids(item, into); },
        Value::Object(fields) => {
            if let (Some(Value::String(id)), Some(Value::String(_))) = (fields.get("id"), fields.get("mimeType")) { into.push(id.clone()); }
            for field in fields.values() { image_ids(field, into); }
        }
        _ => {}
    }
}

pub fn stamp(file: &Path) -> Option<Stamp> {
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
        if !awui_core::image_store::still_stored(&held[at].images) { held.remove(at); return None; }
        // A hit is the newest use: move it to the back so eviction takes the coldest first.
        let entry = held.remove(at);
        let out = CachedTranscript { items: entry.items.clone(), meta_cwd: entry.meta_cwd.clone() };
        held.push(entry);
        Some(out)
    }

    /// Store a transcript under the stamp taken before it was read. An item set over the byte
    /// cap is never stored; storing past either cap evicts the coldest entries first.
    pub fn put(&self, file: &Path, (size, mtime_ns): Stamp, items: Arc<Vec<Value>>, meta_cwd: Option<String>) {
        // Approximate the serialized size without serializing the whole tree: a hit must not pay
        // a full JSON encode just to keep the byte bound.
        let bytes = 2 + items.iter().map(crate::file_cache::approx_bytes).sum::<usize>();
        if bytes > MAX_BYTES { return; }
        let mut images = Vec::new();
        for item in items.iter() { image_ids(item, &mut images); }
        let Ok(mut held) = self.entries.lock() else { return };
        held.retain(|entry| entry.path != file);
        held.push(Entry { path: file.to_path_buf(), size, mtime_ns, bytes, items, images, meta_cwd });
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

/// Store a transcript in the shared cache under the stamp taken before it was read.
pub fn put(file: &Path, stamp: Stamp, items: Arc<Vec<Value>>, meta_cwd: Option<String>) {
    global().put(file, stamp, items, meta_cwd);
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
        cache.put(&file, stamp(&file).unwrap(), Arc::new(vec![json!({"kind": "user", "text": "one"})]), Some("/w".to_string()));
        let hit = cache.get(&file).expect("the stored stamp hits");
        assert_eq!(hit.items[0]["text"], "one");
        assert_eq!(hit.meta_cwd.as_deref(), Some("/w"));
        std::fs::write(&file, "one, but longer").unwrap();
        assert!(cache.get(&file).is_none(), "a grown file misses");
    }

    #[test]
    fn a_hit_shares_the_cached_items_and_an_edited_file_is_parsed_again() {
        let cache = TranscriptCache::new();
        let file = scratch("shared.jsonl", "one");
        cache.put(&file, stamp(&file).unwrap(), Arc::new(vec![json!({"kind": "user", "text": "one"})]), None);
        let first = cache.get(&file).expect("stored stamp hits");
        let second = cache.get(&file).expect("second hit");
        assert!(Arc::ptr_eq(&first.items, &second.items), "a hit shares the item list, never deep-clones it");
        std::fs::write(&file, "one and more").unwrap();
        assert!(cache.get(&file).is_none(), "an edited file misses and is parsed again");
    }

    #[test]
    fn a_file_that_grew_while_it_was_read_misses() {
        let cache = TranscriptCache::new();
        let file = scratch("grew.jsonl", "one");
        let before = stamp(&file).unwrap();
        std::fs::write(&file, "one\ntwo").unwrap();
        cache.put(&file, before, Arc::new(vec![json!("one")]), None);
        assert!(cache.get(&file).is_none(), "the short transcript is not the grown file's");
    }

    #[test]
    fn a_transcript_whose_picture_is_gone_is_read_again() {
        let cache = TranscriptCache::new();
        let file = scratch("picture.jsonl", "x");
        let kept = awui_core::image_store::remember_image("image/png", "aGVsZCBwaWN0dXJl").unwrap();
        cache.put(&file, stamp(&file).unwrap(), Arc::new(vec![json!({"kind": "user", "images": [kept]})]), None);
        assert!(cache.get(&file).is_some(), "the picture can still be served");
        let gone = json!({"id": "0".repeat(32), "mimeType": "image/png"});
        cache.put(&file, stamp(&file).unwrap(), Arc::new(vec![json!({"kind": "user", "images": [gone]})]), None);
        assert!(cache.get(&file).is_none(), "an evicted picture means a fresh read, which stores it again");
    }

    #[test]
    fn the_cache_evicts_past_its_entry_cap() {
        let cache = TranscriptCache::new();
        let mut files = Vec::new();
        for at in 0..(MAX_ENTRIES + 1) {
            let file = scratch(&format!("f{at}.jsonl"), "x");
            cache.put(&file, stamp(&file).unwrap(), Arc::new(vec![json!(at)]), None);
            files.push(file);
        }
        assert!(cache.get(&files[0]).is_none(), "the coldest entry is evicted");
        assert!(cache.get(files.last().unwrap()).is_some(), "the newest entry stays");
    }
}
