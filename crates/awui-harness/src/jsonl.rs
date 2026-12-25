//! Incremental, persisted metadata folds for append-only harness session files.
//!
//! Every listing still enumerates and stats the store. Size and mtime matching saved progress
//! answers without opening the file. A grown log is resumed only when its first bytes agree; a
//! rewritten log is folded again. Progress is useful only as a checked starting point, never as
//! evidence that a stale or foreign session file has the same content.
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

const HEAD_BYTES: usize = 512;
const CHUNK_BYTES: usize = 1024 * 1024;
const STORE_FORMAT: u32 = 2;
const MAX_FILES: usize = 5000;
/// How often the saved copy, every file in one document, is written while sessions keep changing.
const SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// A last complete line's byte position, plus the small accumulated metadata behind it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FoldProgress<S> {
    size: u64,
    mtime_ns: i128,
    pub offset: u64,
    #[serde(with = "bytes_as_text")]
    head: Vec<u8>,
    #[serde(with = "bytes_as_text")]
    tail: Vec<u8>,
    pub state: S,
}

/// Bytes as one string, a character per byte, so any cut of a file survives: a list of numbers was three times the file.
mod bytes_as_text {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&bytes.iter().map(|byte| char::from(*byte)).collect::<String>())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        String::deserialize(from)?.chars().map(|c| u8::try_from(c).map_err(D::Error::custom)).collect()
    }
}

#[derive(Serialize)]
struct SavedStore<'a, S> { version: String, entries: &'a HashMap<PathBuf, FoldProgress<S>> }

/// One harness's per-file folds, loaded from and saved into the server's own state folder.
pub struct FoldStore<S> {
    name: &'static str,
    shape: &'static str,
    path: Option<PathBuf>,
    entries: HashMap<PathBuf, FoldProgress<S>>,
    dirty: bool,
    saved_at: Option<std::time::Instant>,
}

impl<S: Serialize> FoldStore<S> {
    /// An unbound store still removes repeated reads within this running server.
    pub fn new(name: &'static str, shape: &'static str) -> Self {
        Self { name, shape, path: None, entries: HashMap::new(), dirty: false, saved_at: None }
    }

    /// Resolve direct users like the standalone server. Server construction then calls `bind` with
    /// the configuration folder, which is necessary for an embedded shell with its own settings.
    pub fn from_environment(name: &'static str, shape: &'static str) -> Self
    where S: DeserializeOwned {
        let home = std::env::var("HOME").unwrap_or_default();
        let dir = std::env::var("AWUI_STATE_DIR").map(PathBuf::from).unwrap_or_else(|_| {
            awui_core::platform::default_state_dir(&|key| std::env::var(key).ok(), Path::new(&home))
        });
        let mut store = Self::new(name, shape);
        store.bind(&dir);
        store
    }

    /// A different fold's fields invalidate an older saved copy; a torn copy is ignored too.
    pub fn bind(&mut self, state_dir: &Path)
    where S: DeserializeOwned {
        self.path = Some(state_dir.join(format!("fold-{}.json", self.name)));
        #[derive(Deserialize)]
        struct Saved<S> { version: String, entries: HashMap<PathBuf, FoldProgress<S>> }
        let loaded = std::fs::read(self.path.as_ref().expect("bound path"))
            .ok().and_then(|bytes| serde_json::from_slice::<Saved<S>>(&bytes).ok())
            .filter(|saved| saved.version == format!("{STORE_FORMAT}:{}", self.shape));
        if let Some(saved) = loaded { self.entries = saved.entries.into_iter().take(MAX_FILES).collect(); }
    }

    pub fn get(&self, file: &Path) -> Option<&FoldProgress<S>> { self.entries.get(file) }
    pub fn get_cloned(&self, file: &Path) -> Option<FoldProgress<S>> where S: Clone { self.entries.get(file).cloned() }

    /// The kept answer for a file whose size and time have not moved. Every listing asks this of every file, so it is one
    /// stat, one lookup and no copy of the entry.
    fn unchanged(&self, file: &Path, entry: &mut impl FnMut(&mut S, &str)) -> Option<S> where S: Clone {
        let kept = self.entries.get(file)?;
        let metadata = file.metadata().ok()?;
        if kept.size != metadata.len() || kept.mtime_ns != mtime_ns(&metadata) { return None; }
        let mut state = kept.state.clone();
        push_tail(&mut state, &kept.tail, entry);
        Some(state)
    }

    fn remove(&mut self, file: &Path) { self.dirty |= self.entries.remove(file).is_some(); }
    fn set(&mut self, file: PathBuf, progress: FoldProgress<S>) {
        self.dirty |= self.entries.get(&file).is_none_or(|old| old.size != progress.size || old.mtime_ns != progress.mtime_ns
            || old.offset != progress.offset || old.tail != progress.tail);
        self.entries.insert(file, progress);
        while self.entries.len() > MAX_FILES {
            if let Some(any) = self.entries.keys().next().cloned() { self.entries.remove(&any); }
        }
    }

    /// One changed listing writes one document, through the existing atomic private-file writer.
    /// This never runs inline on a Tokio worker (and is itself the synchronous FS part of a
    /// blocking harness call). The OpenCode listing may call its adapter inline elsewhere.
    pub fn flush(&mut self) {
        // A working agent grows its log between any two listings. What a stop leaves unsaved is only read again.
        if !self.dirty || self.saved_at.is_some_and(|at| at.elapsed() < SAVE_EVERY) { return; }
        let Some(path) = self.path.clone() else { return };
        self.dirty = false;
        self.saved_at = Some(std::time::Instant::now());
        let data = SavedStore { version: format!("{STORE_FORMAT}:{}", self.shape), entries: &self.entries };
        // Straight to text: thousands of files as a `Value` tree took a hundred megabytes for a moment.
        let Ok(data) = serde_json::value::to_raw_value(&data) else { return };
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move { let _ = awui_core::state::write_json(&path, &data).await; });
        } else if let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
            let _ = runtime.block_on(awui_core::state::write_json(&path, &data));
        }
    }
}

/// Independent large logs fold in four scoped worker lanes. Each worker resumes from one
/// file's previous progress and returns it for the shared store. The original path order is
/// restored before the caller filters and sorts the sessions.
pub fn fold_lines_parallel<S, F>(store: &mut FoldStore<S>, files: Vec<PathBuf>, init: F, entry: impl Fn(&mut S, &str) + Copy + Sync + Send) -> Vec<Option<S>>
where S: Serialize + Clone + Send + Sync, F: Fn() -> S + Copy + Sync + Send {
    if files.len() < 2 { return files.into_iter().map(|file| fold_lines(store, &file, init, entry)).collect(); }
    let mut lanes: [Vec<(usize, PathBuf)>; 4] = Default::default();
    for (index, file) in files.into_iter().enumerate() { lanes[index % 4].push((index, file)); }
    let cached = &*store;
    let mut work = std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for lane in lanes.into_iter().filter(|lane| !lane.is_empty()) {
            jobs.push(scope.spawn(move || {
                lane.into_iter().map(|(index, file)| {
                    let mut entry = entry;
                    if let Some(state) = cached.unchanged(&file, &mut entry) { return (index, file, None, Some(state)); }
                    let mut worker = FoldStore::<S>::new("lane", "lane");
                    if let Some(previous) = cached.entries.get(&file) { worker.entries.insert(file.clone(), previous.clone()); }
                    let result = fold_lines(&mut worker, &file, init, entry);
                    let progress = worker.entries.remove(&file);
                    (index, file, progress, result)
                }).collect::<Vec<_>>()
            }));
        }
        jobs.into_iter().map(|job| job.join().expect("a fold lane panicked")).collect::<Vec<_>>()
    }).into_iter().flatten().collect::<Vec<_>>();
    work.sort_by_key(|(index, _, _, _)| *index);
    for (_index, file, progress, _state) in work.iter_mut() {
        if let Some(progress) = progress.take() { store.set(file.to_path_buf(), progress); }
    }
    work.into_iter().map(|(_, _, _, state)| state).collect()
}
/// Read a session in 1 MiB chunks, handing whole UTF-8 lines to its projection.
/// No transcript is retained here: a complete unterminated final object counts too; a torn one is
/// left to the consumer's JSON parser. One reusable line string bounds file read memory to the record.
pub fn stream_lines(file: &Path, mut entry: impl FnMut(&str)) -> std::io::Result<()> {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::with_capacity(CHUNK_BYTES, open_session(file)?);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 { return Ok(()); }
        if !line.trim().is_empty() { entry(line.trim()); }
    }
}

/// Like stream_lines, but each kept line also reports the byte offset where it starts, so a
/// caller can index a file shallowly (ids and parents only) and re-read just the lines a branch
/// needs, instead of projecting every attempt a fork left behind.
pub fn stream_lines_offset(file: &Path, mut entry: impl FnMut(u64, &str)) -> std::io::Result<()> {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::with_capacity(CHUNK_BYTES, open_session(file)?);
    let mut line = String::new();
    let mut offset: u64 = 0;
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 { return Ok(()); }
        let start = offset;
        offset += read as u64;
        if !line.trim().is_empty() { entry(start, line.trim()); }
    }
}

/// The lines starting at offsets, in the order given; a truncated file line is None.
pub fn read_lines_at(file: &Path, offsets: &[u64]) -> std::io::Result<Vec<Option<String>>> {
    use std::io::{BufRead, Seek, SeekFrom};
    let handle = open_session(file)?;
    let mut out = Vec::with_capacity(offsets.len());
    // One buffered reader serves every seek: seeking it discards the buffer, so a line
    // never reads past its offset into the next, and no per-line allocation is made.
    let mut reader = std::io::BufReader::with_capacity(64 * 1024, handle);
    let mut line = String::new();
    for offset in offsets {
        reader.seek(SeekFrom::Start(*offset))?;
        line.clear();
        if reader.read_line(&mut line)? == 0 { out.push(None); } else { out.push(Some(line.clone())); }
    }
    Ok(out)
}

fn mtime_ns(metadata: &std::fs::Metadata) -> i128 {
    metadata.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i128)
}

/// Fold the whole file on a first or changed-head read; otherwise fold only its suffix.
/// A complete final object without a newline counts in the result but not in saved progress.
pub fn fold_lines<S, F>(store: &mut FoldStore<S>, file: &Path, init: F, mut entry: impl FnMut(&mut S, &str)) -> Option<S>
where S: Serialize + Clone, F: Fn() -> S + Copy {
    if let Some(state) = store.unchanged(file, &mut entry) { return Some(state); }
    let metadata = match file.metadata() {
        Ok(metadata) => metadata,
        Err(_) => { store.remove(file); return None; }
    };
    let size = metadata.len();
    let modified = mtime_ns(&metadata);
    let previous = store.get_cloned(file);
    let result = (|| {
        let mut handle = open_session(file)?;
        let mut head = vec![0; (HEAD_BYTES as u64).min(size) as usize];
        handle.read_exact(&mut head)?;
        // The tail is intentionally re-read: what was a fragment may now be a whole object.
        let resume = previous.as_ref().is_some_and(|old| size > old.offset && old.head.len() <= head.len() && head[..old.head.len()] == old.head);
        let mut state = if resume { previous.as_ref().expect("resume").state.clone() } else { init() };
        let from = if resume { previous.as_ref().expect("resume").offset } else { 0 };
        handle.seek(SeekFrom::Start(from))?;
        let (offset, tail) = scan_lines(&mut handle, from, |text| entry(&mut state, text))?;
        Ok::<_, std::io::Error>(FoldProgress { size, mtime_ns: modified, offset, head, tail, state })
    })();
    match result {
        Ok(progress) => {
            let (tail, cached) = (progress.tail.clone(), progress.state.clone());
            store.set(file.to_path_buf(), progress);
            let mut state = cached;
            push_tail(&mut state, &tail, &mut entry);
            Some(state)
        },
        Err(_) => { store.remove(file); None }
    }
}

/// JSON consumers keep their existing entry reducer; conversion is confined to cold/new lines.
pub fn fold_jsonl_parallel<S, F>(store: &mut FoldStore<S>, files: Vec<PathBuf>, init: F, entry: impl Fn(&mut S, &Value) + Copy + Sync) -> Vec<Option<S>>
where S: Serialize + Clone + Send + Sync, F: Fn() -> S + Copy + Sync + Send {
    fold_lines_parallel(store, files, init, |state, text| {
        if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(text.trim()) { entry(state, &Value::Object(object)); }
    })
}
/// A caller whose entry reducer needs JSON rather than just its header shares the same cache.
pub fn fold_jsonl_file<S, F>(store: &mut FoldStore<S>, file: &Path, init: F, entry: impl Fn(&mut S, &Value) + Copy) -> Option<S>
where S: Serialize + Clone, F: Fn() -> S + Copy {
    fold_lines(store, file, init, |state, text| {
        if serde_json::from_str::<&serde_json::value::RawValue>(text.trim()).is_ok_and(|v| v.get().starts_with('{')) {
            if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(text.trim()) { entry(state, &Value::Object(object)); }
        }
    })
}

/// Compare a cold cached parser to the original whole-line parser in its unit tests.
pub fn fold_jsonl_text<S, F>(text: &str, init: F, entry: impl Fn(&mut S, &Value) + Copy) -> S where F: Fn() -> S + Copy {
    fold_text(text, init, |state, line| {
        if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(line.trim()) { entry(state, &Value::Object(object)); }
    })
}

/// Borrowed parsing has its own no-copy whole-text comparison.
pub fn fold_text<S, F>(text: &str, init: F, mut entry: impl FnMut(&mut S, &str)) -> S where F: Fn() -> S + Copy {
    let mut state = init();
    for line in text.lines() { if !line.trim().is_empty() { entry(&mut state, line.trim()); } }
    state
}

fn push_tail<S>(state: &mut S, tail: &[u8], entry: &mut impl FnMut(&mut S, &str)) {
    if let Ok(text) = std::str::from_utf8(tail)
        && serde_json::from_str::<&serde_json::value::RawValue>(text.trim()).is_ok_and(|v| v.get().starts_with('{'))
    { entry(state, text.trim()); }
}


/// Decode only whole lines, so a multibyte character across a chunk edge is safe.
fn scan_lines(file: &mut std::fs::File, from: u64, mut entry: impl FnMut(&str)) -> std::io::Result<(u64, Vec<u8>)> {
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    let mut carry = Vec::new();
    let mut position = from;
    let mut end = from;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 { break; }
        position += read as u64;
        let chunk_start = position - read as u64;
        let mut start = 0;
        for (index, _) in buffer[..read].iter().enumerate().filter(|(_, ch)| **ch == b'\n') {
            carry.extend_from_slice(&buffer[start..index]);
            if let Ok(text) = std::str::from_utf8(&carry)
                && !text.trim().is_empty()
                && serde_json::from_str::<&serde_json::value::RawValue>(text.trim()).is_ok_and(|v| v.get().starts_with('{'))
            { entry(text.trim()); }
            carry.clear();
            end = chunk_start + index as u64 + 1;
            start = index + 1;
        }
        carry.extend_from_slice(&buffer[start..read]);
    }
    // Kept with the file's progress: without this every session holds a buffer as long as its longest line, pictures and all.
    carry.shrink_to_fit();
    Ok((end, carry))
}

/// Production opens a harness session only read-only. A test counts calls in its private directory.
fn open_session(file: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(test)] tests::note_opened(file);
    std::fs::File::open(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::Mutex;

    static READ_LOCK: Mutex<()> = Mutex::new(());
    static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    fn opened() -> Vec<PathBuf> { OPENED.lock().unwrap_or_else(|error| error.into_inner()).clone().into_iter().filter(|path| path.to_string_lossy().contains("awui-fold-list-")).collect() }
    pub(super) fn note_opened(file: &Path) { OPENED.lock().unwrap_or_else(|error| error.into_inner()).push(file.to_path_buf()); }

    #[test]
    fn appended_lines_change_a_listing_and_an_untouched_file_is_not_read() {
        let _guard = READ_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let dir = std::env::temp_dir().join(format!("awui-fold-list-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let project = dir.join("alpha");
        std::fs::create_dir(&project).unwrap();
        let a = project.join("a.jsonl");
        let b = project.join("b.jsonl");
        let entry = |at| format!("{{\"type\":\"user\",\"sessionId\":\"s\",\"cwd\":\"/w/alpha\",\"timestamp\":\"{at}\",\"message\":{{\"role\":\"user\",\"content\":\"first prompt\"}}}}\n");
        std::fs::write(&a, entry("2026-12-06T10:00:00.000Z")).unwrap();
        std::fs::write(&b, entry("2026-12-06T10:00:00.000Z")).unwrap();
        let roots = [PathBuf::from("/w/alpha")];
        let mut cache = crate::jsonl::FoldStore::new("test", crate::claude_sessions::META_FOLD_SHAPE);
        cache.bind(&dir);
        OPENED.lock().unwrap().clear();
        let cold = crate::claude_sessions::list_recent_sessions(&mut cache, &dir, &roots, 10);
        assert_eq!(cold.len(), 2);
        let initial = opened();
        assert_eq!(initial.len(), 2);
        assert!(initial.contains(&a) && initial.contains(&b));
        cache.flush();
        OPENED.lock().unwrap().clear();
        assert_eq!(crate::claude_sessions::list_recent_sessions(&mut cache, &dir, &roots, 10), cold);
        assert!(opened().is_empty(), "both unchanged files were supplied by the stat hit");
        let appended = format!("{{\"type\":\"user\",\"sessionId\":\"s\",\"cwd\":\"/w/alpha\",\"timestamp\":\"2026-12-06T10:00:01.000Z\",\"message\":{{\"role\":\"user\",\"content\":\"next\"}}}}\n");
        std::fs::OpenOptions::new().append(true).open(&a).unwrap().write_all(appended.as_bytes()).unwrap();
        let changed = crate::claude_sessions::list_recent_sessions(&mut cache, &dir, &roots, 10);
        assert_eq!(changed[0].updated_at, Some(1_796_551_201_000));
        assert_eq!(opened(), vec![a.clone()], "only the appended session was read");
        assert_ne!(cold.iter().map(|row| row.updated_at).max(), changed.iter().map(|row| row.updated_at).max());
        assert_eq!(cache.get(&a).map(|p| p.offset), Some(std::fs::metadata(&a).unwrap().len()));
        cache.saved_at = None; // as if the half minute between saves had passed
        cache.flush();
        OPENED.lock().unwrap().clear();
        let mut restored = crate::jsonl::FoldStore::new("test", crate::claude_sessions::META_FOLD_SHAPE);
        restored.bind(&dir);
        assert_eq!(crate::claude_sessions::list_recent_sessions(&mut restored, &dir, &roots, 10), changed);
        assert!(opened().is_empty(), "progress loaded through the state writer, without opening a session");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_complete_unterminated_tail_is_not_double_counted() {
        let dir = std::env::temp_dir().join(format!("awui-fold-tail-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("tail.jsonl");
        std::fs::write(&file, "{}\n{\"hello\":\"tail\"}").unwrap();
        let mut cache = FoldStore::new("tail", "count");
        let count = |state: &mut usize, _: &Value| *state += 1;
        assert_eq!(fold_jsonl_file(&mut cache, &file, || 0_usize, count), Some(2));
        assert_eq!(cache.get(&file).map(|p| p.offset), Some(3));
        std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"\n").unwrap();
        assert_eq!(fold_jsonl_file(&mut cache, &file, || 0_usize, count), Some(2));
        assert_eq!(cache.get(&file).map(|p| p.offset), Some(std::fs::metadata(&file).unwrap().len()));
        assert!(cache.get(&file).unwrap().tail.capacity() < 64, "a kept file holds no line buffer");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saved_progress_comes_back_byte_for_byte() {
        let dir = std::env::temp_dir().join(format!("awui-fold-saved-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("log.jsonl");
        // The head's cut falls inside a two-byte character, and the tail is one.
        std::fs::write(&file, format!("{{\"ab\":\"{}\"}}\n{{\"b\":\"\u{e9}", "\u{e9}".repeat(400))).unwrap();
        let count = |state: &mut usize, _: &Value| *state += 1;
        let mut cache = FoldStore::new("saved", "count");
        cache.bind(&dir);
        assert_eq!(fold_jsonl_file(&mut cache, &file, || 0_usize, count), Some(1));
        cache.flush();
        let mut again = FoldStore::<usize>::new("saved", "count");
        again.bind(&dir);
        let (was, is) = (cache.get(&file).unwrap(), again.get(&file).expect("the saved entry loads"));
        assert!(std::str::from_utf8(&was.head).is_err(), "the head ends inside a character");
        assert_eq!((&was.head, &was.tail, was.offset, was.state), (&is.head, &is.tail, is.offset, is.state));
        let _ = std::fs::remove_dir_all(dir);
    }
}
