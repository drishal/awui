//! The memory book's server service: book root resolution (pi-book's order),
//! status, listing, keyword search, chapter reads, note and appendix writes,
//! and the change log with undo. Every write goes through BookStore's flock;
//! reads are lock-free because files are replaced whole. Memory is off by
//! default and nothing is created on disk until a write happens while it is on.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::archive::Archive;
use super::book::{counts, project_id, Book, Scope};
use super::recall::{recall, RecallOptions};
use super::search::{bullet_units, chunk_sections, KeywordIndex};
use super::store::{is_chapter_rel, BookStore, StoreError, StoredChange};
use super::text::Applied;
use super::tool::{run_memory_tool, MemoryArgs, MemoryToolContext};

pub const MAX_QUERY: usize = 500;
pub const MAX_CHAPTERS: usize = 100;
pub const MAX_HITS: usize = 100;
pub const MAX_BOOK_REL: usize = 200;

/// config.yml's `memory:` block as this service reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryConfig {
    pub enabled: bool,
    pub dir: String,
}

impl MemoryConfig {
    pub fn from_user(config: Option<&crate::user_config::UserConfig>) -> Self {
        match config.and_then(|c| c.memory.as_ref()) {
            Some(memory) => Self { enabled: memory.enabled.unwrap_or(false), dir: memory.dir.clone().unwrap_or_default() },
            None => Self::default(),
        }
    }
}

fn expand_home(path: &str, home: &Path) -> PathBuf {
    if path == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return home.join(rest);
    }
    PathBuf::from(path)
}

fn pi_book_dir(agent_dir: &Path) -> Option<String> {
    let text = fs::read_to_string(agent_dir.join("pi-book.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value.get("dir").and_then(|d| d.as_str()).map(str::trim).filter(|d| !d.is_empty()).map(str::to_string)
}

/// The book root by pi-book's loadConfig order: PI_MEMORY_DIR, config.yml's
/// memory.dir, pi-book.json's dir, then <pi agent dir>/book. Read-only.
pub fn resolve_book_dir(config: &MemoryConfig, env: &crate::config::Env, home: &Path) -> PathBuf {
    if let Some(dir) = env.non_empty("PI_MEMORY_DIR") {
        return expand_home(dir, home);
    }
    if !config.dir.trim().is_empty() {
        return expand_home(config.dir.trim(), home);
    }
    let agent_dir = env.non_empty("PI_CODING_AGENT_DIR").map(|d| expand_home(d, home)).unwrap_or_else(|| home.join(".pi").join("agent"));
    if let Some(from_book) = pi_book_dir(&agent_dir) {
        return expand_home(&from_book, home);
    }
    agent_dir.join("book")
}

#[derive(Debug, Clone)]
pub struct ServiceConfig {
    pub memory: MemoryConfig,
    pub home: PathBuf,
    pub state_dir: PathBuf,
    pub env_pi_memory_dir: Option<String>,
    pub env_pi_coding_agent_dir: Option<String>,
}

impl ServiceConfig {
    fn env(&self) -> crate::config::Env {
        let mut env = crate::config::Env::default();
        if let Some(value) = &self.env_pi_memory_dir {
            env.set("PI_MEMORY_DIR", value.clone());
        }
        if let Some(value) = &self.env_pi_coding_agent_dir {
            env.set("PI_CODING_AGENT_DIR", value.clone());
        }
        env
    }
}

/// How long a folder's project id is trusted: finding it runs git, and every first prompt and
/// memory call asks.
const PROJECT_TTL_MS: u64 = 60_000;

/// State that must outlive one request: the project-id cache and the archive's parsed-file cache.
#[derive(Default)]
pub struct BookShared {
    projects: Mutex<HashMap<String, (String, Instant)>>,
    archive: OnceLock<Arc<Archive>>,
}

/// One resolved service view: root, store (reopened cheaply; change log shared in the file).
#[derive(Clone)]
pub struct BookService {
    pub config: ServiceConfig,
    pub shared: Arc<BookShared>,
}

/// The chat a tool call or a recall is for, as far as memory cares.
pub struct MemoryCaller<'a> {
    pub cwd: &'a str,
    pub native_id: Option<&'a str>,
}

pub struct MemoryStatus {
    pub enabled: bool,
    pub path: String,
    pub oversized: usize,
    pub chapters: usize,
    pub notes: usize,
    pub journal_digests: usize,
    pub appendices: usize,
}

pub struct ChapterRow {
    pub rel: String,
    pub scope: &'static str,
    pub project: Option<String>,
    pub chapter: String,
    pub title: String,
    pub summary: String,
    pub sections: Vec<String>,
    pub notes: usize,
}

pub struct AppendixRow {
    pub rel: String,
    pub scope: &'static str,
    pub project: Option<String>,
    pub summary: String,
    pub date: String,
}

pub struct HitRow {
    pub rel: String,
    pub section: String,
    pub text: String,
    pub score: f64,
}

pub struct ListResult {
    pub chapters: Vec<ChapterRow>,
    pub appendices: Vec<AppendixRow>,
    pub hits: Option<Vec<HitRow>>,
}

pub struct ChangeView {
    pub id: String,
    pub at: i64,
    pub kind: String,
    pub rel: String,
    pub note: String,
    pub undone: bool,
}

impl From<&StoredChange> for ChangeView {
    fn from(c: &StoredChange) -> Self {
        Self { id: c.id.clone(), at: c.at, kind: c.kind.clone(), rel: c.rel.clone(), note: c.note.clone(), undone: c.undone }
    }
}

impl BookService {
    pub fn enabled(&self) -> bool {
        self.config.memory.enabled
    }

    /// A folder's project id in the book, cached: finding it runs git.
    pub fn project_of(&self, cwd: &str) -> String {
        if let Some((id, at)) = self.shared.projects.lock().unwrap_or_else(|error| error.into_inner()).get(cwd)
            && at.elapsed() < Duration::from_millis(PROJECT_TTL_MS)
        {
            return id.clone();
        }
        // Outside the lock: git on one slow folder must not hold up every other chat's prompt.
        let id = project_id(cwd);
        let mut projects = self.shared.projects.lock().unwrap_or_else(|error| error.into_inner());
        if projects.len() > 500 {
            projects.clear();
        }
        projects.insert(cwd.to_string(), (id.clone(), Instant::now()));
        id
    }

    fn archive(&self) -> Arc<Archive> {
        let root = self
            .config
            .env_pi_coding_agent_dir
            .clone()
            .filter(|dir| !dir.is_empty())
            .map(|dir| expand_home(&dir, &self.config.home))
            .unwrap_or_else(|| self.config.home.join(".pi").join("agent"))
            .join("sessions");
        self.shared.archive.get_or_init(|| Arc::new(Archive::new(root))).clone()
    }

    /// The `memory` tool, for one chat. What the book refuses comes back as a sentence the model
    /// can act on (`Not done — …` for a store refusal).
    pub fn tool(&self, args: &MemoryArgs, caller: &MemoryCaller<'_>) -> String {
        let mut store = self.store();
        let archive = self.archive();
        let project = self.project_of(caller.cwd);
        let mut context = MemoryToolContext { store: &mut store, archive: &archive, project: &project, native_id: caller.native_id };
        match run_memory_tool(args, &mut context) {
            Ok(text) => text,
            Err(error) => format!("Not done — {}", error.message),
        }
    }

    /// The hidden block of earlier notes for a prompt, or "" (memory off, an empty book, nothing
    /// to say). Never fails: a prompt goes out either way.
    pub fn recall_for(&self, prompt: &str, caller: &MemoryCaller<'_>) -> String {
        if !self.enabled() {
            return String::new();
        }
        let dir = self.resolve_dir();
        if !dir.exists() {
            return String::new();
        }
        let book = Book::new(&dir);
        let project = self.project_of(caller.cwd);
        let opts = RecallOptions { sid: caller.native_id.map(str::to_string), ..Default::default() };
        recall(&book, prompt, &project, &opts)
    }

    pub fn resolve_dir(&self) -> PathBuf {
        resolve_book_dir(&self.config.memory, &self.config.env(), &self.config.home)
    }

    /// The project id a folder's capture writes under (the same cache the read and tool paths use).
    pub fn project_for(&self, cwd: &str) -> String {
        self.project_of(cwd)
    }

    /// The book store the expiry pass works on; None while memory is off.
    pub fn capture_store(&self) -> Option<BookStore> {
        if !self.enabled() { return None; }
        Some(self.store())
    }

    /// The store and project a capture for this folder writes to; None while memory is off.
    pub fn capture_access(&self, cwd: &str) -> Option<(BookStore, String)> {
        if !self.enabled() { return None; }
        Some((self.store(), self.project_of(cwd)))
    }

    fn store(&self) -> BookStore {
        let dir = self.resolve_dir();
        let changes = self.config.state_dir.join("book-changes.json");
        BookStore::new(dir, Some(changes))
    }

    fn active(&self) -> Result<BookStore, StoreError> {
        if !self.enabled() {
            return Err(StoreError::new("memory_off", "Memory is off. Turn it on in config.yml (memory.enabled: true).", 409));
        }
        Ok(self.store())
    }

    fn check_project(project: Option<&str>) -> Result<Option<String>, StoreError> {
        match project {
            None | Some("") => Ok(None),
            Some(value) => {
                if value.len() > 48 || !value.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') || !value.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) {
                    Err(StoreError::new("bad_project", "A project id is lowercase letters, digits, or '-', at most 48 characters", 400))
                } else {
                    Ok(Some(value.to_string()))
                }
            }
        }
    }

    fn check_rel(rel: &str) -> Result<(), StoreError> {
        if rel.is_empty() || rel.len() > MAX_BOOK_REL || rel.contains('\0') || rel.contains("..") || !super::store::valid_rel(rel) {
            return Err(StoreError::new("bad_rel", "Not a valid book path", 400));
        }
        Ok(())
    }

    fn scope_projects(scope: Option<&str>, project: Option<&str>) -> Option<Vec<String>> {
        match scope {
            Some("user") => Some(Vec::new()),
            Some("project") => Some(project.map(|p| vec![p.to_string()]).unwrap_or_default()),
            _ => project.map(|p| vec![p.to_string()]),
        }
    }

    pub fn status(&self) -> MemoryStatus {
        let enabled = self.enabled();
        if !enabled {
            return MemoryStatus { enabled: false, path: String::new(), oversized: 0, chapters: 0, notes: 0, journal_digests: 0, appendices: 0 };
        }
        let dir = self.resolve_dir();
        if !dir.exists() {
            return MemoryStatus { enabled: true, path: dir.to_string_lossy().to_string(), oversized: 0, chapters: 0, notes: 0, journal_digests: 0, appendices: 0 };
        }
        let book = Book::new(&dir);
        let c = counts(&book);
        let oversized = book.chapters(None).iter().filter(|c| c.raw.len() > 64 * 1024).count();
        MemoryStatus { enabled: true, path: dir.to_string_lossy().to_string(), oversized, chapters: c.chapters, notes: c.notes, journal_digests: c.journal_digests, appendices: c.appendices }
    }

    pub fn list(&self, project: Option<&str>, scope: Option<&str>, query: Option<&str>) -> Result<ListResult, StoreError> {
        let store = self.active()?;
        let project = Self::check_project(project)?;
        if query.is_some_and(|q| q.chars().count() > MAX_QUERY) {
            return Err(StoreError::new("bad_query", "The query is at most 500 characters", 400));
        }
        let dir = store.root().to_path_buf();
        if !dir.exists() {
            return Ok(ListResult { chapters: Vec::new(), appendices: Vec::new(), hits: query.map(|_| Vec::new()) });
        }
        let projects = Self::scope_projects(scope, project.as_deref());
        let chapters = store.chapters(projects.as_deref());
        let appendices = store.appendices(projects.as_deref());
        let chapter_rows: Vec<ChapterRow> = chapters
            .iter()
            .take(MAX_CHAPTERS)
            .map(|c| ChapterRow {
                rel: c.rel.clone(),
                scope: c.scope.as_str(),
                project: c.project.clone(),
                chapter: c.chapter.clone(),
                title: c.title.clone(),
                summary: c.summary.clone(),
                sections: c.sections.iter().map(|s| s.heading.clone()).collect(),
                notes: c.sections.iter().map(|s| s.text.split('\n').skip(1).filter(|l| l.starts_with("- ")).count()).sum(),
            })
            .collect();
        let appendix_rows: Vec<AppendixRow> = appendices
            .iter()
            .take(MAX_CHAPTERS)
            .map(|a| AppendixRow { rel: a.rel.clone(), scope: a.scope.as_str(), project: a.project.clone(), summary: a.summary.clone(), date: a.date.clone() })
            .collect();
        let hits = match query {
            Some(q) if !q.is_empty() => {
                let sections: Vec<_> = chapters.iter().flat_map(|c| c.sections.clone()).collect();
                let mut chunks = chunk_sections(&sections);
                chunks.extend(bullet_units(&sections));
                let found = KeywordIndex.search(&chunks, q, MAX_HITS);
                Some(
                    found
                        .into_iter()
                        .map(|h| HitRow {
                            rel: h.chunk.section.rel.clone(),
                            section: h.chunk.section.heading.clone(),
                            text: if h.chunk.line.is_some() { h.chunk.text.split('\n').nth(1).unwrap_or("").chars().take(2000).collect() } else { h.chunk.text.chars().take(2000).collect() },
                            score: (h.score * 1_000_000.0).round() / 1_000_000.0,
                        })
                        .collect(),
                )
            }
            _ => None,
        };
        Ok(ListResult { chapters: chapter_rows, appendices: appendix_rows, hits })
    }

    pub fn chapter(&self, rel: &str) -> Result<(String, String), StoreError> {
        let store = self.active()?;
        Self::check_rel(rel)?;
        if !store.root().exists() {
            return Err(StoreError::new("no_chapter", "No such chapter or appendix", 404));
        }
        match store.read_chapter(rel)? {
            Some((text, hash)) => Ok((text, hash)),
            None => Err(StoreError::new("no_chapter", "No such chapter or appendix", 404)),
        }
    }

    pub fn note(&self, op: &str, rel: Option<&str>, scope: Option<Scope>, project: Option<&str>, chapter: Option<&str>, section: Option<&str>, old: Option<&str>, text: Option<&str>) -> Result<(Applied, Option<StoredChange>, String), StoreError> {
        let mut store = self.active()?;
        let project = Self::check_project(project)?.unwrap_or_default();
        if let Some(rel) = rel {
            Self::check_rel(rel)?;
            if !is_chapter_rel(rel) {
                return Err(StoreError::new("bad_rel", "A note lives in a chapter, not an appendix or the index", 400));
            }
        }
        if text.is_some_and(|t| t.chars().count() > 600) || old.is_some_and(|o| o.chars().count() > 600) || chapter.is_some_and(|c| c.chars().count() > 64) || section.is_some_and(|s| s.chars().count() > 120) {
            return Err(StoreError::new("too_long", "A note field is too long", 400));
        }
        store.apply_note(op, scope, &project, chapter, rel, section, old, text)
    }

    pub fn save_appendix(&self, scope: Scope, project: Option<&str>, title: &str, summary: &str, text: &str) -> Result<(bool, String, String, Option<StoredChange>), StoreError> {
        let mut store = self.active()?;
        let project = Self::check_project(project)?.unwrap_or_default();
        if summary.is_empty() || summary.chars().count() > 600 || text.chars().count() > 6000 || title.chars().count() > 160 {
            return Err(StoreError::new("too_long", "An appendix field is too long", 400));
        }
        store.save_appendix(scope, if scope == Scope::Project { &project } else { "" }, title, summary, text)
    }

    pub fn delete_appendix(&self, rel: &str) -> Result<(String, Option<StoredChange>), StoreError> {
        let mut store = self.active()?;
        Self::check_rel(rel)?;
        if !rel.contains("/appendix/") {
            return Err(StoreError::new("bad_rel", "That path is not an appendix", 400));
        }
        let (ok, note, change) = store.remove_appendix(rel)?;
        if !ok {
            return Err(StoreError::new("no_appendix", "No such appendix", 404));
        }
        Ok((note, change))
    }

    pub fn changes(&self) -> Result<Vec<ChangeView>, StoreError> {
        let mut store = self.active()?;
        Ok(store.list_changes()?.iter().map(ChangeView::from).collect())
    }

    pub fn undo(&self, id: &str) -> Result<(String, Option<String>, ChangeView), StoreError> {
        let mut store = self.active()?;
        if id.len() < 8 || id.len() > 64 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Err(StoreError::new("bad_change", "Not a valid change id", 400));
        }
        let (rel, text, change) = store.undo(id)?;
        Ok((rel, text, ChangeView::from(&change)))
    }
}
