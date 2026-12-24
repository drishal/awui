//! Recall and budgeted reads over the memory book (src/server/book/recall.ts): one recall
//! function builds the hidden `<memory>…</memory>` block for a prompt, and the memory tool's
//! search shares the same budgeted bullet read so the two agree on which note is relevant.
//! Appends answer by summary only. Lengths count UTF-16 units, as the TypeScript strings do.
use super::book::{Appendix, Book, Chapter, Scope, Section};
use super::privacy::looks_secret;
use super::search::{bullet_units, chunk_sections, section_lines, Chunk, KeywordIndex};
use crate::envelope::{MEMORY_BEGIN, MEMORY_END};

/// JavaScript's `string.length`: UTF-16 code units.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// JavaScript's `string.slice(0, max)` in UTF-16 code units, never splitting a character.
pub fn slice_utf16(text: &str, max: usize) -> String {
    let mut units = 0usize;
    let mut out = String::new();
    for ch in text.chars() {
        let next = ch.len_utf16();
        if units + next > max {
            break;
        }
        units += next;
        out.push(ch);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOptions {
    pub budget_tokens: usize,
    pub unit: &'static str,
    pub skip: Vec<String>,
    pub neighbors: usize,
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self { budget_tokens: 800, unit: "bullet", skip: Vec::new(), neighbors: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadGroup {
    pub section: Section,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadResult {
    pub groups: Vec<ReadGroup>,
    pub tokens: usize,
    pub mode: &'static str,
    pub error: Option<String>,
}

const MAX_UNITS: usize = 400;

/// Rank bullet (or section) units and pack the best ones into a token budget, keeping each
/// note's heading.
pub fn read_units(book: &Book, query: &str, projects: Option<&[String]>, opts: &ReadOptions) -> ReadResult {
    let sections: Vec<Section> = book
        .chapters(projects)
        .into_iter()
        .flat_map(|c| c.sections)
        .filter(|s| !opts.skip.contains(&s.id))
        .collect();
    let bullet = opts.unit == "bullet";
    let units = if bullet { bullet_units(&sections) } else { chunk_sections(&sections) };
    let index = KeywordIndex;
    let error = if looks_secret(query) { Some("sensitive query skipped".to_string()) } else { None };
    let hits = index.search(&units, query, units.len().min(MAX_UNITS));
    let keep: Vec<_> = hits.into_iter().filter(|h| !opts.skip.contains(&h.chunk.section.id)).collect();
    let budget = opts.budget_tokens * 4;
    let mut groups: Vec<(String, Section, Vec<usize>, Vec<String>)> = Vec::new();
    let mut used = 0usize;
    for h in keep {
        let id = h.chunk.section.id.clone();
        let position = groups.iter().position(|(key, _, _, _)| key == &id);
        let all: Vec<String> = match position {
            Some(at) => groups[at].3.clone(),
            None if bullet => section_lines(&h.chunk.section),
            None => Vec::new(),
        };
        let add: Vec<(usize, String)> = if bullet {
            let n = opts.neighbors;
            let i = h.chunk.line.unwrap_or(0);
            let low = i.saturating_sub(n);
            let high = all.len().saturating_sub(1).min(i + n);
            let mut add = Vec::new();
            if !all.is_empty() {
                for j in low..=high {
                    let picked = position.is_some_and(|at| groups[at].2.contains(&j));
                    if !picked {
                        if let Some(text) = all.get(j) {
                            add.push((j, text.clone()));
                        }
                    }
                }
            }
            add
        } else {
            let picked = position.map_or(0, |at| groups[at].2.len());
            let rest = h.chunk.text.split('\n').skip(1).collect::<Vec<_>>().join("\n");
            vec![(picked, rest)]
        };
        if add.is_empty() {
            continue;
        }
        let head = if position.is_some() {
            0
        } else {
            utf16_len(&h.chunk.section.rel) + utf16_len(&h.chunk.section.heading) + 8
        };
        let cost: usize = head + add.iter().map(|(_, text)| utf16_len(text) + 1).sum::<usize>();
        if used + cost > budget {
            continue;
        }
        let at = match position {
            Some(at) => at,
            None => {
                groups.push((id, h.chunk.section.clone(), Vec::new(), all));
                groups.len() - 1
            }
        };
        for (i, text) in add {
            if !groups[at].2.contains(&i) {
                groups[at].2.push(i);
            }
            if !bullet {
                while groups[at].3.len() <= i {
                    groups[at].3.push(String::new());
                }
                groups[at].3[i] = text;
            }
        }
        used += cost;
        if budget.saturating_sub(used) < 40 {
            break;
        }
    }
    let out: Vec<ReadGroup> = groups
        .into_iter()
        .map(|(_, section, mut picked, all)| {
            picked.sort_unstable();
            let lines = picked.into_iter().map(|i| all.get(i).cloned().unwrap_or_default()).collect();
            ReadGroup { section, lines }
        })
        .collect();
    ReadResult { groups: out, tokens: (used as f64 / 4.0).round() as usize, mode: "keyword", error }
}

/// Appendices as synthetic sections, so appendix summaries rank through the same index.
pub fn appendix_units(appendices: &[Appendix]) -> Vec<Chunk> {
    let sections: Vec<Section> = appendices
        .iter()
        .map(|a| Section {
            id: a.rel.clone(),
            rel: a.rel.clone(),
            chapter: "appendix".to_string(),
            scope: a.scope,
            project: a.project.clone(),
            heading: a.summary.clone(),
            text: format!("## {}\n{}\n{}", a.summary, a.title, a.body),
        })
        .collect();
    chunk_sections(&sections)
}

/// Appendices matching a query, best first, one entry per appendix (summaries only).
pub fn find_appendices(book: &Book, query: &str, projects: Option<&[String]>, k: usize) -> Vec<Appendix> {
    let all = book.appendices(projects);
    if all.is_empty() {
        return Vec::new();
    }
    let chunks = appendix_units(&all);
    let index = KeywordIndex;
    let hits = index.search(&chunks, query, chunks.len());
    let mut out: Vec<Appendix> = Vec::new();
    for h in hits {
        if let Some(a) = all.iter().find(|x| x.rel == h.chunk.section.rel)
            && !out.iter().any(|x| x.rel == a.rel)
        {
            out.push(a.clone());
        }
        if out.len() >= k {
            break;
        }
    }
    out
}

/// Recall shows at most this many lines of each recent digest.
const DIGEST_LINES: usize = 5;
const RECALL_APPENDICES: usize = 2;

fn digest_rank(b: &str) -> usize {
    let lower = b.to_ascii_lowercase();
    for (index, key) in ["open", "next", "decided", "failed", "tried", "done"].iter().enumerate() {
        if lower.starts_with(key) && lower[key.len()..].starts_with(':') {
            return index;
        }
    }
    6
}

#[derive(Debug, Clone, Default)]
pub struct RecallOptions {
    pub sid: Option<String>,
    pub budget_tokens: Option<usize>,
    pub max_chars: Option<usize>,
    pub ttl_days: Option<usize>,
}

/// The `<memory>…</memory>` block for one prompt, in pi-book's exact shape, or "" when there
/// is nothing to say: matching notes first, recent journal digests next, matching appendix
/// summaries after, and the table of contents with whatever room is left.
pub fn recall(book: &Book, prompt: &str, project: &str, opts: &RecallOptions) -> String {
    let budget_tokens = opts.budget_tokens.unwrap_or(600);
    let max_chars = opts.max_chars.unwrap_or(4800);
    let ttl_days = opts.ttl_days.unwrap_or(30);
    // A key pasted into a prompt is not a query, and what it would match is not worth sending back beside it.
    if looks_secret(prompt) {
        return String::new();
    }
    // A temp folder has no project: the notes about the person still apply.
    let projects: Vec<String> = if project.is_empty() { Vec::new() } else { vec![project.to_string()] };
    let all = book.chapters(Some(&projects));
    let chapters: Vec<Chapter> = all.iter().filter(|c| c.chapter != "journal").cloned().collect();
    let journal = if project.is_empty() { Vec::new() } else { book.journal(project) };
    let recent: Vec<_> = journal
        .iter()
        .filter(|e| opts.sid.as_deref() != Some(e.sid.as_str()))
        .rev()
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if chapters.is_empty() && recent.is_empty() {
        return String::new();
    }
    let mut toc: Vec<String> = chapters
        .iter()
        .filter(|c| c.scope == Scope::Project)
        .map(|c| {
            let heads: Vec<&str> = c.sections.iter().map(|s| s.heading.as_str()).collect();
            let summary = if !c.summary.is_empty() && c.summary != c.title { format!(" — {}", c.summary) } else { String::new() };
            let listed = heads.iter().take(6).copied().collect::<Vec<_>>().join(", ");
            let more = if heads.len() > 6 { format!(", +{}", heads.len() - 6) } else { String::new() };
            format!("- {}{} [{listed}{more}]", c.rel, summary)
        })
        .collect();
    let user_chapters: Vec<&str> = chapters.iter().filter(|c| c.scope == Scope::User).map(|c| c.chapter.as_str()).collect();
    if !user_chapters.is_empty() {
        toc.insert(0, format!("- user/: {} (read \"user/<name>.md\")", user_chapters.join(", ")));
    }
    let mut app_dirs: Vec<(String, usize)> = Vec::new();
    for a in book.appendices(Some(&projects)) {
        let dir = match a.rel.rfind('/') {
            Some(at) => a.rel[..at].to_string(),
            None => String::new(),
        };
        if let Some((_, count)) = app_dirs.iter_mut().find(|(key, _)| key == &dir) {
            *count += 1;
        } else {
            app_dirs.push((dir, 1));
        }
    }
    for (dir, n) in app_dirs {
        toc.push(format!("- {dir}/ — {n} long write-up{} (search finds them by summary and text; read one by path)", if n == 1 { "" } else { "s" }));
    }
    let journal_count = if project.is_empty() { 0 } else { journal.len() };
    if journal_count > 0 {
        let expires = if ttl_days == 0 { "∞".to_string() } else { ttl_days.to_string() };
        toc.push(format!(
            "- {} — digests of the last {journal_count} session{} (expire after {expires} days)",
            book.journal_rel(project),
            if journal_count == 1 { "" } else { "s" }
        ));
    }
    let mut lines: Vec<String> = vec![MEMORY_BEGIN.to_string()];
    let end = format!("\n{MEMORY_END}");
    let mut remaining = max_chars as isize - utf16_len(&lines.join("\n")) as isize - utf16_len(&end) as isize;
    if remaining < 1 {
        return String::new();
    }
    // A note may quote the tag; inside the block it would end it early and show the rest as the person's words.
    let append = |raw: &str, lines: &mut Vec<String>, remaining: &mut isize| -> bool {
        let block = escape_memory_tags(raw);
        let length = utf16_len(&block) as isize;
        if length + 1 > *remaining || looks_secret(&block) {
            return false;
        }
        lines.push(block);
        *remaining -= length + 1;
        true
    };
    let skip: Vec<String> = all
        .iter()
        .filter(|c| c.chapter == "journal")
        .flat_map(|c| c.sections.iter().map(|s| s.id.clone()))
        .collect();
    let budget = (budget_tokens as isize).min((remaining - 20).div_euclid(4).max(0)) as usize;
    let r = read_units(book, prompt, Some(&projects), &ReadOptions { budget_tokens: budget, unit: "bullet", skip, neighbors: 0 });
    for g in r.groups {
        let source = format!("{} › {}", g.section.rel, g.section.heading);
        let block = format!("[{source}]\n{}", g.lines.join("\n"));
        append(&block, &mut lines, &mut remaining);
    }
    for e in recent {
        let mut ranked: Vec<String> = e
            .bullets
            .iter()
            .map(|b| strip_digest_date(b))
            .collect();
        ranked.sort_by_key(|b| digest_rank(b));
        ranked.truncate(DIGEST_LINES);
        let heading_text = strip_sid_tag(&e.heading);
        let mut heading = format!("[Journal · {heading_text}]\n");
        for bullet in ranked {
            if !append(&format!("{heading}- {bullet}"), &mut lines, &mut remaining) {
                continue;
            }
            heading.clear();
        }
    }
    if remaining > 60 {
        let apps = find_appendices(book, prompt, Some(&projects), RECALL_APPENDICES);
        for a in apps {
            append(&format!("Appendix: {} — {}", a.rel, a.summary), &mut lines, &mut remaining);
        }
    }
    for line in toc.iter().take(30) {
        append(line, &mut lines, &mut remaining);
    }
    if lines.len() == 1 {
        return String::new();
    }
    format!("{}{end}", lines.join("\n"))
}

/// `<(?=\/?memory>)` case-insensitively becomes `‹`, so a note cannot end the block early.
fn escape_memory_tags(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut i = 0usize;
    while i < raw.len() {
        if bytes[i] == b'<' {
            let rest = &lower[i + 1..];
            if rest.starts_with("memory>") {
                out.push('‹');
                i += 1;
                continue;
            }
            if rest.starts_with("/memory>") {
                out.push('‹');
                i += 1;
                continue;
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `/^- \d{4}-\d{2}-\d{2} · /`
fn strip_digest_date(bullet: &str) -> String {
    let rest = bullet.strip_prefix("- ").unwrap_or(bullet);
    let b = rest.as_bytes();
    if b.len() >= 14 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5..7].iter().all(u8::is_ascii_digit) && b[7] == b'-' && b[8..10].iter().all(u8::is_ascii_digit) && rest[10..].starts_with(" · ") {
        return rest[14..].to_string();
    }
    bullet.to_string()
}

/// `/\s*\[s:[\w-]+\]$/`
fn strip_sid_tag(heading: &str) -> String {
    let trimmed = heading.trim_end();
    if let Some(at) = trimmed.rfind("[s:")
        && trimmed.ends_with(']')
    {
        let sid = &trimmed[at + 3..trimmed.len() - 1];
        if !sid.is_empty() && sid.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return trimmed[..at].trim_end().to_string();
        }
    }
    trimmed.to_string()
}
