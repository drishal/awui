// Review threads: comments pinned to a chat's diff lines, kept in the state folder for
// every device (`src/server/review-threads.ts`).
//
// A thread is the record that a review happened, so it outlives the chat being open and is
// removed only when someone deletes it. The bound prunes a chat's oldest *resolved* thread,
// never an open one: losing an unanswered question would be losing work.
//
// An anchor carries the line's text and the hash of that text, so nothing here needs the
// diffs themselves — a client follows a pin by finding its hash at another line
// (`shared/review.ts`). Loading validates every field and drops what is not a thread: a
// hand-edited file loses the broken rows, not the file.
//
// Writing is synchronous and atomic, as the session marks are: a comment is rare, and a
// spawned write would race the previous one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Value, json};

/// A chat holds at most this many threads; the oldest resolved one goes first.
const MAX_REVIEW_THREADS_PER_CHAT: usize = 200;
/// A thread holds at most this many notes.
const MAX_REVIEW_NOTES_PER_THREAD: usize = 50;
/// The line text an anchor carries: one tool-diff line, as the diff bounds it.
const MAX_REVIEW_LINE_CHARS: usize = 400;
/// Moves one reconciliation pass may carry.
const MAX_REANCHOR_MOVES: usize = 200;

/// A refusal the routes turn into an answer: a taken pin, a full chat, a full thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewProblem {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

fn problem(status: u16, code: &'static str, message: impl Into<String>) -> ReviewProblem {
    ReviewProblem {
        status,
        code,
        message: message.into(),
    }
}

/// Where a comment is pinned: a file, a side, a line, and the hash of that line's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewAnchor {
    pub path: String,
    pub side: String,
    pub line: Option<u32>,
    pub hash: String,
    pub text: String,
}

impl ReviewAnchor {
    fn to_json(&self) -> Value {
        json!({
            "path": self.path,
            "side": self.side,
            "line": self.line,
            "hash": self.hash,
            "text": self.text,
        })
    }

    /// A stored anchor, kept only when every field still validates.
    fn from_json(raw: &Value) -> Option<Self> {
        let path = raw.get("path")?.as_str()?.to_string();
        if path.is_empty() || path.len() > 1024 {
            return None;
        }
        // A pin names a file inside the project: never absolute, never climbing out.
        if path.starts_with('/') || path.split('/').any(|part| part == "..") {
            return None;
        }
        let side = raw.get("side")?.as_str()?.to_string();
        if !matches!(side.as_str(), "add" | "del" | "ctx") {
            return None;
        }
        let line = match raw.get("line") {
            None | Some(Value::Null) => None,
            Some(value) => Some(u32::try_from(value.as_u64()?).ok().filter(|n| (1..=1_000_000).contains(n))?),
        };
        let hash = raw.get("hash")?.as_str()?.to_string();
        if hash.len() != 8 || !hash.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
            return None;
        }
        let text = raw.get("text")?.as_str()?.to_string();
        if text.chars().count() > MAX_REVIEW_LINE_CHARS {
            return None;
        }
        Some(ReviewAnchor {
            path,
            side,
            line,
            hash,
            text,
        })
    }
}

/// One comment in a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewNote {
    pub id: String,
    pub text: String,
    pub at: i64,
}

impl ReviewNote {
    fn to_json(&self) -> Value {
        json!({ "id": self.id, "text": self.text, "at": self.at })
    }

    fn from_json(raw: &Value) -> Option<Self> {
        Some(ReviewNote {
            id: raw.get("id")?.as_str()?.to_string(),
            text: raw.get("text")?.as_str()?.to_string(),
            at: raw.get("at")?.as_i64()?,
        })
    }
}

/// A pinned conversation about one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewThread {
    pub id: String,
    pub chat_id: String,
    pub anchor: ReviewAnchor,
    pub notes: Vec<ReviewNote>,
    pub status: &'static str,
    pub resolved_at: Option<i64>,
    pub last_sent_at: Option<i64>,
    pub created_at: i64,
}

impl ReviewThread {
    pub fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        out.insert("id".into(), json!(self.id));
        out.insert("chatId".into(), json!(self.chat_id));
        out.insert("anchor".into(), self.anchor.to_json());
        out.insert("notes".into(), Value::Array(self.notes.iter().map(ReviewNote::to_json).collect()));
        out.insert("status".into(), json!(self.status));
        out.insert("createdAt".into(), json!(self.created_at));
        if let Some(at) = self.resolved_at {
            out.insert("resolvedAt".into(), json!(at));
        }
        if let Some(at) = self.last_sent_at {
            out.insert("lastSentAt".into(), json!(at));
        }
        Value::Object(out)
    }

    /// A thread from the state file, or `None` when it is not one. A thread with nothing
    /// to say is not a thread.
    fn from_json(chat_id: &str, raw: &Value) -> Option<Self> {
        let anchor = ReviewAnchor::from_json(raw.get("anchor")?)?;
        let notes: Vec<ReviewNote> = raw
            .get("notes")?
            .as_array()?
            .iter()
            .take(MAX_REVIEW_NOTES_PER_THREAD)
            .filter_map(ReviewNote::from_json)
            .collect();
        if notes.is_empty() {
            return None;
        }
        let status = match raw.get("status")?.as_str()? {
            "open" => "open",
            "resolved" => "resolved",
            _ => return None,
        };
        let id = raw.get("id")?.as_str()?.to_string();
        if id.is_empty() {
            return None;
        }
        Some(ReviewThread {
            id,
            chat_id: chat_id.to_string(),
            anchor,
            notes,
            status,
            resolved_at: raw.get("resolvedAt").and_then(Value::as_i64),
            last_sent_at: raw.get("lastSentAt").and_then(Value::as_i64),
            created_at: raw.get("createdAt")?.as_i64()?,
        })
    }
}

fn same_pin(a: &ReviewAnchor, b: &ReviewAnchor) -> bool {
    a.path == b.path && a.side == b.side && a.line == b.line && a.hash == b.hash
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn new_id() -> String {
    awui_harness::chats::uuid_v4()
}

/// Every chat's threads, and the file they live in.
#[derive(Debug)]
pub struct ReviewThreads {
    by_chat: Mutex<BTreeMap<String, Vec<ReviewThread>>>,
    file: Option<PathBuf>,
}

impl ReviewThreads {
    pub fn in_memory() -> Self {
        Self {
            by_chat: Mutex::new(BTreeMap::new()),
            file: None,
        }
    }

    /// Open the store in a state folder, keeping every row that is still a thread.
    pub fn open(state_dir: &std::path::Path) -> Self {
        let file = state_dir.join("review-threads.json");
        let mut by_chat: BTreeMap<String, Vec<ReviewThread>> = BTreeMap::new();
        if let Ok(text) = std::fs::read_to_string(&file)
            && let Ok(Value::Object(rows)) = serde_json::from_str::<Value>(&text)
        {
            for (chat_id, list) in rows {
                let Some(list) = list.as_array() else { continue };
                let mut threads: Vec<ReviewThread> = list
                    .iter()
                    .filter_map(|raw| ReviewThread::from_json(&chat_id, raw))
                    .collect();
                if threads.len() > MAX_REVIEW_THREADS_PER_CHAT {
                    let excess = threads.len() - MAX_REVIEW_THREADS_PER_CHAT;
                    threads.drain(..excess);
                }
                if !threads.is_empty() {
                    by_chat.insert(chat_id, threads);
                }
            }
        }
        Self {
            by_chat: Mutex::new(by_chat),
            file: Some(file),
        }
    }

    /// A chat's threads, newest first.
    pub fn list(&self, chat_id: &str) -> Vec<ReviewThread> {
        let threads = self.by_chat.lock().ok();
        let mut rows = threads
            .as_ref()
            .and_then(|store| store.get(chat_id).cloned())
            .unwrap_or_default();
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        rows
    }

    pub fn thread(&self, chat_id: &str, thread_id: &str) -> Option<ReviewThread> {
        self.by_chat
            .lock()
            .ok()?
            .get(chat_id)?
            .iter()
            .find(|thread| thread.id == thread_id)
            .cloned()
    }

    /// A new thread on a line, refused when that line's pin is already open or the chat is
    /// full of threads whose only eviction could be an open one.
    pub fn create(&self, chat_id: &str, anchor: ReviewAnchor, text: String) -> Result<ReviewThread, ReviewProblem> {
        let mut store = self.by_chat.lock().map_err(|_| problem(500, "store_failed", "The review store is unavailable"))?;
        let threads = store.entry(chat_id.to_string()).or_default();
        if threads
            .iter()
            .any(|thread| thread.status == "open" && same_pin(&thread.anchor, &anchor))
        {
            return Err(problem(409, "duplicate", "That line already has an open comment"));
        }
        if threads.len() >= MAX_REVIEW_THREADS_PER_CHAT {
            let oldest_resolved = threads
                .iter()
                .enumerate()
                .filter(|(_, thread)| thread.status == "resolved")
                .min_by_key(|(_, thread)| thread.created_at)
                .map(|(at, _)| at);
            match oldest_resolved {
                Some(at) => {
                    threads.remove(at);
                }
                None => {
                    return Err(problem(
                        409,
                        "thread_limit",
                        format!("This chat has {MAX_REVIEW_THREADS_PER_CHAT} comment threads; delete one first"),
                    ));
                }
            }
        }
        let now = now_ms();
        let thread = ReviewThread {
            id: new_id(),
            chat_id: chat_id.to_string(),
            anchor,
            notes: vec![ReviewNote {
                id: new_id(),
                text,
                at: now,
            }],
            status: "open",
            resolved_at: None,
            last_sent_at: None,
            created_at: now,
        };
        threads.push(thread.clone());
        drop(store);
        self.save();
        Ok(thread)
    }

    pub fn add_note(&self, chat_id: &str, thread_id: &str, text: String) -> Result<ReviewThread, ReviewProblem> {
        let mut store = self.by_chat.lock().map_err(|_| problem(500, "store_failed", "The review store is unavailable"))?;
        let thread = store
            .get_mut(chat_id)
            .and_then(|threads| threads.iter_mut().find(|thread| thread.id == thread_id))
            .ok_or_else(|| problem(404, "no_thread", "No such comment thread"))?;
        if thread.notes.len() >= MAX_REVIEW_NOTES_PER_THREAD {
            return Err(problem(
                409,
                "note_limit",
                format!("A thread holds {MAX_REVIEW_NOTES_PER_THREAD} notes; start another on the line"),
            ));
        }
        thread.notes.push(ReviewNote {
            id: new_id(),
            text,
            at: now_ms(),
        });
        let out = thread.clone();
        drop(store);
        self.save();
        Ok(out)
    }

    /// Resolve or reopen. The timestamp follows the status, and repeating a status writes
    /// nothing: a client that re-sends its state must not look like an edit.
    pub fn set_status(&self, chat_id: &str, thread_id: &str, status: &str) -> Result<ReviewThread, ReviewProblem> {
        let mut store = self.by_chat.lock().map_err(|_| problem(500, "store_failed", "The review store is unavailable"))?;
        let thread = store
            .get_mut(chat_id)
            .and_then(|threads| threads.iter_mut().find(|thread| thread.id == thread_id))
            .ok_or_else(|| problem(404, "no_thread", "No such comment thread"))?;
        let next = if status == "resolved" { "resolved" } else { "open" };
        if thread.status != next {
            thread.status = next;
            thread.resolved_at = (next == "resolved").then(now_ms);
            let out = thread.clone();
            drop(store);
            self.save();
            return Ok(out);
        }
        Ok(thread.clone())
    }

    /// Follow pins to the lines a client found them on. A removed line's pin keeps its
    /// numbering: there is no new place to move it to.
    pub fn move_pins(&self, chat_id: &str, moves: &[(String, u32)]) -> usize {
        let Ok(mut store) = self.by_chat.lock() else { return 0 };
        let Some(threads) = store.get_mut(chat_id) else { return 0 };
        let mut moved = 0;
        for (id, line) in moves.iter().take(MAX_REANCHOR_MOVES) {
            let Some(thread) = threads.iter_mut().find(|thread| thread.id == *id) else { continue };
            if thread.anchor.side == "del" || thread.anchor.line == Some(*line) {
                continue;
            }
            thread.anchor.line = Some(*line);
            moved += 1;
        }
        if moved > 0 {
            drop(store);
            self.save();
        }
        moved
    }

    pub fn remove(&self, chat_id: &str, thread_id: &str) -> bool {
        let Ok(mut store) = self.by_chat.lock() else { return false };
        let Some(threads) = store.get_mut(chat_id) else { return false };
        let before = threads.len();
        threads.retain(|thread| thread.id != thread_id);
        let removed = threads.len() != before;
        if threads.is_empty() {
            store.remove(chat_id);
        }
        drop(store);
        if removed {
            self.save();
        }
        removed
    }

    /// The batch just went to an agent: what it carried is marked in the same write.
    pub fn mark_sent(&self, chat_id: &str, ids: &[String], at: i64) {
        let Ok(mut store) = self.by_chat.lock() else { return };
        let Some(threads) = store.get_mut(chat_id) else { return };
        let mut changed = false;
        for thread in threads {
            if ids.contains(&thread.id) {
                thread.last_sent_at = Some(at);
                changed = true;
            }
        }
        if changed {
            drop(store);
            self.save();
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let Ok(store) = self.by_chat.lock() else { return };
        let rows: serde_json::Map<String, Value> = store
            .iter()
            .map(|(chat_id, threads)| {
                (
                    chat_id.clone(),
                    Value::Array(threads.iter().map(ReviewThread::to_json).collect()),
                )
            })
            .collect();
        let Ok(text) = serde_json::to_string(&Value::Object(rows)) else {
            return;
        };
        let Some(parent) = file.parent() else { return };
        let _ = std::fs::create_dir_all(parent);
        let tmp = file.with_extension(format!("{}.tmp", rand::random::<u64>()));
        #[cfg(unix)]
        let written = {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)
                .and_then(|mut created| created.write_all(text.as_bytes()))
        };
        #[cfg(not(unix))]
        let written = std::fs::write(&tmp, text.as_bytes());
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, file);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// The sign a pinned line wears in the prompt: an addition, a removal, or context.
fn sign_of(side: &str) -> &'static str {
    match side {
        "add" => "+",
        "del" => "-",
        _ => " ",
    }
}

/// Where a pin sits, in words: a line, or a removed line, or a file with no line.
fn anchor_where(anchor: &ReviewAnchor) -> String {
    match (anchor.side.as_str(), anchor.line) {
        ("del", Some(line)) => format!("{} (removed line {line})", anchor.path),
        (_, Some(line)) => format!("{}:{line}", anchor.path),
        _ => anchor.path.clone(),
    }
}

/// Every open thread of this chat as one prompt, in reading order, with what each says.
///
/// A stale pin says the line has changed since the comment was written, which is the one
/// thing a reader must not be misled about. Resolved threads are left out and counted, so
/// the agent knows the batch is not the whole conversation.
pub fn batch_prompt(threads: &[ReviewThread], stale: &[String]) -> String {
    let mut open: Vec<&ReviewThread> = threads.iter().filter(|thread| thread.status == "open").collect();
    open.sort_by(|a, b| {
        a.anchor
            .path
            .cmp(&b.anchor.path)
            .then_with(|| a.anchor.line.unwrap_or(0).cmp(&b.anchor.line.unwrap_or(0)))
    });
    let parts: Vec<String> = open
        .iter()
        .enumerate()
        .map(|(i, thread)| {
            let changed = if stale.contains(&thread.id) {
                " — the line has since changed"
            } else {
                ""
            };
            let notes = thread
                .notes
                .iter()
                .map(|note| format!("   {}", note.text.trim()))
                .collect::<Vec<_>>()
                .join("\n");
            format!(
                "{}. {}{changed}\n    {} {}\n{notes}",
                i + 1,
                anchor_where(&thread.anchor),
                sign_of(&thread.anchor.side),
                thread.anchor.text
            )
        })
        .collect();
    let resolved = threads.iter().filter(|thread| thread.status == "resolved").count();
    let footer = format!(
        "{count} open thread{sent} sent{also}",
        count = open.len(),
        sent = if open.len() == 1 { "" } else { "s" },
        also = if resolved > 0 {
            format!(
                "; {resolved} resolved thread{} not included",
                if resolved == 1 { "" } else { "s" }
            )
        } else {
            String::new()
        }
    );
    format!(
        "Review comments on your changes:\n\n{}\n\n({footer})",
        parts.join("\n\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(path: &str, line: u32, hash: &str) -> ReviewAnchor {
        anchor_on("add", path, line, hash)
    }

    fn anchor_on(side: &str, path: &str, line: u32, hash: &str) -> ReviewAnchor {
        ReviewAnchor {
            path: path.to_string(),
            side: side.to_string(),
            line: Some(line),
            hash: hash.to_string(),
            text: "a line".to_string(),
        }
    }

    #[test]
    fn a_new_thread_holds_its_first_note_and_lists_newest_first() {
        let store = ReviewThreads::in_memory();
        let first = store.create("c", anchor("a.ts", 1, "00001505"), "one".into()).expect("a thread");
        std::thread::sleep(std::time::Duration::from_millis(2));
        let second = store.create("c", anchor("a.ts", 2, "00001505"), "two".into()).expect("a thread");
        assert_eq!(first.notes.len(), 1);
        assert_eq!(first.status, "open");
        let listed = store.list("c");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, second.id, "newest first");
    }

    #[test]
    fn the_same_pin_cannot_be_opened_twice() {
        let store = ReviewThreads::in_memory();
        store.create("c", anchor("a.ts", 4, "00001505"), "first".into()).unwrap();
        let refusal = store.create("c", anchor("a.ts", 4, "00001505"), "again".into()).unwrap_err();
        assert_eq!((refusal.status, refusal.code), (409, "duplicate"));
        // A different line, or the same line after a resolve, is a new thread.
        store.create("c", anchor("a.ts", 5, "00001505"), "elsewhere".into()).unwrap();
        let open = store.list("c");
        assert_eq!(open.len(), 2);
    }

    #[test]
    fn a_resolved_thread_can_be_pinned_again() {
        let store = ReviewThreads::in_memory();
        let thread = store.create("c", anchor("a.ts", 4, "00001505"), "first".into()).unwrap();
        store.set_status("c", &thread.id, "resolved").unwrap();
        let again = store.create("c", anchor("a.ts", 4, "00001505"), "second".into());
        assert!(again.is_ok(), "the pin is free once it is resolved");
    }

    #[test]
    fn a_note_is_bounded_and_an_unknown_thread_is_not_found() {
        let store = ReviewThreads::in_memory();
        let thread = store.create("c", anchor("a.ts", 1, "00001505"), "first".into()).unwrap();
        for n in 0..MAX_REVIEW_NOTES_PER_THREAD - 1 {
            store.add_note("c", &thread.id, format!("note {n}")).expect("a note");
        }
        let refusal = store.add_note("c", &thread.id, "one too many".into()).unwrap_err();
        assert_eq!((refusal.status, refusal.code), (409, "note_limit"));
        let missing = store.add_note("c", "nope", "text".into()).unwrap_err();
        assert_eq!((missing.status, missing.code), (404, "no_thread"));
    }

    #[test]
    fn resolving_stamps_the_time_and_repeating_it_changes_nothing() {
        let store = ReviewThreads::in_memory();
        let thread = store.create("c", anchor("a.ts", 1, "00001505"), "first".into()).unwrap();
        let resolved = store.set_status("c", &thread.id, "resolved").unwrap();
        assert!(resolved.resolved_at.is_some());
        let again = store.set_status("c", &thread.id, "resolved").unwrap();
        assert_eq!(again.resolved_at, resolved.resolved_at, "a repeat writes nothing");
        let reopened = store.set_status("c", &thread.id, "open").unwrap();
        assert!(reopened.resolved_at.is_none(), "reopening clears the stamp");
    }

    #[test]
    fn a_pin_follows_its_line_but_a_removed_line_keeps_its_number() {
        let store = ReviewThreads::in_memory();
        let moved = store.create("c", anchor("a.ts", 10, "00001505"), "first".into()).unwrap();
        // A pin on a removed line has no new place to move to: the line is not in the new file.
        let deleted = store
            .create("c", anchor_on("del", "a.ts", 20, "00001506"), "second".into())
            .unwrap();
        let count = store.move_pins(
            "c",
            &[(moved.id.clone(), 12), (deleted.id.clone(), 22)],
        );
        assert_eq!(count, 1, "only the line-side pin moved");
        assert_eq!(store.thread("c", &moved.id).unwrap().anchor.line, Some(12));
    }

    #[test]
    fn removing_the_last_thread_forgets_the_chat() {
        let store = ReviewThreads::in_memory();
        let thread = store.create("c", anchor("a.ts", 1, "00001505"), "first".into()).unwrap();
        assert!(store.remove("c", &thread.id));
        assert!(store.list("c").is_empty());
        assert!(!store.remove("c", &thread.id), "removing it twice is not a second removal");
        assert!(!store.remove("other", "anything"));
    }

    #[test]
    fn a_full_chat_prunes_a_resolved_thread_before_it_refuses() {
        let store = ReviewThreads::in_memory();
        let mut first = None;
        for n in 0..MAX_REVIEW_THREADS_PER_CHAT {
            let thread = store
                .create("c", anchor("a.ts", n as u32 + 1, "00001505"), format!("note {n}"))
                .expect("a thread");
            if n == 0 {
                store.set_status("c", &thread.id, "resolved").unwrap();
                first = Some(thread.id);
            }
        }
        // One more: the oldest resolved thread makes room, and nothing open is lost.
        store.create("c", anchor("a.ts", 99_999, "00001505"), "one more".into()).expect("room was made");
        assert!(store.thread("c", first.as_ref().unwrap()).is_none(), "the resolved one went");
        assert_eq!(store.list("c").len(), MAX_REVIEW_THREADS_PER_CHAT);
    }

    #[test]
    fn the_batch_prompt_reads_in_file_and_line_order() {
        let store = ReviewThreads::in_memory();
        let later = store
            .create("c", anchor("b.ts", 2, "00001505"), "second file".into())
            .unwrap();
        let deeper = store
            .create("c", anchor("a.ts", 9, "00001505"), "later line".into())
            .unwrap();
        let earlier = store
            .create("c", anchor("a.ts", 3, "00001505"), "earlier line".into())
            .unwrap();
        let prompt = batch_prompt(&store.list("c"), &[]);
        let at = |needle: &str| prompt.find(needle).unwrap_or_else(|| panic!("{needle} in {prompt}"));
        assert!(at("a.ts:3") < at("a.ts:9"), "a file's lines read in order");
        assert!(at("a.ts:9") < at("b.ts:2"), "files read in name order");
        assert!(prompt.contains("1. a.ts:3"));
        assert!(prompt.contains("    + a line"), "a pin shows its sign and text: {prompt}");
        // The three pins are all there, and the footer counts them.
        assert!(prompt.ends_with("(3 open threads sent)"), "{prompt}");
        let _ = (later, deeper, earlier);
    }

    #[test]
    fn a_removed_line_says_so_and_a_stale_pin_warns() {
        let store = ReviewThreads::in_memory();
        let removed = store
            .create("c", anchor_on("del", "a.ts", 7, "00001505"), "why gone".into())
            .unwrap();
        let prompt = batch_prompt(&store.list("c"), &[]);
        assert!(prompt.contains("a.ts (removed line 7)"), "{prompt}");
        assert!(prompt.contains("    - a line"), "a removal wears a minus: {prompt}");
        // A pin whose line changed since is not presented as still true.
        let stale = batch_prompt(&store.list("c"), &[removed.id.clone()]);
        assert!(stale.contains("— the line has since changed"), "{stale}");
    }

    #[test]
    fn resolved_threads_are_left_out_and_counted() {
        let store = ReviewThreads::in_memory();
        let open = store.create("c", anchor("a.ts", 1, "00001505"), "open".into()).unwrap();
        let done = store.create("c", anchor("a.ts", 2, "00001505"), "done".into()).unwrap();
        store.set_status("c", &done.id, "resolved").unwrap();
        let prompt = batch_prompt(&store.list("c"), &[]);
        assert!(prompt.contains("open"));
        assert!(!prompt.contains("   done"), "a resolved note is not sent: {prompt}");
        assert!(
            prompt.ends_with("(1 open thread sent; 1 resolved thread not included)"),
            "{prompt}"
        );
        let _ = open;
    }

    /// The reference's own prompts, generated by `tests/unit/tool-diff-fixtures.test.ts`.
    #[test]
    fn the_batch_prompt_matches_the_reference_case_for_case() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests/fixtures/tool-diff/prompts.json");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("the fixture at {} must be readable: {error}", path.display())
        });
        let cases: Vec<Value> = serde_json::from_str(&text).expect("the fixture is JSON");
        assert!(!cases.is_empty());
        for case in &cases {
            let name = case["name"].as_str().unwrap_or("?");
            let want = case["prompt"].as_str().unwrap_or("");
            let threads = threads_for(name);
            let stale: Vec<String> = if name == "stale" {
                vec!["t1".to_string()]
            } else {
                Vec::new()
            };
            assert_eq!(batch_prompt(&threads, &stale), want, "{name}");
        }
    }

    /// The pins each fixture case was generated from.
    fn threads_for(name: &str) -> Vec<ReviewThread> {
        let thread = |id: &str, path: &str, side: &str, line: Option<u32>, text: &str, status: &'static str| ReviewThread {
            id: id.to_string(),
            chat_id: "c".to_string(),
            anchor: ReviewAnchor {
                path: path.to_string(),
                side: side.to_string(),
                line,
                hash: "00001505".to_string(),
                text: text.to_string(),
            },
            notes: vec![ReviewNote {
                id: "n1".to_string(),
                text: "please fix".to_string(),
                at: 1,
            }],
            status,
            resolved_at: None,
            last_sent_at: None,
            created_at: 1,
        };
        match name {
            "one-add" => vec![thread("t1", "a.ts", "add", Some(3), "const a = 1;", "open")],
            "removed-line" => vec![thread("t1", "a.ts", "del", Some(7), "gone", "open")],
            "no-line" => vec![thread("t1", "a.ts", "ctx", None, "ctx", "open")],
            "stale" => vec![thread("t1", "a.ts", "add", Some(3), "const a = 1;", "open")],
            "order-and-counts" => vec![
                thread("t2", "b.ts", "add", Some(2), "b", "open"),
                thread("t3", "a.ts", "add", Some(9), "later", "open"),
                thread("t1", "a.ts", "add", Some(3), "first", "open"),
                thread("t4", "a.ts", "add", Some(4), "done", "resolved"),
            ],
            other => panic!("no pins recorded for fixture case {other}"),
        }
    }

    #[test]
    fn a_stored_row_is_kept_only_when_it_is_still_a_thread() {
        let store = ReviewThreads::in_memory();
        let thread = store.create("c", anchor("a.ts", 1, "00001505"), "first".into()).unwrap();
        let row = thread.to_json();
        assert_eq!(ReviewThread::from_json("c", &row), Some(thread.clone()));
        // A pin that climbs out of the project is not a pin.
        let mut escaping = row.clone();
        escaping["anchor"]["path"] = json!("../outside.ts");
        assert!(ReviewThread::from_json("c", &escaping).is_none());
        let mut absolute = row.clone();
        absolute["anchor"]["path"] = json!("/etc/passwd");
        assert!(ReviewThread::from_json("c", &absolute).is_none());
        // A thread with nothing to say is not a thread.
        let mut empty = row.clone();
        empty["notes"] = json!([]);
        assert!(ReviewThread::from_json("c", &empty).is_none());
        // A hash that is not the shape the gutter compares is not one.
        let mut bad_hash = row;
        bad_hash["anchor"]["hash"] = json!("NOTAHASH");
        assert!(ReviewThread::from_json("c", &bad_hash).is_none());
    }
}
