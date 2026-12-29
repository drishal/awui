//! The pure side of memory capture (src/server/book/capture.ts): what a chat's settled items say
//! as a transcript, whether that run is worth a model call, the prompts pi-book sends (word for
//! word), the reply parsers with their limits, and which journal digests have expired. No network
//! or disk work here; capture.rs and model.rs in awui-http do that.
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;

use super::book::{Book, JournalEntry, Scope, JOURNAL};
use super::privacy::looks_secret;
use super::recall::{slice_utf16, utf16_len};
use super::search::{chunk_sections, KeywordIndex};
use super::text::{clean_fact, kebab, parse_journal, parse_ops, quoted, today, Applied, Op, MAX_BULLET, MAX_FACT, MAX_OPS};

pub const TRANSCRIPT_CHARS: usize = 12_000;
pub const MESSAGE_CHARS: usize = 2_000;
/// The digest bullet cap pi-book uses (memory.ts journal.maxBullets).
pub const MAX_JOURNAL_BULLETS: usize = 8;

/// Replies with nothing to remember — skipped without a model call (pi-book's ACK).
pub fn is_ack(text: &str) -> bool {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)^(?:(?:ok(?:ay)?|k|yes|yep|yeah|sure|no|nope|thanks?|thank you|thx|go ahead|go on|continue|proceed|do it|sounds good|great|nice|cool|perfect|lgtm|done|next)[\s,.!]*)+$").expect("constant regex"));
    re.is_match(text)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript { pub text: String, pub user_chars: usize, pub tool_calls: usize }

/// A run's text as the model reads it, tool calls as names only and tool output never.
pub fn transcript_of(items: &[serde_json::Value]) -> Transcript {
    let mut lines: Vec<String> = Vec::new();
    let mut user_chars = 0usize;
    let mut tool_calls = 0usize;
    let clip = |s: &str| if utf16_len(s) > MESSAGE_CHARS { format!("{} …", slice_utf16(s, MESSAGE_CHARS)) } else { s.to_string() };
    let mut pending_tools: Vec<String> = Vec::new();
    let flush_tools = |pending: &mut Vec<String>, lines: &mut Vec<String>| {
        if pending.is_empty() { return; }
        let mut unique: Vec<&String> = Vec::new();
        for name in pending.iter() { if !unique.contains(&name) { unique.push(name); } }
        lines.push(format!("[used tools: {}]", unique.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")));
        pending.clear();
    };
    for item in items {
        match item.get("kind").and_then(|k| k.as_str()) {
            Some("user") => {
                flush_tools(&mut pending_tools, &mut lines);
                let raw = item.get("text").and_then(|t| t.as_str()).unwrap_or("");
                let t = crate::envelope::visible_of_prompt(raw).trim().to_string();
                if t.is_empty() { continue; }
                if !is_ack(&t) { user_chars += utf16_len(&t); }
                lines.push(format!("User: {}", clip(&t)));
            }
            Some("assistant") => {
                flush_tools(&mut pending_tools, &mut lines);
                let t = item.get("text").and_then(|t| t.as_str()).unwrap_or("").trim().to_string();
                if !t.is_empty() { lines.push(format!("Assistant: {}", clip(&t))); }
            }
            Some("tool") => {
                tool_calls += 1;
                pending_tools.push(item.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string());
            }
            _ => {}
        }
    }
    flush_tools(&mut pending_tools, &mut lines);
    let text = lines.join("\n");
    if utf16_len(&text) <= TRANSCRIPT_CHARS { return Transcript { text, user_chars, tool_calls }; }
    // Too long: keep every user line — the request, corrections and preferences
    // come first in a run and would be the first cut — then the newest of the rest.
    let is_user = |line: &String| line.starts_with("User: ");
    let user_total: usize = lines.iter().filter(|line| is_user(line)).map(|line| utf16_len(line) + 1).sum();
    let mut room: i64 = TRANSCRIPT_CHARS as i64 - user_total as i64;
    let mut keep: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for (index, line) in lines.iter().enumerate().rev() {
        if is_user(line) { keep.insert(index); }
        else if room >= (utf16_len(line) + 1) as i64 { keep.insert(index); room -= (utf16_len(line) + 1) as i64; }
        else { room = -1; }
    }
    let mut out: Vec<String> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if keep.contains(&index) { out.push(line.clone()); }
        else if out.last().map(String::as_str) != Some("…") { out.push("…".into()); }
    }
    let kept = out.join("\n");
    let text = if utf16_len(&kept) > TRANSCRIPT_CHARS {
        let all: Vec<char> = kept.chars().collect();
        let total = utf16_len(&kept);
        // slice(-TRANSCRIPT_CHARS): the last TRANSCRIPT_CHARS UTF-16 units.
        let mut skip = total - TRANSCRIPT_CHARS;
        let mut start = 0usize;
        for (index, ch) in all.iter().enumerate() {
            if skip == 0 { start = index; break; }
            let units = ch.len_utf16();
            if units <= skip { skip -= units; start = index + 1; } else { start = index; break; }
        }
        format!("…{}", all[start..].iter().collect::<String>())
    } else { kept };
    Transcript { text, user_chars, tool_calls }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Worth { pub capture: bool, pub notes: bool }

/// Whether a settled run earns a model call, and whether it may write notes:
/// an acknowledgement ("go ahead") with no tools is skipped; tools with only an
/// acknowledgement rewrite the digest and write no notes; 12+ characters of
/// real user text allows notes.
pub fn worth_capturing(counts: &Transcript) -> Worth {
    if counts.user_chars >= 12 { return Worth { capture: true, notes: true }; }
    if counts.tool_calls > 0 { return Worth { capture: true, notes: false }; }
    Worth { capture: false, notes: false }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptChapter { pub scope: Scope, pub chapter: String, pub headings: Vec<String> }

/// Existing non-journal chapters as the prompt's table of contents names them.
pub fn capture_chapters(book: &Book, project: &str) -> Vec<PromptChapter> {
    let projects = vec![project.to_string()];
    book.chapters(Some(&projects)).into_iter().filter(|c| c.chapter != JOURNAL).map(|c| PromptChapter { scope: c.scope, chapter: c.chapter, headings: c.sections.iter().map(|s| s.heading.clone()).collect() }).collect()
}

/// Existing notes that may overlap the new turns, as pi-book's capture() shows them (bounded, no tool output).
pub fn related_notes(book: &Book, transcript: &str, project: &str) -> Vec<String> {
    let projects = vec![project.to_string()];
    let chapters: Vec<_> = book.chapters(Some(&projects)).into_iter().filter(|c| c.chapter != JOURNAL).collect();
    let sections: Vec<_> = chapters.into_iter().flat_map(|c| c.sections).collect();
    let chunks = chunk_sections(&sections);
    // slice(-4000): the last 4000 UTF-16 units.
    let tail = if utf16_len(transcript) > 4000 {
        let chars: Vec<char> = transcript.chars().collect();
        let mut skip = utf16_len(transcript) - 4000;
        let mut start = 0usize;
        for (index, ch) in chars.iter().enumerate() { if skip == 0 { start = index; break; } let units = ch.len_utf16(); if units <= skip { skip -= units; start = index + 1; } else { start = index; break; } }
        chars[start..].iter().collect::<String>()
    } else { transcript.to_string() };
    let hits = KeywordIndex.search(&chunks, &tail, 6);
    let mut seen: Vec<String> = Vec::new();
    for hit in hits {
        for line in hit.chunk.text.split('\n').skip(1) {
            let text = if hit.chunk.section.chapter == JOURNAL { format!("(journal) {line}") } else { line.to_string() };
            if !seen.contains(&text) { seen.push(text); }
        }
    }
    seen.into_iter().take(30).collect()
}

pub struct CapturePromptInput<'a> {
    pub transcript: &'a str,
    pub project: &'a str,
    pub date: Option<&'a str>,
    pub notes_on: bool,
    pub journal_on: bool,
    pub chapters: &'a [PromptChapter],
    pub related: &'a [String],
    pub digest: &'a [String],
    pub max_bullets: Option<usize>,
}

/// pi-book's capture prompt: system text plus the conversation, the book's contents and the reply shape.
pub fn capture_prompt(input: &CapturePromptInput<'_>) -> (String, String) {
    let system = if input.journal_on { format!("{}\n\n{}", CODING_SYSTEM, JOURNAL_RULES.replace("{max}", &(input.max_bullets.unwrap_or(MAX_JOURNAL_BULLETS)).to_string())) } else { CODING_SYSTEM.to_string() };
    let reply = if input.notes_on {
        if input.journal_on { "Reply with JSON only: {\"ops\": [...], \"journal\": [...] or null}" } else { "Reply with JSON only: {\"ops\": [...]}" }
    } else { "Do not write notes. Reply with JSON only: {\"journal\": [...] or null}" };
    let toc: Vec<String> = input.chapters.iter().map(|c| format!("{}:{} — {}", if c.scope == Scope::User { "user" } else { "project" }, c.chapter, c.headings.join(" | "))).collect();
    let mut lines: Vec<String> = vec![format!("Today: {}", input.date.map(str::to_string).unwrap_or_else(today)), format!("Project id: {}", input.project)];
    if input.notes_on {
        lines.push(String::new()); lines.push("Existing chapters (scope:chapter — sections):".into());
        lines.push(if toc.is_empty() { "(none yet)".into() } else { toc.join("\n") });
        lines.push(String::new()); lines.push("Existing notes that may overlap:".into());
        lines.push(if input.related.is_empty() { "(none)".into() } else { input.related.join("\n") });
    }
    if input.journal_on {
        lines.push(String::new()); lines.push("This session's journal digest so far:".into());
        let digest: Vec<String> = input.digest.iter().map(|b| strip_digest_date(b)).collect();
        lines.push(if digest.is_empty() { "(empty)".into() } else { digest.join("\n") });
    }
    lines.push(String::new()); lines.push("<conversation>".into()); lines.push(input.transcript.to_string()); lines.push("</conversation>".into()); lines.push(String::new()); lines.push(reply.into());
    (system, lines.join("\n"))
}

/// Drop a leading `- YYYY-MM-DD · ` from a digest bullet.
fn strip_digest_date(bullet: &str) -> String {
    let rest = bullet.strip_prefix("- ").unwrap_or(bullet);
    let bytes = rest.as_bytes();
    if bytes.len() >= 14 && bytes[4] == b'-' && bytes[7] == b'-' && &bytes[10..14] == " · ".as_bytes() && bytes[..4].iter().all(u8::is_ascii_digit) && bytes[5..7].iter().all(u8::is_ascii_digit) && bytes[8..10].iter().all(u8::is_ascii_digit) {
        return format!("- {}", &rest[14..]);
    }
    bullet.to_string()
}

pub struct CaptureRead { pub ops: Vec<Op>, pub refused: Vec<Applied>, pub journal: Option<Vec<String>> }

/// Read a capture reply the way pi-book's capture() does: parse ops and journal,
/// refuse inferred preferences, route long facts to the digest, clean and clip.
pub fn read_capture(text: &str, notes_on: bool, journal_on: bool, transcript: &str, digest: Option<&[String]>, max_bullets: Option<usize>) -> CaptureRead {
    let mut refused: Vec<Applied> = Vec::new();
    let mut ops = if notes_on { parse_ops(text) } else { Vec::new() };
    if notes_on {
        let mut kept = Vec::new();
        for o in ops {
            if let Op::Add { chapter, text: op_text, quote, .. } = &o {
                let claim = user_claim(&clean_fact(op_text)) || preference_chapter(&kebab(chapter));
                if !claim || quoted(quote.as_deref().unwrap_or(""), transcript) { kept.push(o); continue; }
                refused.push(Applied { op: o.clone(), ok: false, note: "refused: no user words state this preference".into() });
                continue;
            }
            kept.push(o);
        }
        ops = kept;
    }
    // An empty list never wipes a digest: models send [] for "nothing new" as often as null.
    let mut journal = if journal_on { parse_journal(text) } else { None };
    if journal.as_ref().is_some_and(|j| j.is_empty()) { journal = None; }
    // Size routing: a "fact" too long to be a note is session detail — it goes
    // to the digest (when there is one) instead of being lost.
    let long: Vec<Op> = ops.iter().filter(|o| matches!(o, Op::Add { text, .. } if utf16_len(&clean_fact(text)) > MAX_FACT)).cloned().collect();
    if !long.is_empty() && journal_on {
        ops.retain(|o| !long.contains(o));
        let mut next: Vec<String> = journal.unwrap_or_else(|| digest.unwrap_or(&[]).iter().map(|b| strip_digest_date(b).trim_start_matches("- ").to_string()).collect());
        for o in &long { if let Op::Add { text, .. } = o { next.push(text.clone()); } }
        journal = Some(next);
    }
    let bullets = journal.map(|list| {
        list.into_iter().map(|b| clean_fact(&b)).filter(|b| !b.is_empty() && !looks_secret(b)).map(|b| if utf16_len(&b) > MAX_BULLET { format!("{}…", slice_utf16(&b, MAX_BULLET - 1)) } else { b }).take(max_bullets.unwrap_or(MAX_JOURNAL_BULLETS)).collect::<Vec<_>>()
    });
    CaptureRead { ops, refused, journal: bullets }
}

fn user_claim(text: &str) -> bool {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)^(?:the )?user (?:wants|prefers|likes|dislikes|asks|asked|insists|expects|requires|chose|approved|rejects|rejected|does not want|doesn't want)\b|^(?:prefers|wants|likes|dislikes)\b").expect("constant regex"));
    re.is_match(text)
}

fn preference_chapter(chapter: &str) -> bool {
    matches!(chapter, "preferences" | "workflow" | "style" | "styling" | "rules")
}

/// Existing non-journal chapters for the expiry promotion prompt.
pub fn promotion_chapters(book: &Book, project: &str) -> Vec<PromptChapter> { capture_chapters(book, project) }

/// pi-book's promote prompt: the book's TOC and the digests about to expire.
pub fn promote_prompt(chapters: &[PromptChapter], entries: &[JournalEntry]) -> (String, String) {
    let toc: Vec<String> = chapters.iter().map(|c| format!("{}:{} — {}", if c.scope == Scope::User { "user" } else { "project" }, c.chapter, c.headings.join(" | "))).collect();
    let body = entries.iter().map(|e| format!("[{}]\n{}", e.heading, e.bullets.join("\n"))).collect::<Vec<_>>().join("\n\n");
    let lines = vec![
        "Existing chapters (scope:chapter — sections):".to_string(),
        if toc.is_empty() { "(none yet)".into() } else { toc.join("\n") },
        String::new(),
        "Journal entries about to expire:".to_string(),
        body,
        String::new(),
        "Reply with JSON only: {\"ops\": [...]}".to_string(),
    ];
    (format!("{PROMOTE_HEAD}\n\n{OPS_FORMAT}"), lines.join("\n"))
}

/// Read a promotion reply; invalid ops return Err so the digests stay for the next start (pi-book's rule).
pub fn read_promotion(text: &str) -> Result<Vec<Op>, String> {
    let start = text.find('{');
    let end = text.rfind('}').map(|at| at + 1);
    let slice = match (start, end) { (Some(start), Some(end)) if end > start + 1 => &text[start..end], _ => "" };
    let parsed: serde_json::Value = serde_json::from_str(slice).map_err(|_| "invalid journal promotion; retained for retry".to_string())?;
    let ops = parse_ops(text);
    let Some(array) = parsed.get("ops").and_then(|o| o.as_array()) else { return Err("invalid journal promotion; retained for retry".into()); };
    if array.len() != ops.len() || ops.len() > MAX_OPS || ops.iter().any(|o| !matches!(o, Op::Add { .. })) {
        return Err("invalid journal promotion; retained for retry".into());
    }
    Ok(ops)
}

/// Digests older than ttl_days (0 keeps everything), pi-book's date cutoff.
pub fn expired_digests<T: Clone>(entries: &[T], date_of: impl Fn(&T) -> String, ttl_days: i64, now: SystemTime) -> Vec<T> {
    if ttl_days == 0 { return Vec::new(); }
    let secs = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let cutoff = iso_date(secs - ttl_days * 86_400);
    entries.iter().filter(|e| date_of(e) < cutoff).cloned().collect()
}

fn iso_date(secs: i64) -> String {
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

/// A journal heading's title: a credential-shaped title is replaced, as pi-book does.
pub fn digest_title(title: &str) -> String {
    if looks_secret(title) { "session".into() } else { title.to_string() }
}

pub const CAPTURE_TIMEOUT_MS: u64 = 60_000;
pub const CAPTURE_TIMEOUT_MAX_MS: u64 = 90_000;
pub const CAPTURE_RETRY_DELAY_MS: u64 = 300;
pub const CAPTURE_MAX_TOKENS: usize = 4096;
pub const CAPTURE_MAX_ANSWER_BYTES: usize = 256 * 1024;
pub const CAPTURE_DEFAULT_MAX_PER_HOUR: i64 = 30;
pub const CAPTURE_HOURLY_MAX: i64 = 200;
pub const CAPTURE_DEFAULT_TTL_DAYS: i64 = 30;

/// `memory.capture` resolved against the server's environment: the key is server-side only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaptureConfig {
    pub enabled: bool,
    pub model: String,
    pub base_url: String,
    /// The resolved key, or None. Never sent to a browser, never logged.
    pub api_key: Option<String>,
    pub max_per_hour: i64,
    pub ttl_days: i64,
}

/// The block as config.yml states it, with `api_key_env` resolved from the server's environment.
pub fn capture_config_of(file: Option<&crate::user_config::MemoryCaptureFileConfig>, env: &crate::config::Env) -> CaptureConfig {
    let text = |value: Option<&String>| value.map(|v| v.trim().to_string()).unwrap_or_default();
    let env_key = match file.map(|f| text(f.api_key_env.as_ref())).filter(|name| !name.is_empty()) {
        Some(name) => env.get(&name).map(|value| value.trim().to_string()).unwrap_or_default(),
        None => String::new(),
    };
    let file_key = text(file.and_then(|f| f.api_key.as_ref()));
    let api_key = if !file_key.is_empty() { Some(file_key) } else if !env_key.is_empty() { Some(env_key) } else { None };
    let trunc = |value: i64| value;
    let max_per_hour = trunc(file.and_then(|f| f.max_per_hour).unwrap_or(CAPTURE_DEFAULT_MAX_PER_HOUR)).clamp(1, CAPTURE_HOURLY_MAX);
    let ttl_days = trunc(file.and_then(|f| f.ttl_days).unwrap_or(CAPTURE_DEFAULT_TTL_DAYS)).max(0);
    CaptureConfig {
        enabled: file.and_then(|f| f.enabled).unwrap_or(false),
        model: text(file.and_then(|f| f.model.as_ref())),
        base_url: text(file.and_then(|f| f.base_url.as_ref())),
        api_key,
        max_per_hour,
        ttl_days,
    }
}

/// Loopback, link-local, private IPv4 and IPv6 hosts: plain http is allowed only to these.
pub fn is_private_host(hostname: &str) -> bool {
    let host = hostname.to_lowercase();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host == "localhost" || host.ends_with(".localhost") { return true; }
    let is_ipv4 = |prefix: &str, bits: usize| -> bool {
        host.strip_prefix(prefix).is_some_and(|rest| {
            let _ = bits;
            !rest.is_empty() && rest.split('.').count() == (4 - prefix.matches('.').count()) && rest.split('.').all(|part| !part.is_empty() && part.len() <= 3 && part.chars().all(|c| c.is_ascii_digit()))
        })
    };
    if is_ipv4("127.", 8) || is_ipv4("10.", 8) || is_ipv4("192.168.", 16) || is_ipv4("169.254.", 16) { return true; }
    if let Some(rest) = host.strip_prefix("172.") {
        let mut parts = rest.split('.');
        let second = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
        if (16..=31).contains(&second) && parts.clone().count() == 2 && parts.all(|part| !part.is_empty() && part.len() <= 3 && part.chars().all(|c| c.is_ascii_digit())) { return true; }
    }
    if host == "::1" { return true; }
    let b = host.as_bytes();
    if b.len() >= 7 && b[0] == b'f' && (b[1] == b'c' || b[1] == b'd') && b[2..5].iter().all(u8::is_ascii_hexdigit) && b[5] == b':' { return true; }
    if b.len() >= 6 && b[0] == b'f' && b[1] == b'e' && matches!(b[2], b'8' | b'9' | b'a' | b'b') && b[3].is_ascii_hexdigit() && b[4] == b':' { return true; }
    false
}

/// Why the configured endpoint is not usable, or None when it is. One sentence for the status route.
pub fn base_url_problem(base_url: &str) -> Option<String> {
    if base_url.is_empty() { return Some("Memory capture has no base_url: set memory.capture.base_url (an OpenAI-compatible endpoint ending in /v1).".into()); }
    let Ok(url) = url::Url::parse(base_url) else { return Some("Memory capture's base_url is not a valid URL.".into()); };
    if url.scheme() != "https" && url.scheme() != "http" { return Some("Memory capture's base_url must use https (or http for a loopback or private-network host).".into()); }
    let host = url.host_str().unwrap_or("");
    if url.scheme() == "http" && !is_private_host(host) { return Some("Memory capture's base_url uses http to a host that is not on a loopback or private network; use https.".into()); }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Some("Memory capture's base_url must not carry credentials, a query or a fragment.".into());
    }
    if !url.path().trim_end_matches('/').ends_with("/v1") { return Some("Memory capture's base_url must end in /v1.".into()); }
    None
}

/// Why another OpenAI-compatible address cannot be used, or None. Any path before `/chat/completions` will do there: providers differ.
pub fn api_address_problem(base_url: &str) -> Option<String> {
    base_url_problem(base_url).filter(|problem| !problem.ends_with("must end in /v1.")).map(|problem| problem.replace("Memory capture's base_url", "The API address"))
}

/// Whether capture can run now, and if not, one sentence saying why.
pub fn capture_unavailable_reason(config: &CaptureConfig, memory_enabled: bool) -> Option<String> {
    if !memory_enabled { return Some("Memory is off.".into()); }
    if !config.enabled { return Some("Automatic memory capture is off.".into()); }
    if config.model.is_empty() { return Some("Memory capture has no model: set memory.capture.model.".into()); }
    base_url_problem(&config.base_url)
}

/// Remove a reasoning model's think block if the endpoint left it in the content (pi-book's stripThinking).
pub fn strip_thinking(text: &str) -> String {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?s)<think>.*?</think>").expect("constant regex"));
    re.replace_all(text, "").trim().to_string()
}

/// The short 8-character session id pi-book's journal headings use.
pub fn short_sid(raw: &str) -> String {
    let native = raw.split_once(':').map(|(_, rest)| rest).unwrap_or(raw);
    let cleaned: String = native.chars().filter(|c| *c != '-').collect();
    let count = utf16_len(&cleaned);
    let tail = if count > 8 { slice_utf16(&cleaned, 0) } else { cleaned.clone() };
    let result = if count > 8 {
        let chars: Vec<char> = cleaned.chars().collect();
        let mut skip = count - 8;
        let mut start = 0usize;
        for (index, ch) in chars.iter().enumerate() { if skip == 0 { start = index; break; } let units = ch.len_utf16(); if units <= skip { skip -= units; start = index + 1; } else { start = index; break; } }
        chars[start..].iter().collect::<String>()
    } else { tail };
    if result.is_empty() { "session".into() } else { result }
}

/// The first user prompt, clipped to 60 characters: the digest heading's title when the chat has none.
pub fn first_user_text(items: &[serde_json::Value]) -> String {
    for item in items {
        if item.get("kind").and_then(|k| k.as_str()) == Some("user") {
            let text = item.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
            if !text.is_empty() { return slice_utf16(text, 60); }
        }
    }
    String::new()
}

// pi-book's memory.ts prompts, copied word for word so the model sees the same contract.
const OPS_FORMAT: &str = r#"Output format — JSON only, no prose:
{"ops": [
  {"op": "add", "scope": "user" | "project", "chapter": "kebab-case-name", "section": "Short Heading", "text": "one self-contained fact", "quote": "the user's words, for a preference"},
  {"op": "update", "old": "<existing note text, copied>", "text": "the corrected fact"},
  {"op": "delete", "old": "<existing note text, copied>"}
]}
Put a fact in an existing chapter and section when one fits; invent a new one only when none does. Chapter names are broad topics (preferences, environment, workflow, architecture, conventions, decisions, gotchas, commands), not one per fact.
When a new fact changes or contradicts an existing note, "update" that note instead of adding. "delete" only when the conversation says a note is no longer true.
If an existing note already says it, do nothing — do not reword notes that are still correct.
Most conversations contain nothing worth keeping: then reply {"ops": []}."#;

pub const CODING_SYSTEM: &str = r#"You maintain a coding agent's long-term memory: a small book of notes it reads at the start of future sessions. From the conversation, record only facts that will still be true and useful weeks from now.

Keep:
- the user's stated preferences, corrections of the agent, and how they like to work (scope "user" only when it holds in every project; a preference about this project's own code, UI, output or files is scope "project")
- the user's machine, tools and environment when it matters for future work (scope "user")
- project decisions and why, conventions, architecture, non-obvious gotchas, commands that work, constraints (scope "project")
- what the session established, even when the assistant found it: a confirmed root cause, a gotcha, an environment detail, a command that works — once verified, never while it is a guess. Such a finding may also update a note it proves wrong.

Never record:
- what was done in this session, task progress, or plans ("we fixed X", "next we will…") — that is journal material when there is a journal, never a note
- a preference, rule or correction the user did not state: never turn what the assistant did or suggested into "the user wants …"
- anything readable from the code, git history or docs
- guesses, unconfirmed hypotheses, one-off errors, file contents, long lists, measurements that only describe one debugging session
- secrets: keys, tokens, passwords, private URLs with credentials

A preference, rule or correction of the user's needs "quote": the user's own words from the conversation that state it, copied exactly (a short phrase is enough). Without one it is not recorded.

Each fact: one sentence under 200 characters, specific (names, paths, versions), understandable without the conversation. No relative time ("last month", "yesterday"): give the date or leave it out.

Output format — JSON only, no prose:
{"ops": [
  {"op": "add", "scope": "user" | "project", "chapter": "kebab-case-name", "section": "Short Heading", "text": "one self-contained fact", "quote": "the user's words, for a preference"},
  {"op": "update", "old": "<existing note text, copied>", "text": "the corrected fact"},
  {"op": "delete", "old": "<existing note text, copied>"}
]}
Put a fact in an existing chapter and section when one fits; invent a new one only when none does. Chapter names are broad topics (preferences, environment, workflow, architecture, conventions, decisions, gotchas, commands), not one per fact.
When a new fact changes or contradicts an existing note, "update" that note instead of adding. "delete" only when the conversation says a note is no longer true.
If an existing note already says it, do nothing — do not reword notes that are still correct.
Most conversations contain nothing worth keeping: then reply {"ops": []}."#;

pub const JOURNAL_RULES: &str = r#"Second tier — the session journal: a short digest of THIS session that the next sessions read to pick up where it stopped. It expires after a few weeks.
- Up to {max} bullets, each starting with Done:, Tried:, Failed:, Decided:, Open: or Next: — name files, commands, errors and reasons.
- It REPLACES the digest so far: keep what still matters from it and fold in what the new turns changed.
- No code, logs or long explanations — the raw session stays searchable.
- Give "journal": null when the new turns change nothing worth resuming from (small talk, a plain question answered).
Notes marked (journal) come from earlier sessions. When one has proven to be a lasting fact — it came up again, or the user confirmed it — also record it as a long-term add."#;

const PROMOTE_HEAD: &str = r#"Journal entries from a coding agent's past sessions are about to expire. Record as long-term notes only what is still a lasting fact: user preferences, project decisions and why, conventions, gotchas, commands that work. Skip progress, finished tasks and anything the notes already cover. Never turn a Done: or Tried: bullet into a preference of the user. Usually there is nothing."#;



#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn transcript_clips_messages_keeps_user_lines_at_the_cap_and_never_sends_tool_output() {
        let items = vec![
            json!({"kind":"user","id":"u1","text":"A".repeat(2500)}),
            json!({"kind":"assistant","id":"a1","text":"ok","thinking":"","streaming":false}),
            json!({"kind":"tool","id":"t1","name":"read","args":"","status":"done","output":"SECRET TOOL OUTPUT","truncated":false,"category":"read","summary":"","paths":[]}),
            json!({"kind":"tool","id":"t2","name":"read","args":"","status":"done","output":"x","truncated":false,"category":"read","summary":"","paths":[]}),
            json!({"kind":"user","id":"u2","text":"go ahead"}),
        ];
        let t = transcript_of(&items);
        assert!(t.text.contains("User: AAAAA"));
        assert!(t.text.contains('…'));
        assert!(!t.text.contains("SECRET TOOL OUTPUT"));
        assert!(t.text.contains("[used tools: read]"));
        assert_eq!(t.user_chars, 2500);
        assert_eq!(t.tool_calls, 2);
        // Over the cap: every user line survives, the newest others are kept.
        let mut many = vec![json!({"kind":"user","id":"u","text":"keep me"})];
        for index in 0..30 { many.push(json!({"kind":"assistant","id":format!("a{index}"),"text":format!("{index} {}", "B".repeat(600)),"thinking":"","streaming":false})); }
        let long = transcript_of(&many);
        assert!(utf16_len(&long.text) <= 12_001, "{}", utf16_len(&long.text));
        assert!(long.text.contains("User: keep me"));
        assert!(long.text.contains('…'));
    }

    #[test]
    fn worth_capturing_skips_ack_only_allows_journal_only_with_tools_and_notes_from_12_characters() {
        assert!(is_ack("go ahead"));
        assert_eq!(worth_capturing(&Transcript { text: String::new(), user_chars: 0, tool_calls: 0 }), Worth { capture: false, notes: false });
        assert_eq!(worth_capturing(&Transcript { text: String::new(), user_chars: 0, tool_calls: 2 }), Worth { capture: true, notes: false });
        assert_eq!(worth_capturing(&Transcript { text: String::new(), user_chars: 11, tool_calls: 1 }), Worth { capture: true, notes: false });
        assert_eq!(worth_capturing(&Transcript { text: String::new(), user_chars: 12, tool_calls: 0 }), Worth { capture: true, notes: true });
    }

    #[test]
    fn read_capture_refuses_inferred_preferences_routes_long_facts_to_the_digest_and_clips_bullets() {
        let reply = json!({
            "ops": [
                {"op":"add","scope":"user","chapter":"preferences","section":"Workflow","text":"The user wants tabs","quote":"not in the transcript"},
                {"op":"add","scope":"user","chapter":"preferences","section":"Workflow","text":"The user wants tabs","quote":"tabs over spaces"},
                {"op":"add","scope":"project","chapter":"notes","section":"Notes","text":"L".repeat(400)},
            ],
            "journal": ["Done: shipped ", format!("Bearer {}", "x".repeat(24)), format!("Next: {}", "y".repeat(300))],
        }).to_string();
        let read = read_capture(&reply, true, true, "User: I like tabs over spaces", Some(&[]), None);
        assert_eq!(read.refused.len(), 1);
        assert_eq!(read.ops.len(), 1);
        assert!(matches!(&read.ops[0], Op::Add { section, .. } if section == "Workflow"));
        // The 400-char add was routed to the digest too; the credential-shaped bullet was dropped.
        let journal = read.journal.unwrap();
        assert_eq!(journal.len(), 3, "{journal:?}");
        assert_eq!(journal[0], "Done: shipped");
        assert!(!journal.iter().any(|b| b.contains("Bearer")));
        assert_eq!(utf16_len(&journal[1]), 240);
        assert_eq!(journal[2], format!("{}…", "L".repeat(239)));
        // An empty journal list never wipes the digest; null keeps it too.
        let empty = read_capture("{\"ops\":[],\"journal\":[]}", true, true, "", None, None);
        assert_eq!(empty.journal, None);
    }

    #[test]
    fn expired_digests_follows_the_ttl_cutoff_and_zero_keeps_everything() {
        let entries = vec![json!({"date":"2020-01-01"}), json!({"date":"2026-01-15"})];
        let now = UNIX_EPOCH + std::time::Duration::from_secs(1_769_904_000); // 2026-02-01T00:00:00Z
        let got: Vec<String> = expired_digests(&entries, |e| e["date"].as_str().unwrap().to_string(), 30, now).into_iter().map(|e| e["date"].as_str().unwrap().to_string()).collect();
        assert_eq!(got, vec!["2020-01-01".to_string()]);
        assert!(expired_digests(&entries, |e| e["date"].as_str().unwrap().to_string(), 0, now).is_empty());
    }

    #[test]
    fn promotion_reply_rejects_invalid_ops_and_retains_the_digests() {
        assert!(read_promotion("offline").is_err());
        assert!(read_promotion(r#"{"ops":[{"op":"delete","old":"x"}]}"#).is_err());
        let ops = read_promotion(r#"{"ops":[{"op":"add","scope":"project","chapter":"decisions","section":"Storage","text":"Keep the verify step."}]}"#).unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(digest_title("Bearer abcdefghijkl"), "session");
        assert_eq!(digest_title("Store lock"), "Store lock");
    }

    #[test]
    fn capture_config_defaults_endpoint_rules_and_unavailable_reasons() {
        let config = capture_config_of(None, &crate::config::Env::default());
        assert!(!config.enabled && config.model.is_empty() && config.base_url.is_empty() && config.api_key.is_none() && config.max_per_hour == 30 && config.ttl_days == 30);
        let file = crate::user_config::MemoryCaptureFileConfig { enabled: Some(true), model: Some("m".into()), base_url: Some("http://127.0.0.1:8080/v1".into()), api_key_env: Some("MY_KEY".into()), ..Default::default() };
        assert_eq!(capture_config_of(Some(&file), &crate::config::Env::from_pairs(&[("MY_KEY", "abc")])).api_key.as_deref(), Some("abc"));
        assert!(is_private_host("127.0.0.1"));
        assert!(is_private_host("192.168.1.4"));
        assert!(is_private_host("172.16.0.1"));
        assert!(is_private_host("::1"));
        assert!(!is_private_host("example.com"));
        assert!(base_url_problem("http://example.com/v1").unwrap().contains("https"));
        assert_eq!(base_url_problem("http://127.0.0.1:8080/v1"), None);
        assert_eq!(base_url_problem("https://api.example.com/v1"), None);
        assert_eq!(api_address_problem("https://api.example.com/openai"), None);
        assert_eq!(api_address_problem("http://example.com/v1").unwrap(), "The API address uses http to a host that is not on a loopback or private network; use https.");
        assert!(capture_unavailable_reason(&capture_config_of(Some(&Default::default()), &crate::config::Env::default()), true).unwrap().contains("off"));
        let only_on = crate::user_config::MemoryCaptureFileConfig { enabled: Some(true), ..Default::default() };
        assert!(capture_unavailable_reason(&capture_config_of(Some(&only_on), &crate::config::Env::default()), true).unwrap().contains("model"));
        let no_url = crate::user_config::MemoryCaptureFileConfig { enabled: Some(true), model: Some("m".into()), ..Default::default() };
        assert!(capture_unavailable_reason(&capture_config_of(Some(&no_url), &crate::config::Env::default()), true).unwrap().contains("base_url"));
        assert_eq!(strip_thinking("<think>hmm</think> answer"), "answer");
        assert_eq!(short_sid("fake:abcd-1234-5678-90ef"), "567890ef");
        assert_eq!(short_sid(""), "session");
    }

    #[test]
    fn prompts_match_pi_book_and_javascript_lengths() {
        assert!(CODING_SYSTEM.contains("Output format — JSON only, no prose:"));
        assert_eq!(utf16_len(CODING_SYSTEM), 2796);
        assert_eq!(CODING_SYSTEM.strip_suffix(OPS_FORMAT).is_some(), true);
        assert!(JOURNAL_RULES.contains("Up to {max} bullets"));
        assert!(is_ack("go ahead"));
        assert!(!is_ack("go ahead and ship it"));
        assert_eq!(transcript_of(&[json!({"kind":"user","id":"u1","text":"go ahead"}), json!({"kind":"tool","id":"t1","name":"bash"})]).user_chars, 0);
        let (system, prompt) = capture_prompt(&CapturePromptInput { transcript: "User: hello there friends", project: "proj", date: Some("2026-02-03"), notes_on: false, journal_on: true, chapters: &[], related: &[], digest: &["- 2026-01-01 · Next: x".into()], max_bullets: None });
        assert!(system.contains(CODING_SYSTEM));
        assert!(system.contains(&JOURNAL_RULES.replace("{max}", "8")));
        assert!(prompt.contains("Do not write notes. Reply with JSON only: {\"journal\": [...] or null}"));
        assert!(prompt.contains("This session's journal digest so far:\n- Next: x"));
        assert!(!prompt.contains("Existing chapters"));
        assert!(prompt.contains("Today: 2026-02-03"));
    }
}
