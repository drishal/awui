//! A bounded in-memory cache of parsed file results keyed by the file's size and mtime.
//!
//! Search entries, usage folds and non-Pi/Claude transcripts used to re-read the same harness
//! file on every request. Each entry is stored with the file's stamp and a caller-chosen tag
//! (usually the project folder); a changed file (size or mtime) misses and re-reads. It is a
//! process-local speed layer only: the harness file stays the record.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::transcript_cache::{Stamp, stamp};

struct Entry<V> {
    path: PathBuf,
    tag: String,
    stamp: Stamp,
    bytes: usize,
    value: Arc<V>,
}

/// A least-recently-used cache of values of one type, evicted past a count and a byte cap.
pub struct VersionedCache<V> {
    entries: Mutex<Vec<Entry<V>>>,
    max_entries: usize,
    max_bytes: usize,
}

impl<V> VersionedCache<V> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self { entries: Mutex::new(Vec::new()), max_entries, max_bytes }
    }

    /// The newest value stored for a path and tag, regardless of the current file stamp: for a
    /// caller that checks its own stamp (e.g. a SQLite store with a WAL sidecar).
    pub fn peek(&self, path: &Path, tag: &str) -> Option<Arc<V>> {
        let mut held = self.entries.lock().ok()?;
        let at = held.iter().position(|entry| entry.path == path && entry.tag == tag)?;
        let entry = held.remove(at);
        let value = entry.value.clone();
        held.push(entry);
        Some(value)
    }

    /// The cached value for an unchanged file and tag, or None on any miss.
    pub fn get(&self, path: &Path, tag: &str) -> Option<Arc<V>> {
        let (size, mtime_ns) = stamp(path)?;
        let mut held = self.entries.lock().ok()?;
        let at = held.iter().position(|entry| entry.path == path && entry.tag == tag && entry.stamp == (size, mtime_ns))?;
        let entry = held.remove(at);
        let value = entry.value.clone();
        held.push(entry);
        Some(value)
    }

    /// Store a value under the stamp taken before it was read. Over either cap, the coldest
    /// entries are evicted first.
    pub fn put(&self, path: &Path, tag: &str, stamp: Stamp, bytes: usize, value: Arc<V>) {
        if bytes > self.max_bytes { return; }
        let Ok(mut held) = self.entries.lock() else { return };
        held.retain(|entry| !(entry.path == path && entry.tag == tag));
        held.push(Entry { path: path.to_path_buf(), tag: tag.to_string(), stamp, bytes, value });
        let mut total: usize = held.iter().map(|entry| entry.bytes).sum();
        while held.len() > self.max_entries || total > self.max_bytes {
            let evicted = held.remove(0);
            total -= evicted.bytes;
        }
    }
}

/// Cache `path`'s value under `tag`, building it on a miss. The stamp is taken before the
/// build, so a file that grows while it is read misses next time.
pub fn cached<V>(cache: &VersionedCache<V>, path: &Path, tag: &str, build: impl FnOnce() -> Option<(V, usize)>) -> Option<Arc<V>> {
    let before = stamp(path)?;
    cached_with_stamp(cache, path, tag, before, build)
}

/// The same, under a caller-taken stamp (e.g. a SQLite store whose sidecar WAL changed).
pub fn cached_with_stamp<V>(cache: &VersionedCache<V>, path: &Path, tag: &str, before: Stamp, build: impl FnOnce() -> Option<(V, usize)>) -> Option<Arc<V>> {
    let mut held = cache.entries.lock().ok()?;
    if let Some(at) = held.iter().position(|entry| entry.path == path && entry.tag == tag && entry.stamp == before) {
        let entry = held.remove(at);
        let value = entry.value.clone();
        held.push(entry);
        return Some(value);
    }
    drop(held);
    let (value, bytes) = build()?;
    let value = Arc::new(value);
    cache.put(path, tag, before, bytes, value.clone());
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

fn usage() -> &'static VersionedCache<Vec<crate::types::UsageEntry>> {
    static CACHE: OnceLock<VersionedCache<Vec<crate::types::UsageEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| VersionedCache::new(1024, 16 * 1024 * 1024))
}

fn history() -> &'static VersionedCache<Vec<serde_json::Value>> {
    static CACHE: OnceLock<VersionedCache<Vec<serde_json::Value>>> = OnceLock::new();
    CACHE.get_or_init(|| VersionedCache::new(256, 64 * 1024 * 1024))
}

/// A session's usage calls from the shared bounded cache, keyed by file stamp and project tag.
pub fn usage_get(path: &Path, tag: &str) -> Option<Arc<Vec<crate::types::UsageEntry>>> {
    usage().get(path, tag)
}

pub fn usage_put(path: &Path, tag: &str, before: Stamp, bytes: usize, value: Arc<Vec<crate::types::UsageEntry>>) {
    usage().put(path, tag, before, bytes, value);
}

/// A session's transcript from the shared bounded cache for harnesses outside the Pi/Claude reader.
pub fn history_get(path: &Path, tag: &str) -> Option<Arc<Vec<serde_json::Value>>> {
    history().get(path, tag)
}

pub fn history_put(path: &Path, tag: &str, before: Stamp, bytes: usize, value: Arc<Vec<serde_json::Value>>) {
    history().put(path, tag, before, bytes, value);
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
    fn a_changed_file_is_read_again_and_the_cache_stays_bounded() {
        let directory = std::env::temp_dir().join(format!("awui-file-cache-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("one.jsonl");
        std::fs::write(&file, "one").unwrap();
        let cache: VersionedCache<Vec<serde_json::Value>> = VersionedCache::new(2, 1024);
        let first = cached(&cache, &file, "tag", || Some((vec![json!({"one": 1})], 8))).unwrap();
        let second = cached(&cache, &file, "tag", || panic!("an unchanged file must hit the cache")).unwrap();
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
