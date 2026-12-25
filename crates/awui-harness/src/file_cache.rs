//! A bounded in-memory cache of parsed file results keyed by the file's size and mtime.
//!
//! Search entries, usage folds and non-Pi/Claude transcripts used to re-read the same harness
//! file on every request. Each entry is stored with the file's stamp and a caller-chosen tag
//! (usually the project folder); a changed file (size or mtime) misses and re-reads. It is a
//! process-local speed layer only: the harness file stays the record.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::transcript_cache::{Stamp, stamp};

struct Entry<V> {
    stamp: Stamp,
    weight: Weight,
    value: Arc<V>,
    /// When it was last asked for, as a count of asks.
    used: u64,
}

struct Held<V> {
    /// By file and tag, joined: a report over thousands of sessions looks each one up.
    entries: HashMap<(PathBuf, String), Entry<V>>,
    bytes: usize,
    asks: u64,
}

/// What a kept value costs, and the pictures it refers to: the image store is bounded too, so a
/// transcript whose pictures have left it is read again, which stores them again.
#[derive(Default)]
pub struct Weight {
    bytes: usize,
    images: Vec<String>,
}

impl From<usize> for Weight {
    fn from(bytes: usize) -> Self { Self { bytes, images: Vec::new() } }
}

impl Weight {
    pub fn of_items(items: &[serde_json::Value], beside: usize) -> Self {
        let mut images = Vec::new();
        for item in items { crate::transcript_cache::image_ids(item, &mut images); }
        Self { bytes: approx_items_bytes(items) + beside, images }
    }
}

/// A least-recently-used cache of values of one type, evicted past a count and a byte cap.
pub struct VersionedCache<V> {
    held: Mutex<Held<V>>,
    max_entries: usize,
    max_bytes: usize,
}

impl<V> VersionedCache<V> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self { held: Mutex::new(Held { entries: HashMap::new(), bytes: 0, asks: 0 }), max_entries, max_bytes }
    }

    /// The value kept for a path and tag under exactly this stamp, or None on any miss.
    fn under(&self, path: &Path, tag: &str, at_stamp: Stamp) -> Option<Arc<V>> {
        let mut held = self.held.lock().ok()?;
        held.asks += 1;
        let asks = held.asks;
        let entry = held.entries.get_mut(&(path.to_path_buf(), tag.to_string())).filter(|entry| entry.stamp == at_stamp)?;
        if !awui_core::image_store::still_stored(&entry.weight.images) { return None; }
        entry.used = asks;
        Some(entry.value.clone())
    }

    /// The cached value for an unchanged file and tag, or None on any miss.
    pub fn get(&self, path: &Path, tag: &str) -> Option<Arc<V>> { self.under(path, tag, stamp(path)?) }

    /// Store a value under the stamp taken before it was read. Over either cap, the coldest
    /// entries are evicted first.
    pub fn put(&self, path: &Path, tag: &str, stamp: Stamp, weight: impl Into<Weight>, value: Arc<V>) {
        let weight = weight.into();
        if weight.bytes > self.max_bytes { return; }
        let Ok(mut held) = self.held.lock() else { return };
        held.asks += 1;
        held.bytes += weight.bytes;
        let entry = Entry { stamp, weight, value, used: held.asks };
        if let Some(old) = held.entries.insert((path.to_path_buf(), tag.to_string()), entry) { held.bytes -= old.weight.bytes; }
        while held.entries.len() > self.max_entries || held.bytes > self.max_bytes {
            let Some(coldest) = held.entries.iter().min_by_key(|(_, entry)| entry.used).map(|(key, _)| key.clone()) else { break };
            if let Some(gone) = held.entries.remove(&coldest) { held.bytes -= gone.weight.bytes; }
        }
    }
}

/// Cache `path`'s value under `tag`, building it on a miss. The stamp is taken before the
/// build, so a file that grows while it is read misses next time.
pub fn cached<V, W: Into<Weight>>(cache: &VersionedCache<V>, path: &Path, tag: &str, build: impl FnOnce() -> Option<(V, W)>) -> Option<Arc<V>> {
    let before = stamp(path)?;
    cached_with_stamp(cache, path, tag, before, build)
}

/// The same, under a caller-taken stamp (e.g. a SQLite store whose sidecar WAL changed).
pub fn cached_with_stamp<V, W: Into<Weight>>(cache: &VersionedCache<V>, path: &Path, tag: &str, before: Stamp, build: impl FnOnce() -> Option<(V, W)>) -> Option<Arc<V>> {
    if let Some(value) = cache.under(path, tag, before) { return Some(value); }
    let (value, weight) = build()?;
    let value = Arc::new(value);
    cache.put(path, tag, before, weight, value.clone());
    Some(value)
}

/// A store's stamp: its own size and mtime, plus its `-wal` sidecar's, so a SQLite write
/// through the WAL also invalidates the cache.
pub fn db_stamp(file: &Path) -> Option<Stamp> {
    let (size, mtime) = stamp(file)?;
    let mut combined = (size, mtime);
    let wal = PathBuf::from(format!("{}-wal", file.display()));
    if let Some((wal_size, wal_mtime)) = stamp(&wal) {
        combined = (size.wrapping_add(wal_size), mtime.max(wal_mtime));
    }
    Some(combined)
}

/// Every harness's usage calls, kept by file stamp: room for each session a month's report reads, or every
/// report would read the files the last one had just pushed out.
pub fn usage() -> &'static VersionedCache<Vec<crate::types::UsageEntry>> {
    static CACHE: OnceLock<VersionedCache<Vec<crate::types::UsageEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| VersionedCache::new(5000, 64 * 1024 * 1024))
}

/// A session's usage calls from the shared bounded cache, keyed by file stamp and project tag.
pub fn usage_get(path: &Path, tag: &str) -> Option<Arc<Vec<crate::types::UsageEntry>>> {
    usage().get(path, tag)
}

pub fn usage_put(path: &Path, tag: &str, before: Stamp, bytes: usize, value: Arc<Vec<crate::types::UsageEntry>>) {
    usage().put(path, tag, before, bytes, value);
}

/// An approximate byte size of a JSON value, without serializing it, so a cache bound is cheap.
pub fn approx_bytes(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Null | serde_json::Value::Bool(_) => 4,
        serde_json::Value::Number(_) => 8,
        serde_json::Value::String(text) => text.len() + 2,
        serde_json::Value::Array(items) => 2 + items.iter().map(approx_bytes).sum::<usize>(),
        serde_json::Value::Object(fields) => 2 + fields.iter().map(|(key, value)| key.len() + 3 + approx_bytes(value)).sum::<usize>(),
    }
}

/// An approximate byte size of a list of JSON values.
pub fn approx_items_bytes(items: &[serde_json::Value]) -> usize {
    items.iter().map(approx_bytes).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_transcript_whose_picture_left_the_image_store_is_read_again() {
        let file = std::env::temp_dir().join(format!("awui-file-cache-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::write(&file, "one").unwrap();
        let cache: VersionedCache<Vec<serde_json::Value>> = VersionedCache::new(4, 1024);
        let mut reads = 0;
        for _ in 0..2 {
            cached(&cache, &file, "tag", || {
                reads += 1;
                let items = vec![json!({"kind":"user","images":[{"id":"never-stored","mimeType":"image/png"}]})];
                let weight = Weight::of_items(&items, 0);
                Some((items, weight))
            }).unwrap();
        }
        assert_eq!(reads, 2);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_changed_file_is_read_again_and_the_cache_stays_bounded() {
        let directory = std::env::temp_dir().join(format!("awui-file-cache-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("one.jsonl");
        std::fs::write(&file, "one").unwrap();
        let cache: VersionedCache<Vec<serde_json::Value>> = VersionedCache::new(2, 1024);
        let first = cached(&cache, &file, "tag", || Some((vec![json!({"one": 1})], 8))).unwrap();
        let second = cached::<_, usize>(&cache, &file, "tag", || panic!("an unchanged file must hit the cache")).unwrap();
        assert!(Arc::ptr_eq(&first, &second), "a hit shares the cached value");
        std::fs::write(&file, "one, but longer").unwrap();
        let third = cached(&cache, &file, "tag", || Some((vec![json!({"two": 2})], 8))).unwrap();
        assert_eq!(third[0]["two"], 2, "a grown file misses and re-reads");
        // Two entries at most: a third different file evicts the coldest.
        let other = directory.join("two.jsonl");
        let third_file = directory.join("three.jsonl");
        std::fs::write(&other, "other").unwrap();
        std::fs::write(&third_file, "third").unwrap();
        cached(&cache, &other, "tag", || Some((vec![json!(2)], 4))).unwrap();
        cached(&cache, &third_file, "tag", || Some((vec![json!(3)], 4))).unwrap();
        assert!(cache.get(&file, "tag").is_none(), "the coldest entry is evicted");
        let _ = std::fs::remove_dir_all(&directory);
    }
}
