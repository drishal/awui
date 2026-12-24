//! The store over one memory book: pi-book's lock, atomic writes, backups, and
//! INDEX regeneration, plus awui's own bounded change log for undo. Every
//! mutation holds `.write.lock` across the whole read-modify-write and records
//! the previous file text under the same lock; undo restores it only while the
//! file still holds the exact post-edit bytes.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::book::{Appendix, Book, Chapter, Scope};
use super::privacy::{looks_secret, redact};
use super::text::{apply_ops, clean_fact, kebab, today, Applied, Op, MAX_APPENDIX, MAX_SUMMARY};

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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredChange {
    pub id: String,
    pub at: i64,
    pub kind: String,
    pub rel: String,
    pub note: String,
    pub undone: bool,
    pub prev_text: Option<String>,
    pub post_hash: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
    let valid_file = |name: &str| {
        !name.is_empty() && name.ends_with(".md") && name[..name.len() - 3].chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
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
    let real_root = fs::canonicalize(root).map_err(|_| StoreError::new("bad_root", "The book directory is missing", 500))?;
    let abs = real_root.join(rel);
    let mut cursor = abs.clone();
    loop {
        if let Ok(real) = fs::canonicalize(&cursor) {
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
    let mut bytes = [0u8; 16];
    #[cfg(unix)]
    {
        if let Ok(mut file) = fs::File::open("/dev/urandom") {
            let _ = std::io::Read::read_exact(&mut file, &mut bytes);
        }
    }
    #[cfg(not(unix))]
    {
        let seed = now_ms();
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = seed.wrapping_shr((i % 8 * 8) as u32) as u8 ^ (i as u8).wrapping_mul(31);
        }
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// The store's mutable state; borrowed as separate fields inside Book::batch.
struct Log {
    changes_file: Option<PathBuf>,
    changes: Vec<StoredChange>,
    loaded: bool,
}

impl Log {
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        if let Some(file) = &self.changes_file {
            if let Ok(text) = fs::read_to_string(file) {
                if let Ok(parsed) = serde_json::from_str::<ChangeFile>(&text) {
                    self.changes = parsed.changes;
                }
            }
        }
    }
    fn save(&self) {
        let Some(file) = &self.changes_file else { return };
        let keep_from = self.changes.len().saturating_sub(MAX_CHANGES);
        let snapshot = ChangeFile { changes: self.changes[keep_from..].to_vec() };
        if let Ok(text) = serde_json::to_string(&snapshot) {
            if let Some(parent) = file.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let tmp = file.with_extension(format!("json.{}.tmp", std::process::id()));
            if let Ok(mut out) = fs::OpenOptions::new().create(true).truncate(true).write(true).open(&tmp) {
                let _ = out.write_all(text.as_bytes());
                let _ = fs::rename(&tmp, file);
            }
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
        Self { book: Book::new(root), log: std::cell::RefCell::new(Log { changes_file, changes: Vec::new(), loaded: false }), today: None }
    }

    pub fn with_today(root: impl Into<PathBuf>, changes_file: Option<PathBuf>, today: fn() -> String) -> Self {
        Self { book: Book::new(root), log: std::cell::RefCell::new(Log { changes_file, changes: Vec::new(), loaded: false }), today: Some(today) }
    }

    pub fn root(&self) -> &Path {
        &self.book.root
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        self.book.ensure()
    }

    fn date(&self) -> String {
        self.today.map(|f| f()).unwrap_or_else(today)
    }

    /// Run a mutation with the book lock held. The closure receives the store's
    /// fields separately so the borrow checker sees book and log as disjoint.
    fn locked<T>(&mut self, f: impl FnOnce(&mut Book, &mut Log) -> T) -> T {
        let _ = self.ensure();
        let Self { book, log, .. } = self;
        let log = log.get_mut();
        log.load();
        book.batch(|book| f(book, log))
    }

    fn record(log: &mut Log, book: &Book, kind: &str, rel: &str, note: &str, prev_text: Option<&str>) -> StoredChange {
        let post_hash = sha256(book.read_text(rel).as_deref());
        let change = StoredChange {
            id: uuid_v4(),
            at: now_ms(),
            kind: kind.to_string(),
            rel: rel.to_string(),
            note: note.chars().take(300).collect(),
            undone: false,
            prev_text: prev_text.map(|t| t.chars().take(MAX_CHANGE_TEXT).collect()),
            post_hash,
        };
        log.changes.push(change.clone());
        while log.changes.len() > MAX_CHANGES {
            log.changes.remove(0);
        }
        log.save();
        change
    }

    /// Public view of recent changes, newest first.
    pub fn list_changes(&mut self) -> Vec<StoredChange> {
        let log = self.log.get_mut();
        log.load();
        let mut list = log.changes.clone();
        list.reverse();
        list
    }

    /// Apply one note op (add/update/delete), recording an undoable change. Refusals come back as `ok: false`.
    pub fn apply_note(&mut self, op: &str, scope: Option<Scope>, project: &str, chapter: Option<&str>, section: Option<&str>, old: Option<&str>, text: Option<&str>) -> (Applied, Option<StoredChange>, String) {
        let date = self.date();
        let mut outcome: Option<(Applied, Option<StoredChange>, String)> = None;
        self.locked(|book, log| {
            let projects: Vec<String> = if project.is_empty() { Vec::new() } else { vec![project.to_string()] };
            let (rel, op_enum, refusal) = match op {
                "add" => {
                    let scope = scope.unwrap_or(Scope::User);
                    let chapter_text = chapter.unwrap_or("");
                    let section_text = section.unwrap_or("");
                    let text_text = text.unwrap_or("");
                    if scope == Scope::Project && project.is_empty() {
                        let refused = Applied { op: Op::Add { scope, chapter: chapter_text.into(), section: section_text.into(), text: text_text.into(), summary: None, quote: None }, ok: false, note: "refused: no project here (temp directory)".into() };
                        outcome = Some((refused, None, String::new()));
                        return;
                    }
                    let chapter_slug = kebab(if chapter_text.is_empty() { "notes" } else { chapter_text });
                    let rel = book.rel(scope, &chapter_slug, if scope == Scope::Project { Some(project) } else { None });
                    (rel, Op::Add { scope, chapter: chapter_slug, section: section_text.into(), text: text_text.into(), summary: None, quote: None }, None)
                }
                "update" | "delete" => {
                    let old = old.unwrap_or("");
                    let make = || if op == "update" { Op::Update { old: old.into(), text: text.unwrap_or("").into() } } else { Op::Delete { old: old.into() } };
                    let hits = book.resolve(old, &projects);
                    if hits.is_empty() {
                        outcome = Some((Applied { op: make(), ok: false, note: "no matching note".into() }, None, String::new()));
                        return;
                    }
                    if hits.len() > 1 {
                        let listed: Vec<String> = hits.iter().map(|h| format!("  {} › {}", h.rel, clean_fact(&h.line).chars().take(120).collect::<String>())).collect();
                        let note = format!("refused: {} notes contain that — quote one in full:\n{}", hits.len(), listed.join("\n"));
                        outcome = Some((Applied { op: make(), ok: false, note }, None, hits[0].rel.clone()));
                        return;
                    }
                    (hits[0].rel.clone(), make(), None)
                }
                _ => {
                    outcome = Some((Applied { op: Op::Delete { old: String::new() }, ok: false, note: "refused: unknown op".into() }, None, String::new()));
                    return;
                }
            };
            if let Some(refusal) = refusal {
                outcome = Some((refusal, None, rel));
                return;
            }
            let _ = confine(&book.root, &rel);
            let prev_text = book.read_text(&rel);
            let applied = apply_ops(book, &[op_enum], project, Some(&date), None).into_iter().next().expect("one op yields one result");
            if !applied.ok {
                outcome = Some((applied, None, rel));
                return;
            }
            if book.read_text(&rel) == prev_text {
                outcome = Some((Applied { ok: false, note: "already recorded".into(), ..applied }, None, rel));
                return;
            }
            let change = Self::record(log, book, "edit", &rel, &applied.note, prev_text.as_deref());
            outcome = Some((applied, Some(change), rel));
        });
        outcome.expect("note applied")
    }

    /// Save an appendix; refusals come back as a sentence.
    pub fn save_appendix(&mut self, scope: Scope, project: &str, title: &str, summary: &str, body: &str) -> (bool, String, String, Option<StoredChange>) {
        let summary_clean = clean_fact(summary);
        let title_clean: String = {
            let t = if title.is_empty() { summary_clean.clone() } else { title.to_string() };
            let t = t.replace(['#', '\n'], " ");
            t.trim().chars().take(80).collect::<String>().trim().to_string()
        };
        let body_trimmed = body.trim().to_string();
        if scope == Scope::Project && project.is_empty() {
            return (false, "refused: no project here (temp directory)".into(), String::new(), None);
        }
        if summary_clean.is_empty() {
            return (false, "refused: an appendix needs a one-line summary".into(), String::new(), None);
        }
        if summary_clean.chars().count() > MAX_SUMMARY {
            return (false, format!("refused: summary over {MAX_SUMMARY} chars"), String::new(), None);
        }
        if body_trimmed.is_empty() {
            return (false, "refused: empty body".into(), String::new(), None);
        }
        if body_trimmed.chars().count() > MAX_APPENDIX {
            return (false, format!("refused: body over {MAX_APPENDIX} chars — keep the lines that matter"), String::new(), None);
        }
        let redacted = redact(&body_trimmed);
        if looks_secret(&summary_clean) || looks_secret(title) || looks_secret(&redacted) {
            return (false, "refused: looks like a credential".into(), String::new(), None);
        }
        let rel = self.book.appendix_rel(scope, &kebab(&title_clean), if scope == Scope::Project { Some(project) } else { None });
        let date = self.date();
        let mut outcome: Option<(bool, String, String, Option<StoredChange>)> = None;
        self.locked(|book, log| {
            let prev_text = book.read_text(&rel);
            let (saved_rel, replaced) = book.write_appendix(scope, &title_clean, &summary_clean, &redacted, super::book::AppendixOptions { project: if scope == Scope::Project { Some(project) } else { None }, session: None, date: Some(&date) });
            book.write_index();
            let note = format!("{} {}", if replaced { "replaced" } else { "saved" }, saved_rel);
            let change = Self::record(log, book, "appendix-save", &saved_rel, &note, prev_text.as_deref());
            outcome = Some((true, note, saved_rel, Some(change)));
        });
        outcome.expect("appendix saved")
    }

    pub fn remove_appendix(&mut self, rel: &str) -> (bool, String, Option<StoredChange>) {
        let mut outcome: Option<(bool, String, Option<StoredChange>)> = None;
        self.locked(|book, log| {
            if let Err(error) = confine(&book.root, rel) {
                outcome = Some((false, error.message, None));
                return;
            }
            let prev_text = book.read_text(rel);
            if prev_text.is_none() {
                outcome = Some((false, "no such appendix".into(), None));
                return;
            }
            book.remove_appendix(rel);
            book.write_index();
            let note = format!("deleted {rel}");
            let change = Self::record(log, book, "appendix-delete", rel, &note, prev_text.as_deref());
            outcome = Some((true, note, Some(change)));
        });
        outcome.expect("appendix removed")
    }

    /// Undo one change under the lock; refuses when already undone or the file changed since.
    pub fn undo(&mut self, change_id: &str) -> Result<(String, Option<String>, StoredChange), StoreError> {
        let mut result: Option<Result<(String, Option<String>, StoredChange), StoreError>> = None;
        self.locked(|book, log| {
            let Some(at) = log.changes.iter().position(|c| c.id == change_id) else {
                result = Some(Err(StoreError::new("no_change", "No such memory change: it may have been pruned", 404)));
                return;
            };
            let mut change = log.changes[at].clone();
            if change.undone {
                result = Some(Err(StoreError::new("already_undone", "That change is already undone", 409)));
                return;
            }
            if sha256(book.read_text(&change.rel).as_deref()) != change.post_hash {
                result = Some(Err(StoreError::new("changed_since", "The chapter changed since, so Undo cannot put it back safely", 409)));
                return;
            }
            match &change.prev_text {
                None => {
                    let abs = book.root.join(&change.rel);
                    if abs.exists() {
                        // Save the current text to .history/ before removing the created chapter.
                        if let Some(current) = book.read_text(&change.rel) {
                            let rel = change.rel.clone();
                            book.replace_chapter(&rel, &current);
                        }
                        let _ = fs::remove_file(&abs);
                    }
                }
                Some(prev) => book.replace_chapter(&change.rel, prev),
            }
            book.write_index();
            change.undone = true;
            log.changes[at] = change.clone();
            log.save();
            let text = book.read_text(&change.rel);
            result = Some(Ok((change.rel.clone(), text, change)));
        });
        result.expect("undo ran")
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
