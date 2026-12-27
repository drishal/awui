//! The memory book on disk (pi-book's book.ts): chapters with frontmatter,
//! "# Title" and "## Section" dated bullets, the project journal, appendices,
//! `.history/` backups, `INDEX.md`, and `batch()` under pi-book's own
//! `.write.lock`. Parsing keeps each file's raw text, so an unedited file
//! serializes byte for byte.
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::store::StoreError;
use super::text::{clean_fact, kebab, normalize, today};

pub const JOURNAL: &str = "journal";
pub const HISTORY_KEEP: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    User,
    Project,
}
impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Project => "project",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "user" => Some(Scope::User),
            "project" => Some(Scope::Project),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub id: String,
    pub rel: String,
    pub chapter: String,
    pub scope: Scope,
    pub project: Option<String>,
    pub heading: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    pub rel: String,
    pub chapter: String,
    pub scope: Scope,
    pub project: Option<String>,
    pub title: String,
    pub summary: String,
    pub sections: Vec<Section>,
    pub chars: usize,
    /// The file's exact bytes as text, so serialization returns unedited lines verbatim.
    pub raw: String,
}

impl Chapter {
    /// Serialize a parsed chapter: the raw text exactly as read.
    pub fn serialize(&self) -> &str {
        &self.raw
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub heading: String,
    pub date: String,
    pub sid: String,
    pub bullets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appendix {
    pub rel: String,
    pub scope: Scope,
    pub project: Option<String>,
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub date: String,
    pub session: String,
    pub body: String,
    pub raw: String,
}

/// A bullet found across chapters: its file, its line as written, its normalized text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bullet {
    pub rel: String,
    pub line: String,
    pub norm: String,
}

fn journal_head_parts(heading: &str) -> Option<(String, String, String)> {
    // ^(\d{4}-\d{2}-\d{2}) · (.*?)\s*\[s:([\w-]+)\]$
    let (date, rest) = heading.split_once(" · ")?;
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().all(|c| c.is_ascii_digit() || *c == b'-') {
        return None;
    }
    if !rest.trim_end().ends_with(']') {
        return None;
    }
    let at = rest.rfind("[s:")?;
    let sid = &rest[at + 3..rest.len() - 1];
    if sid.is_empty() || !sid.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    Some((date.to_string(), rest[..at].trim_end().to_string(), sid.to_string()))
}

/// `^---\n([\s\S]*?)\n---\n?`: the frontmatter block and the byte index where the body starts.
fn frontmatter(raw: &str) -> Option<(String, usize)> {
    let rest = raw.strip_prefix("---\n")?;
    let end = rest.find("\n---")?;
    let fm = rest[..end].to_string();
    let after = end + 4;
    let skip = if rest[after..].starts_with('\n') { 1 } else { 0 };
    Some((fm, 4 + after + skip))
}

fn field_of(fm: &str, key: &str) -> String {
    let prefix = format!("{key}:");
    for line in fm.lines() {
        if let Some(value) = line.strip_prefix(&prefix) {
            return value.trim().to_string();
        }
    }
    String::new()
}

pub struct Book {
    pub root: PathBuf,
    saved: Option<HashSet<String>>,
}

impl Book {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), saved: None }
    }

    /// Create the layout on first use, mode 0700 on the book folder.
    pub fn ensure(&self) -> Result<(), StoreError> {
        write_failed("create the book folder", fs::create_dir_all(&self.root))?;
        set_mode(&self.root, 0o700);
        write_failed("create the book folder", fs::create_dir_all(self.root.join("user")))?;
        write_failed("create the book folder", fs::create_dir_all(self.root.join("projects")))?;
        Ok(())
    }

    pub fn rel(&self, scope: Scope, chapter: &str, project: Option<&str>) -> String {
        match scope {
            Scope::User => format!("user/{}.md", kebab(chapter)),
            Scope::Project => format!("projects/{}/{}.md", project.unwrap_or(""), kebab(chapter)),
        }
    }

    fn read_raw(&self, rel: &str) -> Option<String> {
        fs::read_to_string(self.root.join(rel)).ok()
    }

    /// Chapters in scope: all user chapters plus the given projects' (all when omitted), sorted per folder.
    pub fn chapters(&self, projects: Option<&[String]>) -> Vec<Chapter> {
        let mut out = Vec::new();
        let read_dir = |dir: &str, scope: Scope, project: Option<&str>, out: &mut Vec<Chapter>| {
            let mut names: Vec<String> = match fs::read_dir(self.root.join(dir)) {
                Ok(entries) => entries.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".md")).collect(),
                Err(_) => return,
            };
            names.sort();
            for name in names {
                let rel = format!("{dir}/{name}");
                if let Some(parsed) = self.parse(&rel, scope, project) {
                    out.push(parsed);
                }
            }
        };
        read_dir("user", Scope::User, None, &mut out);
        let mut ids: Vec<String> = match fs::read_dir(self.root.join("projects")) {
            Ok(entries) => entries.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).collect(),
            Err(_) => Vec::new(),
        };
        ids.sort();
        for id in ids {
            if let Some(wanted) = projects {
                if !wanted.iter().any(|w| w == &id) {
                    continue;
                }
            }
            read_dir(&format!("projects/{id}"), Scope::Project, Some(&id), &mut out);
        }
        out
    }

    pub fn parse(&self, rel: &str, scope: Scope, project: Option<&str>) -> Option<Chapter> {
        let raw = self.read_raw(rel)?;
        let chapter = Path::new(rel).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let (summary, body) = match frontmatter(&raw) {
            Some((fm, start)) => (field_of(&fm, "summary"), &raw[start..]),
            None => (String::new(), raw.as_str()),
        };
        let title = body.lines().find_map(|l| l.strip_prefix("# ")).map(|t| t.trim().to_string()).unwrap_or_else(|| chapter.clone());
        let mut starts = Vec::new();
        let mut offset = 0usize;
        for line in body.split_inclusive('\n') {
            if line.starts_with("## ") {
                starts.push(offset);
            }
            offset += line.len();
        }
        let mut sections = Vec::new();
        for (i, &start) in starts.iter().enumerate() {
            let end = starts.get(i + 1).copied().unwrap_or(body.len());
            let part = &body[start..end];
            let Some(heading) = part.lines().next().and_then(|l| l.strip_prefix("## ")).map(|h| h.trim().to_string()) else { continue };
            if heading.is_empty() {
                continue;
            }
            let text = part.trim().to_string();
            if !text.contains('\n') {
                continue;
            }
            sections.push(Section {
                id: format!("{rel}#{heading}"),
                rel: rel.to_string(),
                chapter: chapter.clone(),
                scope,
                project: project.map(str::to_string),
                heading,
                text,
            });
        }
        Some(Chapter {
            rel: rel.to_string(),
            chapter,
            scope,
            project: project.map(str::to_string),
            title,
            summary,
            sections,
            chars: raw.chars().count(),
            raw,
        })
    }

    fn write(&self, rel: &str, content: &str) -> Result<(), StoreError> {
        let abs = self.root.join(rel);
        if let Some(parent) = abs.parent() {
            write_failed("create the chapter folder", fs::create_dir_all(parent))?;
            set_mode(parent, 0o700);
        }
        let tmp = abs.with_file_name(format!("{}.{}.{}.tmp", abs.file_name().unwrap().to_string_lossy(), std::process::id(), rand::random::<u64>()));
        let body = if content.ends_with('\n') { content.to_string() } else { format!("{content}\n") };
        if let Err(error) = write_private(&tmp, body.as_bytes()) {
            let _ = fs::remove_file(&tmp);
            return write_failed("write the memory book file", Err::<(), _>(error));
        }
        if let Err(error) = fs::rename(&tmp, &abs) {
            let _ = fs::remove_file(&tmp);
            return write_failed("replace the memory book file", Err::<(), _>(error));
        }
        Ok(())
    }

    /// Save the chapter's current text to .history/ before it is rewritten or loses a bullet.
    /// A failed backup returns an error, so the original is not touched.
    fn backup(&mut self, rel: &str) -> Result<(), StoreError> {
        if let Some(saved) = &self.saved {
            if saved.contains(rel) {
                return Ok(());
            }
        }
        let Some(current) = self.read_raw(rel) else { return Ok(()) };
        let dir = self.root.join(".history").join(Path::new(rel).parent().unwrap_or(Path::new("")));
        write_failed("back up the chapter", fs::create_dir_all(&dir))?;
        set_mode(&dir, 0o700);
        let base = Path::new(rel).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let stamp = iso_stamp();
        let file = dir.join(format!("{base}.{stamp}.md"));
        write_failed("back up the chapter", write_private(&file, current.as_bytes()))?;
        if let Some(saved) = &mut self.saved {
            saved.insert(rel.to_string());
        }
        let mut old: Vec<String> = fs::read_dir(&dir)
            .map(|entries| entries.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with(&format!("{base}.")) && n.ends_with(".md")).collect())
            .unwrap_or_default();
        old.sort();
        let drop = old.len().saturating_sub(HISTORY_KEEP);
        for n in old.into_iter().take(drop) {
            let _ = fs::remove_file(dir.join(n));
        }
        Ok(())
    }

    pub fn read_text(&self, rel: &str) -> Option<String> {
        self.read_raw(rel)
    }

    /// Every bullet in scope, for deduplication: normalized text to where it lives.
    pub fn bullets(&self, projects: Option<&[String]>) -> Vec<Bullet> {
        let mut out = Vec::new();
        for c in self.chapters(projects) {
            let raw = self.read_raw(&c.rel).unwrap_or_default();
            for line in raw.split('\n') {
                if let Some(rest) = line.strip_prefix("- ") {
                    out.push(Bullet { rel: c.rel.clone(), line: line.to_string(), norm: normalize(rest) });
                }
            }
        }
        out
    }

    /// Add a dated bullet under "## section", creating either (or the chapter) as needed.
    pub fn add(&mut self, scope: Scope, chapter: &str, section: &str, text: &str, opts: AddOptions<'_>) -> Result<bool, StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.add(scope, chapter, section, text, opts));
        }
        let fact = clean_fact(text);
        if fact.is_empty() {
            return Ok(false);
        }
        let projects: Vec<String> = opts.project.map(|p| vec![p.to_string()]).unwrap_or_default();
        let norm = normalize(&fact);
        if self.bullets(Some(&projects)).iter().any(|b| b.norm == norm) {
            return Ok(false);
        }
        let rel = self.rel(scope, chapter, opts.project);
        let heading = {
            let collapsed: Vec<&str> = section.split_whitespace().collect();
            let h = collapsed.join(" ");
            if h.is_empty() { "Notes".to_string() } else { h }
        };
        let date = opts.date.map(str::to_string).unwrap_or_else(today);
        let bullet = format!("- {date} · {fact}");
        let mut raw = match self.read_raw(&rel) {
            Some(raw) => raw,
            None => {
                let title = title_case(chapter);
                let summary = opts.summary.map(str::to_string).unwrap_or_else(|| title.clone());
                let summary: String = summary.split_whitespace().collect::<Vec<_>>().join(" ");
                format!("---\nsummary: {summary}\n---\n# {title}\n")
            }
        };
        raw = raw.trim_end().to_string();
        let mut lines: Vec<String> = raw.split('\n').map(str::to_string).collect();
        let at = lines.iter().position(|l| l.trim() == format!("## {heading}"));
        match at {
            None => {
                lines.push(String::new());
                lines.push(format!("## {heading}"));
                lines.push(bullet);
            }
            Some(at) => {
                let mut end = at + 1;
                while end < lines.len() && !lines[end].starts_with("## ") {
                    end += 1;
                }
                while end > at + 1 && lines[end - 1].trim().is_empty() {
                    end -= 1;
                }
                lines.insert(end, bullet);
            }
        }
        self.write(&rel, &lines.join("\n"))?;
        Ok(true)
    }

    pub fn journal_rel(&self, project: &str) -> String {
        format!("projects/{project}/{JOURNAL}.md")
    }

    pub fn journal(&self, project: &str) -> Vec<JournalEntry> {
        let Some(c) = self.parse(&self.journal_rel(project), Scope::Project, Some(project)) else { return Vec::new() };
        let mut out = Vec::new();
        for s in c.sections {
            let Some((date, _title, sid)) = journal_head_parts(&s.heading) else { continue };
            let bullets: Vec<String> = s.text.split('\n').skip(1).filter(|l| l.starts_with("- ")).map(str::to_string).collect();
            out.push(JournalEntry { heading: s.heading, date, sid, bullets });
        }
        out
    }

    /// Replace one session's digest (or add it). Empty bullets removes it.
    pub fn set_journal(&mut self, project: &str, sid: &str, date: &str, title: &str, bullets: &[String]) -> Result<(), StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.set_journal(project, sid, date, title, bullets));
        }
        let rel = self.journal_rel(project);
        let raw = self.read_raw(&rel).unwrap_or_else(|| "---\nsummary: Recent sessions — what was done, tried and left open (expires)\n---\n# Journal\n".to_string());
        let tag = format!("[s:{sid}]");
        let trimmed = raw.trim_end().to_string();
        let parts: Vec<String> = split_headings(&trimmed);
        let kept: Vec<String> = parts.iter().filter(|p| !(p.starts_with("## ") && p.lines().next().unwrap_or("").trim_end().ends_with(&tag))).cloned().collect();
        let old = parts.len() != kept.len();
        if old {
            self.backup(&rel)?;
        }
        let clean_title = {
            let t = title.replace(['#', '[', ']', '\n'], " ");
            let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
            let t: String = t.chars().take(70).collect();
            if t.trim().is_empty() { "session".to_string() } else { t }
        };
        let prev = if old {
            parts.iter().find(|p| p.starts_with("## ") && p.lines().next().unwrap_or("").trim_end().ends_with(&tag)).cloned()
        } else {
            None
        };
        let head = match prev {
            Some(p) => p.lines().next().unwrap_or("").trim().to_string(),
            None => format!("## {date} · {clean_title} {tag}"),
        };
        let entry_date = head.strip_prefix("## ").and_then(journal_head_parts).map(|(d, _, _)| d).unwrap_or_else(|| date.to_string());
        let mut kept = kept;
        if !bullets.is_empty() {
            let lines: Vec<String> = bullets.iter().map(|b| format!("- {entry_date} · {}", clean_fact(b))).collect();
            kept.push(format!("{head}\n{}\n", lines.join("\n")));
        }
        let joined: Vec<String> = kept.iter().map(|p| p.trim_end().to_string()).collect();
        self.write(&rel, &joined.join("\n\n"))
    }

    /// Drop digests older than ttl_days (0 keeps everything). Returns what was dropped.
    pub fn expire_journal(&mut self, project: &str, ttl_days: i64, now: SystemTime) -> Result<Vec<JournalEntry>, StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.expire_journal(project, ttl_days, now));
        }
        if ttl_days == 0 {
            return Ok(Vec::new());
        }
        let secs = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let cutoff = iso_date(secs - ttl_days * 86_400);
        let entries = self.journal(project);
        let old: Vec<JournalEntry> = entries.into_iter().filter(|e| e.date < cutoff).collect();
        if old.is_empty() {
            return Ok(Vec::new());
        }
        let rel = self.journal_rel(project);
        self.backup(&rel)?;
        let raw = self.read_raw(&rel).unwrap_or_default();
        let drop: HashSet<&str> = old.iter().map(|e| e.heading.as_str()).collect();
        let parts: Vec<String> = split_headings(raw.trim_end())
            .into_iter()
            .filter(|p| {
                if p.starts_with("## ") {
                    let h = p.lines().next().unwrap_or("").strip_prefix("## ").unwrap_or("").trim();
                    !drop.contains(h)
                } else {
                    true
                }
            })
            .collect();
        let joined: Vec<String> = parts.iter().map(|p| p.trim_end().to_string()).collect();
        self.write(&rel, &joined.join("\n\n"))?;
        Ok(old)
    }

    /// Run fn with the book's `.write.lock` held across the whole read-modify-write.
    /// Uses std's File::try_lock() (flock(2) on Unix, the same lock pi-book's flock(1)
    /// takes) retried every 20 ms up to 3 s; a timeout is 503 `memory_busy`.
    pub fn batch<T>(&mut self, f: impl FnOnce(&mut Book) -> Result<T, StoreError>) -> Result<T, StoreError> {
        if self.saved.is_some() {
            return f(self);
        }
        write_failed("create the book folder", fs::create_dir_all(&self.root))?;
        set_mode(&self.root, 0o700);
        let lock = self.root.join(".write.lock");
        let mut lock_options = fs::OpenOptions::new();
        lock_options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            lock_options.mode(0o600);
        }
        let file = write_failed("open the book lock", lock_options.open(&lock))?;
        set_mode(&lock, 0o600);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {
                    if std::time::Instant::now() >= deadline {
                        return Err(StoreError::new("memory_busy", "The memory book is busy: another writer has its lock", 503));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(std::fs::TryLockError::Error(error)) => {
                    return write_failed("lock the memory book", Err(error));
                }
            }
        }
        self.saved = Some(HashSet::new());
        let result = f(self);
        self.saved = None;
        drop(file);
        result
    }

    /// Append a whole section at once, without deduplication.
    pub fn append_section(&mut self, rel: &str, heading: &str, lines: &[String], date: &str, summary: Option<&str>) -> Result<(), StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.append_section(rel, heading, lines, date, summary));
        }
        let mut raw = match self.read_raw(rel) {
            Some(raw) => raw,
            None => {
                let chapter = Path::new(rel).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let title = title_case(&chapter);
                let summary = summary.map(str::to_string).unwrap_or_else(|| title.clone());
                format!("---\nsummary: {summary}\n---\n# {title}\n")
            }
        };
        let bullets: Vec<String> = lines
            .iter()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|l| !l.is_empty())
            .map(|l| format!("- {date} · {l}"))
            .collect();
        raw = raw.trim_end().to_string();
        self.write(rel, &format!("{raw}\n\n## {heading}\n{}", bullets.join("\n")))
    }

    /// The bullets an edit refers to: the exact one when it exists, else every bullet containing `old`.
    pub fn resolve(&self, old: &str, projects: &[String]) -> Vec<Bullet> {
        let target = normalize(&clean_fact(old));
        if target.is_empty() {
            return Vec::new();
        }
        let all = self.bullets(Some(projects));
        if let Some(exact) = all.iter().find(|b| b.norm == target) {
            return vec![exact.clone()];
        }
        all.into_iter().filter(|b| b.norm.contains(&target)).collect()
    }

    /// resolve(), narrowed to one chapter: the same exact-then-substring rule inside it.
    pub fn resolve_in(&self, old: &str, projects: &[String], rel: &str) -> Vec<Bullet> {
        let target = normalize(&clean_fact(old));
        if target.is_empty() {
            return Vec::new();
        }
        let all: Vec<Bullet> = self.bullets(Some(projects)).into_iter().filter(|b| b.rel == rel).collect();
        if let Some(exact) = all.iter().find(|b| b.norm == target) {
            return vec![exact.clone()];
        }
        all.into_iter().filter(|b| b.norm.contains(&target)).collect()
    }

    /// Replace (or with text None, delete) one resolved bullet; returns the chapter touched.
    pub fn change(&mut self, hit: &Bullet, text: Option<&str>) -> Result<Option<String>, StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.change(hit, text));
        }
        let raw = self.read_raw(&hit.rel).unwrap_or_default();
        let mut lines: Vec<String> = raw.split('\n').map(str::to_string).collect();
        let Some(i) = lines.iter().position(|l| l == &hit.line) else { return Ok(None) };
        self.backup(&hit.rel)?;
        match text {
            None => {
                lines.remove(i);
                let next = lines.get(i).map(|l| l.trim().to_string()).unwrap_or_default();
                if lines.get(i.wrapping_sub(1)).is_some_and(|l| l.starts_with("## ")) && (next.is_empty() || next.starts_with("## ")) {
                    lines.remove(i - 1);
                    let i = i - 1;
                    if lines.get(i.wrapping_sub(1)).is_some_and(|l| l.trim().is_empty()) && lines.get(i).map(|l| l.trim().is_empty()).unwrap_or(true) {
                        lines.remove(i - 1);
                    }
                }
            }
            Some(text) => lines[i] = format!("- {} · {}", today(), clean_fact(text)),
        }
        self.write(&hit.rel, &lines.join("\n"))?;
        Ok(Some(hit.rel.clone()))
    }

    /// Replace a whole chapter (consolidation, undo); the old text goes to .history/.
    pub fn replace_chapter(&mut self, rel: &str, content: &str) -> Result<(), StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.replace_chapter(rel, content));
        }
        self.backup(rel)?;
        self.write(rel, content)
    }

    pub fn appendix_rel(&self, scope: Scope, slug: &str, project: Option<&str>) -> String {
        match scope {
            Scope::User => format!("user/appendix/{slug}.md"),
            Scope::Project => format!("projects/{}/appendix/{slug}.md", project.unwrap_or("")),
        }
    }

    pub fn appendices(&self, projects: Option<&[String]>) -> Vec<Appendix> {
        let mut out = Vec::new();
        let read_dir = |dir: &str, scope: Scope, project: Option<&str>, out: &mut Vec<Appendix>| {
            let mut names: Vec<String> = match fs::read_dir(self.root.join(dir).join("appendix")) {
                Ok(entries) => entries.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".md")).collect(),
                Err(_) => return,
            };
            names.sort();
            for name in names {
                let rel = format!("{dir}/appendix/{name}");
                let Some(raw) = self.read_raw(&rel) else { continue };
                let fm = frontmatter(&raw);
                let field = |k: &str| fm.as_ref().map(|(f, _)| field_of(f, k)).unwrap_or_default();
                let rest = fm.as_ref().map(|(_, start)| raw[*start..].to_string()).unwrap_or_else(|| raw.clone());
                let title = rest.lines().find_map(|l| l.strip_prefix("# ")).map(|t| t.trim().to_string()).unwrap_or_else(|| Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
                let title_line = rest.lines().next().unwrap_or("");
                let body_text = if title_line.starts_with("# ") {
                    rest[title_line.len()..].trim().to_string()
                } else {
                    rest.trim().to_string()
                };
                let summary = {
                    let s = field("summary");
                    if s.is_empty() { title.clone() } else { s }
                };
                out.push(Appendix {
                    rel,
                    scope,
                    project: project.map(str::to_string),
                    slug: Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                    title,
                    summary,
                    date: field("date"),
                    session: field("session"),
                    body: body_text,
                    raw,
                });
            }
        };
        read_dir("user", Scope::User, None, &mut out);
        let mut ids: Vec<String> = match fs::read_dir(self.root.join("projects")) {
            Ok(entries) => entries.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).collect(),
            Err(_) => Vec::new(),
        };
        ids.sort();
        for id in ids {
            if let Some(wanted) = projects {
                if !wanted.iter().any(|w| w == &id) {
                    continue;
                }
            }
            read_dir(&format!("projects/{id}"), Scope::Project, Some(&id), &mut out);
        }
        out
    }

    /// Write an appendix, replacing one with the same title; its old text goes to .history/.
    pub fn write_appendix(&mut self, scope: Scope, title: &str, summary: &str, body: &str, opts: AppendixOptions<'_>) -> Result<(String, bool), StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.write_appendix(scope, title, summary, body, opts));
        }
        let rel = self.appendix_rel(scope, &kebab(title), opts.project);
        let replaced = self.read_raw(&rel).is_some();
        if replaced {
            self.backup(&rel)?;
        }
        let one = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut head = vec![format!("summary: {}", one(summary)), format!("date: {}", opts.date.map(str::to_string).unwrap_or_else(today))];
        if let Some(session) = opts.session {
            head.push(format!("session: {session}"));
        }
        let content = format!("---\n{}\n---\n# {}\n\n{}\n", head.join("\n"), one(title), body.trim());
        self.write(&rel, &content)?;
        Ok((rel, replaced))
    }

    /// Delete an appendix; its text goes to .history/. False when there is none.
    pub fn remove_appendix(&mut self, rel: &str) -> Result<bool, StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.remove_appendix(rel));
        }
        if self.read_raw(rel).is_none() {
            return Ok(false);
        }
        self.backup(rel)?;
        write_failed("delete the appendix", fs::remove_file(self.root.join(rel)))?;
        Ok(true)
    }

    /// Move one project chapter to another project. Keeps the text; "" on a bad path or occupied target.
    pub fn move_chapter(&mut self, old_rel: &str, new_project: &str) -> Result<String, StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.move_chapter(old_rel, new_project));
        }
        let parts: Vec<&str> = old_rel.split('/').collect();
        if parts.len() != 3 || parts[0] != "projects" || parts[1].is_empty() || !parts[2].ends_with(".md") || parts[2].len() <= 3 || parts[2].contains('/') {
            return Ok(String::new());
        }
        let from = parts[1];
        let chapter_file = parts[2];
        if from == new_project {
            return Ok(String::new());
        }
        if self.read_raw(old_rel).is_none() {
            return Ok(String::new());
        }
        let new_rel = format!("projects/{}/{chapter_file}", kebab(new_project));
        if self.read_raw(&new_rel).is_some() {
            return Ok(String::new());
        }
        let new_dir = self.root.join("projects").join(kebab(new_project));
        write_failed("create the project folder", fs::create_dir_all(&new_dir))?;
        set_mode(&new_dir, 0o700);
        self.backup(old_rel)?;
        write_failed("move the chapter", fs::rename(self.root.join(old_rel), new_dir.join(chapter_file)))?;
        Ok(new_rel)
    }

    /// Regenerate INDEX.md: every chapter's summary and headings, then every appendix.
    pub fn write_index(&mut self) -> Result<(), StoreError> {
        if self.saved.is_none() {
            return self.batch(|book| book.write_index());
        }
        let mut lines = vec![
            "# Memory index".to_string(),
            String::new(),
            "Generated — do not edit. Chapters and their sections, then appendices; read one with the memory tool.".to_string(),
            String::new(),
        ];
        let chapters = self.chapters(None);
        let appendices = self.appendices(None);
        let group = |title: &str, list: &[&Chapter], apps: &[&Appendix], lines: &mut Vec<String>| {
            if list.is_empty() && apps.is_empty() {
                return;
            }
            lines.push(format!("## {title}"));
            lines.push(String::new());
            for c in list {
                let heads: Vec<&str> = c.sections.iter().map(|s| s.heading.as_str()).collect();
                let heading = if heads.is_empty() { "empty".to_string() } else { heads.join(", ") };
                let summary = if c.summary.is_empty() { &c.title } else { &c.summary };
                lines.push(format!("- {} — {} ({})", c.rel, summary, heading));
            }
            for a in apps {
                lines.push(format!("- {} — {}", a.rel, a.summary));
            }
            lines.push(String::new());
        };
        let user_chapters: Vec<&Chapter> = chapters.iter().filter(|c| c.scope == Scope::User).collect();
        let user_apps: Vec<&Appendix> = appendices.iter().filter(|a| a.scope == Scope::User).collect();
        group("You", &user_chapters, &user_apps, &mut lines);
        let mut ids: Vec<String> = Vec::new();
        for c in chapters.iter().filter_map(|c| c.project.clone()).chain(appendices.iter().filter_map(|a| a.project.clone())) {
            if !ids.contains(&c) {
                ids.push(c);
            }
        }
        ids.sort();
        for id in ids {
            let cs: Vec<&Chapter> = chapters.iter().filter(|c| c.project.as_deref() == Some(id.as_str())).collect();
            let as_: Vec<&Appendix> = appendices.iter().filter(|a| a.project.as_deref() == Some(id.as_str())).collect();
            group(&format!("Project {id}"), &cs, &as_, &mut lines);
        }
        self.write("INDEX.md", &lines.join("\n"))
    }
}

pub struct AddOptions<'a> {
    pub project: Option<&'a str>,
    pub summary: Option<&'a str>,
    pub date: Option<&'a str>,
}
impl Default for AddOptions<'_> {
    fn default() -> Self {
        Self { project: None, summary: None, date: None }
    }
}

pub struct AppendixOptions<'a> {
    pub project: Option<&'a str>,
    pub session: Option<&'a str>,
    pub date: Option<&'a str>,
}
impl Default for AppendixOptions<'_> {
    fn default() -> Self {
        Self { project: None, session: None, date: None }
    }
}

fn title_case(chapter: &str) -> String {
    let spaced = chapter.replace(['-', '_'], " ");
    let mut out = String::new();
    let mut cap = true;
    for c in spaced.chars() {
        if cap && (c.is_alphabetic() || c.is_ascii_digit()) {
            out.extend(c.to_uppercase());
            cap = false;
        } else {
            out.push(c);
            if !c.is_alphanumeric() {
                cap = true;
            }
        }
    }
    out
}

/// Split text before each "## " heading line, keeping the heading with its section.
fn split_headings(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for line in text.split_inclusive('\n') {
        if line.starts_with("## ") && !current.is_empty() {
            let trimmed = current.trim_end().to_string();
            parts.push(trimmed);
            current = String::new();
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        parts.push(current.trim_end().to_string());
    }
    parts
}

/// Remove a file as a write failure when it cannot be done (undo of a created chapter).
pub fn remove_file_failed(path: &Path) -> Result<(), StoreError> {
    write_failed("remove the memory book file", fs::remove_file(path))
}

/// Wrap an I/O failure as the route's 500 with a plain sentence (no server paths).
fn write_failed<T>(action: &str, result: std::io::Result<T>) -> Result<T, StoreError> {
    result.map_err(|error| StoreError::new("memory_write_failed", format!("Could not {action}: {error}"), 500))
}

fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    set_mode(path, 0o600);
    Ok(())
}

/// An ISO-8601-like stamp with ':' and '.' replaced by '-', as pi-book's backup names are.
fn iso_stamp() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let (year, month, day, hour, min, sec, millis) = civil_from_secs(now.as_secs() as i64);
    let ms = now.subsec_millis();
    let _ = millis;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}-{min:02}-{sec:02}-{ms:03}Z")
}

fn iso_date(secs: i64) -> String {
    let (year, month, day, _, _, _, _) = civil_from_secs(secs);
    format!("{year:04}-{month:02}-{day:02}")
}

/// UTC civil time from Unix seconds (Howard Hinnant's algorithm), no chrono needed in core.
fn civil_from_secs(secs: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d, (rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32, 0)
}


/// The JSON shape a status route reports: counts from the book, computed without writes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BookCounts {
    pub chapters: usize,
    pub notes: usize,
    pub journal_digests: usize,
    pub appendices: usize,
}

pub fn counts(book: &Book) -> BookCounts {
    let chapters = book.chapters(None);
    let appendices = book.appendices(None);
    let mut notes = 0;
    let mut journal_digests = 0;
    for c in &chapters {
        for s in &c.sections {
            notes += s.text.split('\n').skip(1).filter(|l| l.starts_with("- ")).count();
        }
        if c.chapter == JOURNAL && c.scope == Scope::Project {
            journal_digests += c.sections.len();
        }
    }
    BookCounts { chapters: chapters.len(), notes, journal_digests, appendices: appendices.len() }
}


fn git_sync(args: &[&str], cwd: &Path) -> Option<String> {
    let mut command = crate::process::command("git", &[]);
    // GIT_DIR and its kin would answer for another repository (git.rs drops them too).
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) { command.env_remove(name); }
    let output = command
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "gc.auto=0"])
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn is_scratch(cwd: &str) -> bool {
    let resolved = std::path::absolute(cwd).unwrap_or_else(|_| PathBuf::from(cwd));
    let dir = resolved.to_string_lossy().to_string();
    if cfg!(windows) { return resolved.starts_with(std::env::temp_dir()); }
    let mut scratch = vec!["/tmp".to_string(), "/var/tmp".to_string()];
    if let Ok(tmp) = std::env::var("TMPDIR") {
        let trimmed = tmp.trim_end_matches('/').to_string();
        if !trimmed.is_empty() {
            scratch.push(trimmed);
        }
    }
    scratch.iter().any(|t| dir == *t || dir.starts_with(&format!("{t}/")))
}

/// Stable project id: the git remote (the same repo matches on every machine, wherever it is
/// checked out), else the repo root's name, else one "machine" bucket for every non-git
/// directory. "" in a temp directory: no project there, only the user's chapters.
pub fn project_id(cwd: &str) -> String {
    if cwd.is_empty() || is_scratch(cwd) {
        return String::new();
    }
    let dir = Path::new(cwd);
    if let Some(url) = git_sync(&["remote", "get-url", "origin"], dir).filter(|url| !url.is_empty()) {
        let without_scheme = match url.find("://") {
            Some(at) if url[..at].chars().all(|c| c.is_ascii_lowercase() || c == '+') => &url[at + 3..],
            _ => url.as_str(),
        };
        let without_user = match without_scheme.find('@') {
            Some(at) => &without_scheme[at + 1..],
            None => without_scheme,
        };
        let without_git = without_user.strip_suffix(".git").unwrap_or(without_user);
        let slashed = without_git.replacen(':', "/", 1);
        return crate::book::text::kebab(&slashed.replace('/', "-"));
    }
    if let Some(top) = git_sync(&["rev-parse", "--show-toplevel"], dir).filter(|top| !top.is_empty())
        && let Some(name) = Path::new(&top).file_name()
    {
        return crate::book::text::kebab(&name.to_string_lossy());
    }
    "machine".to_string()
}
