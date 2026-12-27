//! The store over one memory book: pi-book's lock, atomic writes, backups, and
//! INDEX regeneration, plus awui's own bounded change log for undo. Every
//! mutation holds `.write.lock` across the whole read-modify-write and records
//! the previous file text under the same lock; undo restores it only while the
//! file still holds the exact post-edit bytes.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::book::{Appendix, Book, Chapter, Scope};
use super::privacy::{looks_secret, redact};
use super::book::JournalEntry;
use super::capture::expired_digests;
use super::text::{apply_ops_in, clean_fact, kebab, today, Applied, Op, MAX_APPENDIX, MAX_OPS, MAX_SUMMARY};

pub const MAX_BOOK_REL: usize = 200;
pub const MAX_CHANGES: usize = 20;
pub const MAX_CHANGE_TEXT: usize = 64 * 1024;
pub const MAX_CHAPTER_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    pub code: &'static str,
    pub message: String,
    pub status: u16,
}

impl StoreError {
    pub fn new(code: &'static str, message: impl Into<String>, status: u16) -> Self {
        Self { code, message: message.into(), status }
    }
}
impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for StoreError {}

/// One undoable change. The state file is shared with the TypeScript server,
/// so the JSON keys are camelCase; `root` is stored only and never sent to a client.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredChange {
    pub id: String,
    pub at: i64,
    pub kind: String,
    pub rel: String,
    pub note: String,
    pub undone: bool,
    pub prev_text: Option<String>,
    pub post_hash: String,
    #[serde(default)]
    pub root: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangeFile {
    #[serde(default)]
    changes: Vec<StoredChange>,
}

/// A valid `rel`: one of the book's chapter, appendix or index shapes.
pub fn valid_rel(rel: &str) -> bool {
    if rel.is_empty() || rel.len() > MAX_BOOK_REL || rel.contains('\0') || rel.contains("..") {
        return false;
    }
    if rel == "INDEX.md" {
        return true;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    let valid_file = |name: &str| !name.is_empty() && name.ends_with(".md") && name[..name.len() - 3].chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let valid_project = |id: &str| !id.is_empty() && id.len() <= 48 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    match parts.as_slice() {
        ["user", file] => valid_file(file),
        ["user", "appendix", file] => valid_file(file),
        ["projects", project, file] => valid_project(project) && valid_file(file),
        ["projects", project, "appendix", file] => valid_project(project) && valid_file(file),
        _ => false,
    }
}

/// True when rel names a chapter (not an appendix or the index).
pub fn is_chapter_rel(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    match parts.as_slice() {
        ["user", file] => file.ends_with(".md"),
        ["projects", project, file] => !project.is_empty() && file.ends_with(".md"),
        _ => false,
    }
}

/// Confine a book-relative path to the root through realpath: `..`, absolute paths and links out refuse.
pub fn confine(root: &Path, rel: &str) -> Result<PathBuf, StoreError> {
    if !valid_rel(rel) {
        return Err(StoreError::new("bad_rel", "Not a valid book path", 400));
    }
    let real_root = dunce::canonicalize(root).map_err(|_| StoreError::new("bad_root", "The book directory is missing", 500))?;
    let abs = real_root.join(rel);
    let mut cursor = abs.clone();
    loop {
        if let Ok(real) = dunce::canonicalize(&cursor) {
            if real != real_root && !real.starts_with(&real_root) {
                return Err(StoreError::new("bad_rel", "That path leaves the book", 400));
            }
            return Ok(abs);
        }
        match cursor.parent() {
            Some(parent) if parent != cursor && parent.starts_with(&real_root) => cursor = parent.to_path_buf(),
            _ => break,
        }
    }
    Ok(abs)
}

fn sha256(text: Option<&str>) -> String {
    match text {
        None => String::new(),
        Some(text) => {
            let mut hasher = Sha256::new();
            hasher.update(text.as_bytes());
            hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn uuid_v4() -> String {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// The change log: loaded fresh under the book lock on every mutation.
struct Log {
    changes_file: Option<PathBuf>,
    changes: Vec<StoredChange>,
}

impl Log {
    fn load(&mut self) {
        // No file: changes live in memory only (tests), keep them.
        let Some(_file) = &self.changes_file else { return };
        self.changes.clear();
        if let Some(file) = &self.changes_file {
            if let Ok(text) = fs::read_to_string(file) {
                match serde_json::from_str::<ChangeFile>(&text) {
                    Ok(parsed) => self.changes = parsed.changes,
                    Err(error) => eprintln!("awui: could not read the memory change log: {error}"),
                }
            }
        }
    }
    /// Save the log; a failure is logged and never fails an edit already written.
    fn save(&self) {
        let Some(file) = &self.changes_file else { return };
        let keep_from = self.changes.len().saturating_sub(MAX_CHANGES);
        let snapshot = ChangeFile { changes: self.changes[keep_from..].to_vec() };
        if let Err(error) = crate::state::write_json_sync(file, &snapshot) {
            eprintln!("awui: could not save the memory change log: {error}");
        }
    }
}

pub struct BookStore {
    pub book: Book,
    log: std::cell::RefCell<Log>,
    today: Option<fn() -> String>,
}

impl BookStore {
    pub fn new(root: impl Into<PathBuf>, changes_file: Option<PathBuf>) -> Self {
        Self { book: Book::new(root), log: std::cell::RefCell::new(Log { changes_file, changes: Vec::new() }), today: None }
    }

    pub fn with_today(root: impl Into<PathBuf>, changes_file: Option<PathBuf>, today: fn() -> String) -> Self {
        Self { book: Book::new(root), log: std::cell::RefCell::new(Log { changes_file, changes: Vec::new() }), today: Some(today) }
    }

    pub fn root(&self) -> &Path {
        &self.book.root
    }

    pub fn ensure(&self) -> Result<(), StoreError> {
        self.book.ensure()
    }

    fn date(&self) -> String {
        self.today.map(|f| f()).unwrap_or_else(today)
    }

    /// The root string stored on a change: the folder's real path, so both servers match.
    fn root_key(&self) -> String {
        dunce::canonicalize(&self.book.root).unwrap_or_else(|_| self.book.root.clone()).to_string_lossy().to_string()
    }

    /// Run a mutation with the book lock held. The closure receives the store's
    /// fields separately so the borrow checker sees book and log as disjoint.
    /// The change log is loaded under the lock, so concurrent requests never
    /// lose each other's records.
    fn locked<T>(&mut self, f: impl FnOnce(&mut Book, &mut Log, &str) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let Self { book, log, .. } = self;
        let root_key = {
            let _ = book.ensure()?;
            dunce::canonicalize(&book.root).unwrap_or_else(|_| book.root.clone()).to_string_lossy().to_string()
        };
        let log = log.get_mut();
        book.batch(|book| {
            log.load();
            f(book, log, &root_key)
        })
    }

    /// Record one change. A previous text over the cap is not stored; the caller
    /// then leaves the edit without an undo.
    fn record(log: &mut Log, book: &Book, root: &str, kind: &str, rel: &str, note: &str, prev_text: Option<&str>) -> StoredChange {
        let post_hash = sha256(book.read_text(rel).as_deref());
        let change = StoredChange {
            id: uuid_v4(),
            at: now_ms(),
            kind: kind.to_string(),
            rel: rel.to_string(),
            note: note.chars().take(300).collect(),
            undone: false,
            prev_text: prev_text.map(str::to_string),
            post_hash,
            root: root.to_string(),
        };
        log.changes.push(change.clone());
        while log.changes.len() > MAX_CHANGES {
            log.changes.remove(0);
        }
        log.save();
        change
    }

    /// Public view of recent changes for this book, newest first.
    pub fn list_changes(&mut self) -> Result<Vec<StoredChange>, StoreError> {
        let root = self.root_key();
        let Self { book, log, .. } = self;
        let log = log.get_mut();
        // List without taking the book lock: reads are lock-free. Load the file fresh so
        // another writer's records are visible.
        log.load();
        let _ = book;
        let mut list: Vec<StoredChange> = log.changes.iter().filter(|c| c.root.is_empty() || c.root == root).cloned().collect();
        list.reverse();
        Ok(list)
    }

    /// Apply one note op (add/update/delete), recording an undoable change. Refusals come back as `ok: false`.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_note(&mut self, op: &str, scope: Option<Scope>, project: &str, chapter: Option<&str>, rel_filter: Option<&str>, section: Option<&str>, old: Option<&str>, text: Option<&str>) -> Result<(Applied, Option<StoredChange>, String), StoreError> {
        let date = self.date();
        // A rel on update/delete scopes the match to that chapter and sets its scope and project.
        let project: String = match rel_filter {
            Some(rel) if matches!(op, "update" | "delete") => match chapter_scope(rel) {
                Some((_, Some(id))) => id,
                Some((Scope::User, _)) | Some((Scope::Project, None)) => String::new(),
                None => return Err(StoreError::new("bad_rel", "A note lives in a chapter, not an appendix or the index", 400)),
            },
            _ => project.to_string(),
        };
        let mut outcome: Option<(Applied, Option<StoredChange>, String)> = None;
        self.locked(|book, log, root| {
            let projects: Vec<String> = if project.is_empty() { Vec::new() } else { vec![project.clone()] };
            let (rel, op_enum) = match op {
                "add" => {
                    let scope = scope.unwrap_or(Scope::User);
                    let chapter_text = chapter.unwrap_or("");
                    let section_text = section.unwrap_or("");
                    let text_text = text.unwrap_or("");
                    if scope == Scope::Project && project.is_empty() {
                        let refused = Applied { op: Op::Add { scope, chapter: chapter_text.into(), section: section_text.into(), text: text_text.into(), summary: None, quote: None }, ok: false, note: "refused: no project here (temp directory)".into() };
                        outcome = Some((refused, None, String::new()));
                        return Ok(());
                    }
                    let chapter_slug = kebab(if chapter_text.is_empty() { "notes" } else { chapter_text });
                    let rel = rel_filter.map(str::to_string).unwrap_or_else(|| book.rel(scope, &chapter_slug, if scope == Scope::Project { Some(&project) } else { None }));
                    let chapter_name = rel_filter
                        .and_then(|r| Path::new(r).file_stem().map(|s| s.to_string_lossy().to_string()))
                        .unwrap_or(chapter_slug);
                    (rel, Op::Add { scope, chapter: chapter_name, section: section_text.into(), text: text_text.into(), summary: None, quote: None })
                }
                "update" | "delete" => {
                    let old = old.unwrap_or("");
                    let make = || if op == "update" { Op::Update { old: old.into(), text: text.unwrap_or("").into() } } else { Op::Delete { old: old.into() } };
                    let hits = match rel_filter {
                        Some(rel) => book.resolve_in(old, &projects, rel),
                        None => book.resolve(old, &projects),
                    };
                    if hits.is_empty() {
                        outcome = Some((Applied { op: make(), ok: false, note: "no matching note".into() }, None, String::new()));
                        return Ok(());
                    }
                    if hits.len() > 1 {
                        let listed: Vec<String> = hits.iter().map(|h| format!("  {} › {}", h.rel, clean_fact(&h.line).chars().take(120).collect::<String>())).collect();
                        let note = format!("refused: {} notes contain that — quote one in full:\n{}", hits.len(), listed.join("\n"));
                        outcome = Some((Applied { op: make(), ok: false, note }, None, hits[0].rel.clone()));
                        return Ok(());
                    }
                    (hits[0].rel.clone(), make())
                }
                _ => {
                    outcome = Some((Applied { op: Op::Delete { old: String::new() }, ok: false, note: "refused: unknown op".into() }, None, String::new()));
                    return Ok(());
                }
            };
            confine(&book.root, &rel)?;
            let prev_text = book.read_text(&rel);
            // Keep the route's chapter as given for adds; other ops re-resolve through the op.
            let applied = apply_ops_in(book, &[op_enum], &project, Some(&date), None, rel_filter)?.into_iter().next().expect("one op yields one result");
            if !applied.ok {
                outcome = Some((applied, None, rel));
                return Ok(());
            }
            if book.read_text(&rel) == prev_text {
                outcome = Some((Applied { ok: false, note: "already recorded".into(), ..applied }, None, rel));
                return Ok(());
            }
            let too_large = prev_text.as_ref().is_some_and(|t| t.len() > MAX_CHANGE_TEXT);
            if too_large {
                let note = format!("{} (too large to undo)", applied.note);
                outcome = Some((Applied { note, ..applied }, None, rel));
                return Ok(());
            }
            let change = Self::record(log, book, root, "edit", &rel, &applied.note, prev_text.as_deref());
            outcome = Some((applied, Some(change), rel));
            Ok(())
        })?;
        Ok(outcome.expect("note applied"))
    }

    /// Save an appendix; refusals come back as a sentence.
    pub fn save_appendix(&mut self, scope: Scope, project: &str, title: &str, summary: &str, body: &str) -> Result<(bool, String, String, Option<StoredChange>), StoreError> {
        let summary_clean = clean_fact(summary);
        let title_clean: String = {
            let t = if title.is_empty() { summary_clean.clone() } else { title.to_string() };
            let t = t.replace(['#', '\n'], " ");
            t.trim().chars().take(80).collect::<String>().trim().to_string()
        };
        let body_trimmed = body.trim().to_string();
        if scope == Scope::Project && project.is_empty() {
            return Ok((false, "refused: no project here (temp directory)".into(), String::new(), None));
        }
        if summary_clean.is_empty() {
            return Ok((false, "refused: an appendix needs a one-line summary".into(), String::new(), None));
        }
        if summary_clean.chars().count() > MAX_SUMMARY {
            return Ok((false, format!("refused: summary over {MAX_SUMMARY} chars"), String::new(), None));
        }
        if body_trimmed.is_empty() {
            return Ok((false, "refused: empty body".into(), String::new(), None));
        }
        if body_trimmed.chars().count() > MAX_APPENDIX {
            return Ok((false, format!("refused: body over {MAX_APPENDIX} chars — keep the lines that matter"), String::new(), None));
        }
        let redacted = redact(&body_trimmed);
        if looks_secret(&summary_clean) || looks_secret(title) || looks_secret(&redacted) {
            return Ok((false, "refused: looks like a credential".into(), String::new(), None));
        }
        let rel = self.book.appendix_rel(scope, &kebab(&title_clean), if scope == Scope::Project { Some(project) } else { None });
        let date = self.date();
        let mut outcome: Option<(bool, String, String, Option<StoredChange>)> = None;
        self.locked(|book, log, root| {
            confine(&book.root, &rel)?;
            let prev_text = book.read_text(&rel);
            let (saved_rel, replaced) = book.write_appendix(scope, &title_clean, &summary_clean, &redacted, super::book::AppendixOptions { project: if scope == Scope::Project { Some(project) } else { None }, session: None, date: Some(&date) })?;
            book.write_index()?;
            let note = format!("{} {}", if replaced { "replaced" } else { "saved" }, saved_rel);
            match prev_text.as_ref().filter(|t| t.len() > MAX_CHANGE_TEXT) {
                Some(_) => {
                    let note = format!("{note} (too large to undo)");
                    outcome = Some((true, note, saved_rel, None));
                }
                None => {
                    let change = Self::record(log, book, root, "appendix-save", &saved_rel, &note, prev_text.as_deref());
                    outcome = Some((true, note, saved_rel, Some(change)));
                }
            }
            Ok(())
        })?;
        Ok(outcome.expect("appendix saved"))
    }

    pub fn remove_appendix(&mut self, rel: &str) -> Result<(bool, String, Option<StoredChange>), StoreError> {
        let mut outcome: Option<(bool, String, Option<StoredChange>)> = None;
        self.locked(|book, log, root| {
            confine(&book.root, rel)?;
            let prev_text = book.read_text(rel);
            let Some(prev_text) = prev_text else {
                outcome = Some((false, "no such appendix".into(), None));
                return Ok(());
            };
            book.remove_appendix(rel)?;
            book.write_index()?;
            let note = format!("deleted {rel}");
            if prev_text.len() > MAX_CHANGE_TEXT {
                let note = format!("{note} (too large to undo)");
                outcome = Some((true, note, None));
                return Ok(());
            }
            let change = Self::record(log, book, root, "appendix-delete", rel, &note, Some(&prev_text));
            outcome = Some((true, note, Some(change)));
            Ok(())
        })?;
        Ok(outcome.expect("appendix removed"))
    }

    /// Write one capture: note ops and, when given, the session's rewritten digest,
    /// all under one lock. Each touched chapter gets one undoable change entry.
    pub fn apply_capture(&mut self, project: &str, ops: &[Op], journal: Option<CaptureJournal<'_>>, date: Option<&str>) -> Result<CaptureApplied, StoreError> {
        let date = date.map(str::to_string).unwrap_or_else(|| self.date());
        let mut outcome: Option<CaptureApplied> = None;
        self.locked(|book, log, root| {
            let mut before: std::collections::BTreeMap<String, Option<String>> = std::collections::BTreeMap::new();
            let projects: Vec<String> = if project.is_empty() { Vec::new() } else { vec![project.to_string()] };
            for chapter in book.chapters(if projects.is_empty() { None } else { Some(&projects) }) {
                before.insert(chapter.rel.clone(), Some(chapter.raw.clone()));
            }
            if !project.is_empty() {
                let rel = book.journal_rel(project);
                before.insert(rel.clone(), book.read_text(&rel));
            }
            let applied = apply_ops_in(book, ops, project, Some(&date), Some(MAX_OPS), None)?;
            let mut touched: Vec<(String, String)> = Vec::new();
            for entry in &applied {
                if !entry.ok { continue; }
                // An add's note is "<rel> › <section>"; every other accepted op's note is the rel that changed.
                let rel = if matches!(entry.op, Op::Add { .. }) { entry.note.split(" › ").next().unwrap_or("").to_string() } else { entry.note.clone() };
                if !rel.is_empty() && !touched.iter().any(|(seen, _)| seen == &rel) { touched.push((rel, entry.note.clone())); }
            }
            let mut journal_bullets = 0usize;
            if let Some(journal) = &journal
                && !project.is_empty()
            {
                book.set_journal(project, journal.sid, journal.date, journal.title, journal.bullets)?;
                book.write_index()?;
                journal_bullets = journal.bullets.len();
                let rel = book.journal_rel(project);
                if !touched.iter().any(|(seen, _)| seen == &rel) {
                    let note = if journal.bullets.is_empty() { "journal digest cleared".to_string() } else { format!("journal digest: {} bullet{}", journal.bullets.len(), if journal.bullets.len() == 1 { "" } else { "s" }) };
                    touched.push((rel, note));
                }
            }
            let mut changes: Vec<StoredChange> = Vec::new();
            for (rel, note) in &touched {
                let prev_text = before.get(rel).cloned().flatten();
                let now = book.read_text(rel);
                if now == prev_text { continue; }
                if prev_text.as_ref().is_some_and(|text| text.len() > MAX_CHANGE_TEXT) { continue; }
                let change = Self::record(log, book, root, "edit", rel, note, prev_text.as_deref());
                changes.push(change);
            }
            outcome = Some(CaptureApplied { applied, journal_bullets, changes });
            Ok(())
        })?;
        Ok(outcome.expect("capture applied"))
    }

    /// Drop journal digests older than ttl_days under the lock, with one undo entry.
    /// `expect` is the snapshot promotion read: if the journal changed since, the drop is
    /// skipped and `conflict` is true (pi-book's retained-for-retry rule).
    pub fn expire_journal(&mut self, project: &str, ttl_days: i64, now: SystemTime, expect: Option<&[JournalEntry]>) -> Result<ExpireResult, StoreError> {
        let mut outcome: Option<ExpireResult> = None;
        self.locked(|book, log, root| {
            if ttl_days == 0 || project.is_empty() {
                outcome = Some(ExpireResult { expired: 0, conflict: false, change: None });
                return Ok(());
            }
            let current = expired_digests(&book.journal(project), |entry| entry.date.clone(), ttl_days, now);
            if current.is_empty() {
                outcome = Some(ExpireResult { expired: 0, conflict: false, change: None });
                return Ok(());
            }
            if let Some(expect) = expect
                && current != expect
            {
                outcome = Some(ExpireResult { expired: 0, conflict: true, change: None });
                return Ok(());
            }
            let rel = book.journal_rel(project);
            let prev_text = book.read_text(&rel);
            let dropped = book.expire_journal(project, ttl_days, now)?;
            if dropped.is_empty() {
                outcome = Some(ExpireResult { expired: 0, conflict: false, change: None });
                return Ok(());
            }
            book.write_index()?;
            let mut change: Option<StoredChange> = None;
            if prev_text.as_ref().is_some_and(|text| text.len() <= MAX_CHANGE_TEXT) {
                let note = format!("expired {} journal digest{}", dropped.len(), if dropped.len() == 1 { "" } else { "s" });
                change = Some(Self::record(log, book, root, "edit", &rel, &note, prev_text.as_deref()));
            }
            outcome = Some(ExpireResult { expired: dropped.len(), conflict: false, change });
            Ok(())
        })?;
        Ok(outcome.expect("journal expiring read"))
    }

    /// Move a chapter to another project; "" when it is missing or the target already has one.
    /// Moving it back is the undo.
    pub fn move_chapter(&mut self, rel: &str, to: &str) -> Result<String, StoreError> {
        let mut moved = String::new();
        self.locked(|book, _, _| {
            confine(&book.root, rel)?;
            moved = book.move_chapter(rel, to)?;
            if !moved.is_empty() {
                book.write_index()?;
            }
            Ok(())
        })?;
        Ok(moved)
    }

    /// Undo one change of this book under the lock; refuses when already undone,
    /// from another book root, or when the file changed since.
    pub fn undo(&mut self, change_id: &str) -> Result<(String, Option<String>, StoredChange), StoreError> {
        let mut result: Option<(String, Option<String>, StoredChange)> = None;
        self.locked(|book, log, root| {
            let Some(at) = log.changes.iter().position(|c| c.id == change_id) else {
                return Err(StoreError::new("no_change", "No such memory change: it may have been pruned", 404));
            };
            let mut change = log.changes[at].clone();
            if !change.root.is_empty() && change.root != root {
                return Err(StoreError::new("no_change", "No such memory change: it may have been pruned", 404));
            }
            if change.undone {
                return Err(StoreError::new("already_undone", "That change is already undone", 409));
            }
            if sha256(book.read_text(&change.rel).as_deref()) != change.post_hash {
                return Err(StoreError::new("changed_since", "The chapter changed since, so Undo cannot put it back safely", 409));
            }
            let abs = confine(&book.root, &change.rel)?;
            match &change.prev_text {
                None => {
                    if abs.exists() {
                        // Save the current text to .history/ before removing the created chapter.
                        if let Some(current) = book.read_text(&change.rel) {
                            let rel = change.rel.clone();
                            book.replace_chapter(&rel, &current)?;
                        }
                        super::book::remove_file_failed(&abs)?;
                    }
                }
                Some(prev) => book.replace_chapter(&change.rel, prev)?,
            }
            book.write_index()?;
            change.undone = true;
            log.changes[at] = change.clone();
            log.save();
            let text = book.read_text(&change.rel);
            result = Some((change.rel.clone(), text, change));
            Ok(())
        })?;
        Ok(result.expect("undo ran"))
    }

    // ---- Reads (no lock: files are replaced atomically) ----

    pub fn chapters(&self, projects: Option<&[String]>) -> Vec<Chapter> {
        self.book.chapters(projects)
    }

    pub fn appendices(&self, projects: Option<&[String]>) -> Vec<Appendix> {
        self.book.appendices(projects)
    }

    pub fn read_chapter(&self, rel: &str) -> Result<Option<(String, String)>, StoreError> {
        if !self.book.root.exists() {
            return Ok(None);
        }
        let abs = confine(&self.book.root, rel)?;
        let text = match fs::read_to_string(&abs) {
            Ok(text) => text,
            Err(_) => return Ok(None),
        };
        let hash = sha256(Some(&text));
        let capped: String = text.chars().take(MAX_CHAPTER_BYTES).collect();
        Ok(Some((capped, hash)))
    }
}

/// The rewritten digest a capture writes alongside its note ops.
pub struct CaptureJournal<'a> {
    pub sid: &'a str,
    pub title: &'a str,
    pub date: &'a str,
    pub bullets: &'a [String],
}

#[derive(Debug, Clone)]
pub struct CaptureApplied {
    pub applied: Vec<Applied>,
    pub journal_bullets: usize,
    pub changes: Vec<StoredChange>,
}

#[derive(Debug, Clone)]
pub struct ExpireResult {
    pub expired: usize,
    pub conflict: bool,
    pub change: Option<StoredChange>,
}

fn chapter_scope(rel: &str) -> Option<(Scope, Option<String>)> {
    if !is_chapter_rel(rel) {
        return None;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    match parts.as_slice() {
        ["user", _] => Some((Scope::User, None)),
        ["projects", project, _] if !project.is_empty() => Some((Scope::Project, Some((*project).to_string()))),
        _ => None,
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;
    use crate::book::capture::read_capture;
    use std::time::Duration;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("awui-store-{}-{name}-{}", std::process::id(), rand::random::<u64>()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn apply_capture_writes_notes_and_the_journal_with_one_undo_entry_each() {
        let dir = scratch("capture");
        let changes = dir.join("changes.json");
        let mut store = BookStore::new(&dir, Some(changes.clone()));
        store.ensure().unwrap();
        let read = read_capture(r#"{"ops":[{"op":"add","scope":"user","chapter":"preferences","section":"Storage","text":"The user wants the flock kept on .write.lock.","quote":"flock on .write.lock"},{"op":"add","scope":"project","chapter":"gotchas","section":"Storage","text":"The store keeps the flock on .write.lock."}],"journal":["Done: added the flock helper","Next: port the store"]}"#, true, true, "User: Please keep the flock on .write.lock", None, None);
        let journal: Vec<String> = read.journal.clone().unwrap();
        let written = store.apply_capture("proj-1", &read.ops, Some(CaptureJournal { sid: "abcd1234", title: "Store lock chat", date: "2026-02-03", bullets: &journal }), Some("2026-02-03")).unwrap();
        assert_eq!(written.applied.iter().filter(|a| a.ok).count(), 2);
        assert_eq!(written.journal_bullets, 2);
        let rels: Vec<&str> = written.changes.iter().map(|c| c.rel.as_str()).collect();
        assert!(rels.contains(&"user/preferences.md"), "{rels:?}");
        assert!(rels.contains(&"projects/proj-1/gotchas.md"), "{rels:?}");
        assert!(rels.contains(&"projects/proj-1/journal.md"), "{rels:?}");
        let text = fs::read_to_string(dir.join("projects/proj-1/journal.md")).unwrap();
        assert!(text.contains("Done: added the flock helper"));
        assert!(text.contains("[s:abcd1234]"));
        // Undo of the journal change puts the file back.
        let journal_change = written.changes.iter().find(|c| c.rel == "projects/proj-1/journal.md").unwrap();
        let (rel, text, change) = store.undo(&journal_change.id).unwrap();
        assert_eq!(rel, "projects/proj-1/journal.md");
        assert!(change.undone);
        assert!(text.as_ref().is_none_or(|text| !text.contains("Done: added the flock helper")), "{text:?}");
    }

    #[test]
    fn expire_journal_drops_old_digests_records_an_entry_and_refuses_a_conflict() {
        let dir = scratch("expire");
        let mut store = BookStore::new(&dir, None);
        let journal = vec!["2020-01-01 · Done: old work.".to_string()];
        store.apply_capture("proj-1", &[], Some(CaptureJournal { sid: "old00001", title: "Old session", date: "2020-01-01", bullets: &journal }), Some("2020-01-01")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_769_904_000); // 2026-02-01
        // A mismatched snapshot is a conflict with nothing dropped.
        let before = store.book.journal("proj-1");
        let bogus = vec![JournalEntry { heading: "## 2020-01-01 · Other [s:x]".into(), date: "2020-01-01".into(), sid: "x".into(), bullets: vec![] }];
        let conflict = store.expire_journal("proj-1", 30, now, Some(&bogus)).unwrap();
        assert!(conflict.conflict);
        assert_eq!(conflict.expired, 0);
        let result = store.expire_journal("proj-1", 30, now, Some(&before)).unwrap();
        assert_eq!(result.expired, 1);
        assert!(!result.conflict);
        let change = result.change.expect("undo entry");
        assert_eq!(change.note, "expired 1 journal digest");
        assert!(store.book.journal("proj-1").is_empty());
        // ttl 0 keeps everything.
        let keep = store.expire_journal("proj-1", 0, now, None).unwrap();
        assert_eq!(keep.expired, 0);
        assert!(!keep.conflict);
    }
}
