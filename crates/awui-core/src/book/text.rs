//! Pure wording and parsing rules for the memory book: fact cleanup, bullet
//! normalization, kebab names, the capture reply parsers, and the overlap and
//! quote checks that refuse a reworded note or an inferred preference. Port of
//! pi-book's memory.ts rules; no model or disk work.
use std::time::{SystemTime, UNIX_EPOCH};

use super::book::{Book, Scope};
use super::store::StoreError;
use super::privacy::looks_secret;
use super::search::tokenize;

pub const MAX_FACT: usize = 300;
pub const MAX_BULLET: usize = 240;
pub const MAX_OPS: usize = 8;
pub const MAX_APPENDIX: usize = 6000;
pub const MAX_SUMMARY: usize = 200;
pub const NEAR_DUP: f64 = 0.85;
const REWORD: f64 = 1.0;

/// The date prefix a bullet may carry: `- ` or nothing, `YYYY-MM-DD`, ` · `.
fn strip_bullet_date(text: &str) -> String {
    let rest = text.strip_prefix("- ").unwrap_or(text);
    let bytes = rest.as_bytes();
    if bytes.len() >= 14 && bytes[4] == b'-' && bytes[7] == b'-' && &bytes[10..14] == " · ".as_bytes() && bytes[..4].iter().all(u8::is_ascii_digit) && bytes[5..7].iter().all(u8::is_ascii_digit) && bytes[8..10].iter().all(u8::is_ascii_digit) {
        return rest[14..].to_string();
    }
    text.to_string()
}

pub fn today() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}

/// Lowercase, collapse whitespace, drop the date prefix and trailing punctuation.
pub fn normalize(text: &str) -> String {
    let lowered = strip_bullet_date(text).to_lowercase();
    let collapsed = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.trim_end_matches(['.', ';', ',', '!']).trim().to_string()
}

/// A fact as stored after the date: one line, without a bullet or date the model copied in.
pub fn clean_fact(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    let after_bullet = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")).or_else(|| trimmed.strip_prefix("• ")).unwrap_or(trimmed).trim_start();
    // ^(?:\d{4}-\d{2}-\d{2}\s*[·:-]\s*)+
    let mut rest = after_bullet;
    loop {
        let b = rest.as_bytes();
        if b.len() >= 11 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5..7].iter().all(u8::is_ascii_digit) && b[7] == b'-' && b[8..10].iter().all(u8::is_ascii_digit) {
            let mut i = 10;
            while i < rest.len() && rest.as_bytes()[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < rest.len() {
                let ch = rest[i..].chars().next().unwrap();
                if ch == '·' || ch == ':' || ch == '-' {
                    let mut j = i + ch.len_utf8();
                    while j < rest.len() && rest.as_bytes()[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    rest = &rest[j..];
                    continue;
                }
            }
        }
        break;
    }
    rest.trim().to_string()
}

pub fn kebab(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-').to_string();
    let cut: String = trimmed.chars().take(48).collect();
    if cut.is_empty() { "notes".to_string() } else { cut }
}

/// One edit proposed by capture or asked for through the route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Add { scope: Scope, chapter: String, section: String, text: String, summary: Option<String>, quote: Option<String> },
    Update { old: String, text: String },
    Delete { old: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub op: Op,
    pub ok: bool,
    pub note: String,
}

/// Word overlap (Jaccard, stopwords dropped) — near 1 means the same note reworded.
pub fn overlap(a: &str, b: &str) -> f64 {
    let x: std::collections::HashSet<String> = tokenize(a).into_iter().collect();
    let y: std::collections::HashSet<String> = tokenize(b).into_iter().collect();
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    let both = x.iter().filter(|t| y.contains(*t)).count();
    both as f64 / (x.len() + y.len() - both) as f64
}

/// True when the quote's words nearly all appear in one user line of the transcript.
pub fn quoted(quote: &str, transcript: &str) -> bool {
    let q: std::collections::HashSet<String> = tokenize(quote).into_iter().collect();
    if q.is_empty() {
        return false;
    }
    transcript.split('\n').filter(|l| l.starts_with("User: ")).any(|l| {
        let words: std::collections::HashSet<String> = tokenize(l).into_iter().collect();
        let n = q.iter().filter(|w| words.contains(*w)).count();
        n as f64 / q.len() as f64 >= 0.8
    })
}

/// The "journal" array of a capture reply; None when absent or null.
pub fn parse_journal(text: &str) -> Option<Vec<String>> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end <= start {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&text[start..=end]).ok()?;
    let array = value.get("journal")?.as_array()?;
    Some(array.iter().filter_map(|v| v.as_str()).filter(|s| !s.trim().is_empty()).map(str::to_string).collect())
}

/// The ops array of a capture reply, keeping only add/update/delete objects.
pub fn parse_ops(text: &str) -> Vec<Op> {
    let Some(start) = text.find('{') else { return Vec::new() };
    let Some(end) = text.rfind('}') else { return Vec::new() };
    if end <= start {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text[start..=end]) else { return Vec::new() };
    let Some(array) = value.get("ops").and_then(|o| o.as_array()) else { return Vec::new() };
    array
        .iter()
        .filter_map(|o| {
            let kind = o.get("op")?.as_str()?;
            let s = |k: &str| o.get(k).and_then(|v| v.as_str()).map(str::to_string);
            match kind {
                "add" => Some(Op::Add {
                    scope: Scope::parse(s("scope").as_deref().unwrap_or("user")).unwrap_or(Scope::User),
                    chapter: s("chapter").unwrap_or_default(),
                    section: s("section").unwrap_or_default(),
                    text: s("text").unwrap_or_default(),
                    summary: s("summary"),
                    quote: s("quote"),
                }),
                "update" => Some(Op::Update { old: s("old").unwrap_or_default(), text: s("text").unwrap_or_default() }),
                "delete" => Some(Op::Delete { old: s("old").unwrap_or_default() }),
                _ => None,
            }
        })
        .collect()
}

fn is_this_project(text: &str) -> bool {
    // \b(?:this|the current) (?:repo|repository|project|codebase|workspace)\b
    let lower = text.to_lowercase();
    for prefix in ["this ", "the current "] {
        for noun in ["repo", "repository", "project", "codebase", "workspace"] {
            let needle = format!("{prefix}{noun}");
            let mut from = 0;
            while let Some(at) = lower[from..].find(&needle) {
                let start = from + at;
                let end = start + needle.len();
                let before_ok = start == 0 || !lower.as_bytes()[start - 1].is_ascii_alphanumeric() && lower.as_bytes()[start - 1] != b'_';
                let after_ok = end == lower.len() || !lower.as_bytes()[end].is_ascii_alphanumeric() && lower.as_bytes()[end] != b'_';
                if before_ok && after_ok {
                    return true;
                }
                from = start + 1;
            }
        }
    }
    false
}

/// Validate and apply ops inside one batch; refusals are sentences and nothing throws.
pub fn apply_ops(book: &mut Book, ops: &[Op], project: &str, date: Option<&str>, max_ops: Option<usize>) -> Result<Vec<Applied>, StoreError> {
    apply_ops_in(book, ops, project, date, max_ops, None)
}

/// Like apply_ops, but update/delete only match inside `rel` when it is given.
pub fn apply_ops_in(book: &mut Book, ops: &[Op], project: &str, date: Option<&str>, max_ops: Option<usize>, rel: Option<&str>) -> Result<Vec<Applied>, StoreError> {
    book.batch(|book| apply_ops_locked(book, ops, project, date, max_ops, rel))
}

fn apply_ops_locked(book: &mut Book, ops: &[Op], project: &str, date: Option<&str>, max_ops: Option<usize>, rel_filter: Option<&str>) -> Result<Vec<Applied>, StoreError> {
    let mut out = Vec::new();
    for op in ops.iter().take(max_ops.unwrap_or(MAX_OPS)) {
        let text = match op {
            Op::Add { text, .. } | Op::Update { text, .. } => clean_fact(text),
            Op::Delete { .. } => String::new(),
        };
        let strings = match op {
            Op::Add { chapter, section, text, summary, quote, .. } => vec![chapter, section, text, summary.as_deref().unwrap_or(""), quote.as_deref().unwrap_or("")],
            Op::Update { old, text } => vec![old.as_str(), text.as_str()],
            Op::Delete { old } => vec![old.as_str()],
        };
        if strings.iter().any(|s| !s.is_empty() && looks_secret(s)) {
            out.push(Applied { op: op.clone(), ok: false, note: "refused: looks like a credential".into() });
            continue;
        }
        if text.chars().count() > MAX_FACT {
            out.push(Applied { op: op.clone(), ok: false, note: format!("refused: over {MAX_FACT} chars") });
            continue;
        }
        match op {
            Op::Add { scope, chapter, section, summary, .. } => {
                if text.is_empty() {
                    out.push(Applied { op: op.clone(), ok: false, note: "refused: empty".into() });
                    continue;
                }
                let scope = if *scope == Scope::User && !is_this_project(&text) { Scope::User } else { Scope::Project };
                if scope == Scope::Project && project.is_empty() {
                    out.push(Applied { op: op.clone(), ok: false, note: "refused: no project here (temp directory)".into() });
                    continue;
                }
                let chapter = kebab(if chapter.is_empty() { "notes" } else { chapter });
                let section: String = if section.is_empty() { "Notes".into() } else { section.replace(['#', '\n'], " ").trim().to_string() };
                let section: String = section.chars().take(60).collect::<String>().trim().to_string();
                let section = if section.is_empty() { "Notes".to_string() } else { section };
                let rel = book.rel(scope, &chapter, if scope == Scope::Project { Some(project) } else { None });
                let added = book.add(
                    scope,
                    &chapter,
                    &section,
                    &text,
                    crate::book::book::AddOptions { project: if scope == Scope::Project { Some(project) } else { None }, summary: summary.as_deref(), date },
                )?;
                out.push(Applied { op: op.clone(), ok: added, note: if added { format!("{rel} › {section}") } else { "already recorded".into() } });
            }
            Op::Update { .. } => {
                if text.is_empty() {
                    out.push(Applied { op: op.clone(), ok: false, note: "refused: empty update".into() });
                    continue;
                }
                apply_change(book, op, project, &text, &mut out, rel_filter)?;
            }
            Op::Delete { .. } => apply_change(book, op, project, "", &mut out, rel_filter)?,
        }
    }
    if out.iter().any(|a| a.ok) {
        book.write_index()?;
    }
    Ok(out)
}

fn apply_change(book: &mut Book, op: &Op, project: &str, text: &str, out: &mut Vec<Applied>, rel_filter: Option<&str>) -> Result<(), StoreError> {
    let old = match op {
        Op::Update { old, .. } | Op::Delete { old } => old.as_str(),
        Op::Add { .. } => "",
    };
    let projects = vec![project.to_string()];
    let hits = match rel_filter {
        Some(rel) => book.resolve_in(old, &projects, rel),
        None => book.resolve(old, &projects),
    };
    if hits.is_empty() {
        out.push(Applied { op: op.clone(), ok: false, note: "no matching note".into() });
    } else if hits.len() > 1 {
        let listed: Vec<String> = hits.iter().map(|h| format!("  {} › {}", h.rel, clean_fact(&h.line).chars().take(120).collect::<String>())).collect();
        out.push(Applied { op: op.clone(), ok: false, note: format!("refused: {} notes contain that — quote one in full:\n{}", hits.len(), listed.join("\n")) });
    } else if matches!(op, Op::Update { .. }) && overlap(&hits[0].norm, &text.to_lowercase()) >= REWORD {
        out.push(Applied { op: op.clone(), ok: false, note: "refused: only rewords the note".into() });
    } else {
        let rel = book.change(&hits[0], if matches!(op, Op::Update { .. }) { Some(text) } else { None })?;
        match rel {
            Some(rel) => out.push(Applied { op: op.clone(), ok: true, note: rel }),
            None => out.push(Applied { op: op.clone(), ok: false, note: "no matching note".into() }),
        }
    }
    Ok(())
}
