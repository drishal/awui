//! Pi's session files (`src/server/harness/session-files.ts` + `pi.ts`'s listing), as far as a
//! session listings and resumed histories need them.
//!
//! The format is documented by the installed package (`docs/session-format.md`): one JSON object
//! per line, a `session` header carrying `id` and `cwd`, `message` entries carrying a role and
//! content, and a `session_info` entry that may name the session. The folder is
//! `~/.pi/agent/sessions/--<path with its symbols dashed>--/`.
//!
//! The listing parser reads only what a sidebar row shows — id, folder, title, last activity.
//! Its transcript wrapper shares history.rs's streamed active-branch reconstruction.
use std::path::{Path, PathBuf};

use serde_json::Value;

/// One session Pi wrote, as a listing shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiSession {
    pub id: String,
    pub cwd: Option<String>,
    pub title: String,
    pub updated_at: Option<i64>,
}

/// The folder Pi keeps one working directory's sessions in: a leading `--`, the path with every
/// symbol dashed, and a closing `--`.
pub fn sessions_dir_name(cwd: &str) -> String {
    let trimmed = cwd.trim_start_matches('/');
    format!("--{}--", trimmed.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect::<String>())
}

/// Small metadata totals, unchanged when a log grows. The line parser avoids allocating every
/// tool result and image: these fields, and one first user prompt, are all a sidebar row needs.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PiMetaFold {
    id: Option<String>,
    cwd: Option<String>,
    name: Option<String>,
    first_user: Option<String>,
    messages: u32,
    last: Option<i64>,
}

pub const META_FOLD_SHAPE: &str = "id,cwd,name,first_user,messages,last_message,escaped";

#[derive(serde::Deserialize)]
struct RawMessage<'a> {
    #[serde(borrow)]
    role: Option<&'a str>,
    #[serde(borrow)]
    _content: Option<&'a serde_json::value::RawValue>,
}

#[derive(serde::Deserialize)]
struct FirstMessage<'a> {
    #[serde(borrow)]
    content: Option<&'a serde_json::value::RawValue>,
}

#[derive(serde::Deserialize)]
struct RawPiEntry<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    id: Option<&'a str>,
    // Text JSON may write with escapes cannot be borrowed as it stands, and one such field fails the whole line: a
    // Windows folder (`C:\\src`) dropped every session there, and a quote in a chat's name dropped the name.
    cwd: Option<std::borrow::Cow<'a, str>>,
    name: Option<std::borrow::Cow<'a, str>>,
    timestamp: Option<serde_json::Value>,
    message: Option<Box<serde_json::value::RawValue>>,
}

pub fn fold_meta_line(fold: &mut PiMetaFold, text: &str) {
    // Parse a shallow borrowed map only: `message` itself needs the role, while other large fields
    // can stay raw. `Cow` values hold a header in place; only it is decoded on demand.
    let Ok(entry) = serde_json::from_str::<RawPiEntry<'_>>(text) else { return };
    match entry.kind.unwrap_or("") {
        "session" => {
            fold.id = entry.id.map(str::to_string);
            fold.cwd = entry.cwd.map(std::borrow::Cow::into_owned);
        }
        "session_info" => {
            if let Some(shown) = entry.name.as_deref().map(str::trim)
                && !shown.is_empty()
            { fold.name = Some(shown.to_string()); }
        }
        "message" => {
            let Some(raw) = entry.message else { return };
            let Ok(message) = serde_json::from_str::<RawMessage>(raw.get()) else { return };
            let role = message.role.unwrap_or("");
            if role != "user" && role != "assistant" { return; }
            fold.messages += 1;
            // Only a message dates the session: omp records a `session_exit` on every shutdown and
            // extensions save their state on open, so any entry's time would lift a chat only looked at.
            if let Some(at) = entry.timestamp.as_ref().and_then(timestamp) {
                fold.last = Some(fold.last.map_or(at, |seen| seen.max(at)));
            }
            if role == "user" && fold.first_user.is_none() {
                let first = serde_json::from_str::<FirstMessage>(raw.get()).ok();
                let collapsed = first.and_then(|first| first.content).map_or_else(String::new, |content| first_text_value(content.get()))
                    .split_whitespace().collect::<Vec<_>>().join(" ");
                if !collapsed.is_empty() { fold.first_user = Some(collapsed); }
            }
        }
        _ => {}
    }
}


/// Only the first prompt content is decoded: tool output and images have no listing fields.
fn first_text_value(text: &str) -> String {
    if text.starts_with('"') { return serde_json::from_str::<String>(text).unwrap_or_default(); }
    let Ok(blocks) = serde_json::from_str::<Vec<serde_json::Value>>(text) else { return String::new() };
    blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|block| block.get("text").and_then(Value::as_str)).collect::<String>()
}


pub fn finish_meta(fold: PiMetaFold, fallback_id: &str) -> Option<PiSession> {
    if fold.messages == 0 { return None; }
    let first = fold.first_user.unwrap_or_default();
    let title = fold.name.or_else(|| {
        let cut: String = first.chars().take(80).collect();
        (!cut.is_empty()).then_some(cut)
    }).unwrap_or_else(|| "Untitled".to_string());
    Some(PiSession { id: fold.id.unwrap_or_else(|| fallback_id.to_string()), cwd: fold.cwd, title, updated_at: fold.last })
}


/// Full JSON is transcript work, not a sidebar parser's hot path. Production uses the borrowed
/// entry above; the public pure test helper keeps the same behavior via raw-message borrowing.
pub fn session_meta(text: &str, fallback_id: &str) -> Option<PiSession> {
    finish_meta(crate::jsonl::fold_text(text, PiMetaFold::default, fold_meta_line), fallback_id)
}

/// Every session under `sessions_root` whose own folder is inside one of `roots`, newest first. `titled` files
/// (omp's) carry their title at the head.
pub fn list_recent_sessions(cache: &mut crate::jsonl::FoldStore<PiMetaFold>, sessions_root: &Path, roots: &[PathBuf], limit: usize, titled: bool) -> Vec<PiSession> {
    let mut out = list_files(cache, sessions_root, roots, titled);
    out.sort_by(|a, b| b.updated_at.unwrap_or(0).cmp(&a.updated_at.unwrap_or(0)).then_with(|| b.id.cmp(&a.id)));
    out.truncate(limit);
    cache.flush();
    out
}

fn list_files(cache: &mut crate::jsonl::FoldStore<PiMetaFold>, sessions_root: &Path, roots: &[PathBuf], titled: bool) -> Vec<PiSession> {
    let paths = record_paths(sessions_root);
    let folded = crate::jsonl::fold_lines_parallel(cache, paths.clone(), PiMetaFold::default, fold_meta_line);
    let mut out = Vec::new();
    for (file, fold) in paths.into_iter().zip(folded) {
        if let Some(fold) = fold {
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let fallback = stem.rsplit_once('_').map(|(_, id)| id).unwrap_or(stem);
            if let Some(mut session) = finish_meta(fold, fallback)
                && session.cwd.as_ref().is_some_and(|cwd| roots.iter().any(|root| Path::new(cwd).starts_with(root)))
            {
                if titled && let Some(title) = head_title(&file) { session.title = title; }
                out.push(session);
            }
        }
    }
    out
}

/// The title omp keeps in a padded slot ahead of the header. It is rewritten in place once omp has named the
/// session, so an append-only fold would keep the empty one: this reads the head of the file each time.
pub fn head_title(file: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(file).ok()?.take(16 * 1024).read_to_end(&mut head).ok()?;
    String::from_utf8_lossy(&head).lines().take(2).filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|entry| entry.get("title").and_then(Value::as_str).map(str::trim).filter(|title| !title.is_empty()).map(str::to_string)).last()
}

/// The name a person or an extension gave a Pi session (`session_info`), the newest one.
pub fn given_name(file: &Path) -> Option<String> {
    let mut fold = PiMetaFold::default();
    crate::jsonl::stream_lines(file, |line| if line.contains("\"session_info\"") { fold_meta_line(&mut fold, line) }).ok()?;
    fold.name
}

/// Session files live directly under an override, or in one project bucket below the store root.
/// Do not follow links or descend into a session's subagent-artifact folders while listing parents.
fn record_paths(sessions_root: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if depth > 0 { visit(&entry.path(),depth-1,out); }
            } else if kind.is_file() && entry.path().extension().and_then(|ext| ext.to_str()) == Some("jsonl") {
                out.push(entry.path());
            }
        }
    }
    let mut files = Vec::new();
    visit(sessions_root,1,&mut files);
    files.sort_unstable();
    files
}

/// One session file's active-branch conversation as awui's items.
///
/// The last entry is the leaf: its ancestors exclude attempts left behind by a fork. The latest
/// compaction keeps its own tail, with a notice for the earlier conversation it replaced.
pub fn session_items(text: &str) -> Vec<Value> { crate::history::pi_items(text) }

pub fn session_items_file(file: &Path) -> std::io::Result<Vec<Value>> { crate::history::pi_items_file(file) }
/// The same for omp, whose failed requests are not part of the conversation it reopens.
pub fn omp_session_items_file(file: &Path) -> std::io::Result<Vec<Value>> { crate::history::omp_items_file(file) }

/// Every model call in a Pi-family file, on every branch, as `agent-events.ts`'s
/// `usageEntries` states them. Only the assistant usage fields are parsed; prompts,
/// tool results and image bytes never enter the usage report.
#[derive(Default)]
struct UsageFold {
    entries: Vec<crate::types::UsageEntry>,
    cwd: Option<String>,
    first: bool,
}

impl UsageFold {
    fn line(&mut self, text: &str) {
        // The first record supplies omp's header, which can follow a title slot in Pi.
        if self.first {
            self.first = false;
            if let Ok(entry) = serde_json::from_str::<RawUsageEntry>(text) {
                self.cwd = entry.cwd.map(std::borrow::Cow::into_owned);
            }
        }
        if !text.contains("\"usage\"") { return }
        let Ok(entry) = serde_json::from_str::<RawUsageEntry>(text) else { return };
        if entry.kind != Some("message") { return }
        let Some(message) = entry.message else { return };
        let Ok(message) = serde_json::from_str::<RawUsageMessage>(message.get()) else { return };
        if message.role != Some("assistant") { return }
        let Some(usage) = message.usage else { return };
        let number = |key: &str| usage.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0) as i64;
        let (input,cached_input,cache_write,output) = (number("input"),number("cacheRead"),number("cacheWrite"),number("output"));
        // Handoff records and zero-usage retries never made a model call.
        if input + cached_input + cache_write + output <= 0 { return }
        let cost = usage.get("cost").and_then(Value::as_object).and_then(|cost| cost.get("total")).and_then(Value::as_f64)
            .filter(|n| n.is_finite() && *n != 0.0);
        self.entries.push(crate::types::UsageEntry {
            at: message.timestamp.and_then(|at| at.as_i64()).or_else(|| entry.timestamp.as_ref().and_then(timestamp)).unwrap_or(0),
            model: message.model.filter(|model| !model.is_empty()).map(std::borrow::Cow::into_owned),
            input,cached_input,cache_write,output,cost,
        });
    }
}

#[derive(serde::Deserialize)]
struct RawUsageEntry<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    cwd: Option<std::borrow::Cow<'a, str>>,
    timestamp: Option<Value>,
    #[serde(borrow)]
    message: Option<&'a serde_json::value::RawValue>,
}

#[derive(serde::Deserialize)]
struct RawUsageMessage<'a> {
    #[serde(borrow)]
    role: Option<&'a str>,
    timestamp: Option<Value>,
    model: Option<std::borrow::Cow<'a, str>>,
    usage: Option<Value>,
}

/// Stream a recorded file one line at a time, and check its project before returning calls.
/// No harness is spawned and no native session is opened for writing.
pub fn native_usage_file(file: &Path, cwd: &Path) -> Option<Vec<crate::types::UsageEntry>> {
    let mut fold = UsageFold { first:true,..Default::default() };
    crate::jsonl::stream_lines(file,|line| fold.line(line)).ok()?;
    if let Some(ran) = fold.cwd
        && std::path::absolute(ran).ok() != std::path::absolute(cwd).ok()
    { return None }
    Some(fold.entries)
}

#[cfg(test)]
/// Test-only real-file parser hooks (never spawning an agent or writing session stores).
pub fn file_meta_for_test(file: &Path) -> Option<PiSession> {
    let mut fold = PiMetaFold::default();
    let _ = crate::jsonl::stream_lines(file,|line| fold_meta_line(&mut fold,line));
    finish_meta(fold,file.file_stem().and_then(|stem| stem.to_str()).and_then(|stem| stem.rsplit_once('_').map(|(_,id)|id)).unwrap_or(""))
}

/// The file of one session id under `sessions_root`, in either a flat override or a project bucket.
/// Only regular .jsonl files count. A subagent transcript beside a session is not a parent session.
pub fn session_file(sessions_root: &Path, native_id: &str) -> Option<PathBuf> {
    if native_id.is_empty() || native_id == "." || native_id == ".." || native_id.contains(['/', '\\', ':']) { return None }
    record_paths(sessions_root).into_iter().find(|path|
        path.file_stem().and_then(|stem| stem.to_str()).and_then(|stem| stem.rsplit_once('_')).is_some_and(|(_,id)| id == native_id)
    )
}


/// A timestamp as milliseconds: RFC 3339 or a number.
pub(crate) fn timestamp(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => rfc3339_ms(text),
        _ => None,
    }
}

/// `2026-12-06T16:34:54.501Z` as milliseconds. The same arithmetic as the Claude listing's, kept
/// here so a session file of either harness is read without reaching across modules.
fn rfc3339_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let num = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let millis = text.get(19..).filter(|rest| rest.starts_with('.')).and_then(|rest| {
        let digits: String = rest[1..].chars().take_while(char::is_ascii_digit).take(3).collect();
        digits.parse::<i64>().ok().map(|value| match digits.len() {
            1 => value * 100,
            2 => value * 10,
            _ => value,
        })
    });
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1_000 + millis.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omps_pictures_come_from_its_blob_store_and_its_failed_requests_are_left_out() {
        let root = std::env::temp_dir().join(format!("awui-omp-blobs-{}", rand::random::<u64>()));
        let bucket = root.join("sessions").join("-p-");
        std::fs::create_dir_all(&bucket).unwrap();
        std::fs::create_dir_all(root.join("blobs")).unwrap();
        let hash = "ab".repeat(32);
        std::fs::write(root.join("blobs").join(&hash), b"picture bytes").unwrap();
        let image = |data: String| serde_json::json!({"type":"image","mimeType":"image/png","data":data});
        let lines = [
            serde_json::json!({"type":"session","id":"s"}),
            serde_json::json!({"type":"message","id":"a","message":{"role":"user","content":[{"type":"text","text":"look"},image(format!("blob:sha256:{hash}")),image("blob:sha256:../../secret".into())]}}),
            serde_json::json!({"type":"message","id":"b","parentId":"a","message":{"role":"assistant","stopReason":"aborted","content":[{"type":"text","text":"half"},{"type":"toolCall","id":"c0","name":"bash","arguments":{}}]}}),
            serde_json::json!({"type":"message","id":"c","parentId":"b","message":{"role":"assistant","content":[{"type":"toolCall","id":"c1","name":"read","arguments":{"path":"a.png"}}]}}),
            serde_json::json!({"type":"message","id":"d","parentId":"c","message":{"role":"toolResult","toolCallId":"c1","content":[image(format!("blob:sha256:{hash}"))]}}),
        ];
        let file = bucket.join("2026_s.jsonl");
        std::fs::write(&file, lines.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();
        let items = omp_session_items_file(&file).unwrap();
        assert_eq!(items.iter().map(|item| item["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["user", "tool"]);
        for item in &items { assert_eq!(item["images"].as_array().map(Vec::len), Some(1), "{item}"); }
        assert_eq!(awui_core::image_store::stored_image(items[0]["images"][0]["id"].as_str().unwrap()).unwrap().bytes, b"picture bytes");
        assert_eq!(session_items_file(&file).unwrap().len(), 4, "Pi keeps the stopped answer");
        std::fs::remove_dir_all(&root).unwrap();
    }


    #[test]
    fn a_session_header_a_name_and_a_prompt_make_a_row() {
        let file = [
            r#"{"type":"session","version":3,"id":"s-1","timestamp":"2026-12-06T10:00:00.000Z","cwd":"/w/alpha"}"#,
            r#"{"type":"message","id":"a","parentId":null,"timestamp":"2026-12-06T10:00:01.000Z","message":{"role":"user","content":[{"type":"text","text":"Fix  the\nsidebar"}]}}"#,
            r#"{"type":"session_info","id":"b","parentId":"a","timestamp":"2026-12-06T10:00:05.000Z","name":"My own name"}"#,
            r#"{"type":"message","id":"c","parentId":"b","timestamp":"2026-12-06T10:00:09.000Z","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}"#,
        ]
        .join("\n");
        let session = session_meta(&file, "fallback").expect("a message makes a session");
        assert_eq!(session.id, "s-1");
        assert_eq!(session.cwd.as_deref(), Some("/w/alpha"));
        assert_eq!(session.title, "My own name", "the session's own name wins");
        assert_eq!(session.updated_at, Some(1_796_551_209_000));
    }

    #[test]
    fn a_windows_folder_and_a_quoted_name_are_read() {
        let text = concat!(
            r#"{"type":"session","id":"w","cwd":"C:\\src\\my project"}"#, "\n",
            r#"{"type":"session_info","name":"Fix the \"big\" one"}"#, "\n",
            r#"{"type":"message","timestamp":"2026-01-01T00:00:00Z","message":{"role":"user","content":"hi"}}"#, "\n",
        );
        let session = session_meta(text, "").unwrap();
        assert_eq!((session.cwd.as_deref(), session.title.as_str()), (Some(r"C:\src\my project"), "Fix the \"big\" one"));
        let mut usage = UsageFold { first: true, ..Default::default() };
        for line in text.lines() { usage.line(line); }
        assert_eq!(usage.cwd.as_deref(), Some(r"C:\src\my project"));
    }

    #[test]
    fn only_a_message_dates_a_session() {
        let file = [
            r#"{"type":"session","id":"s-3","cwd":"/w/alpha","timestamp":"2026-12-06T10:00:00.000Z"}"#,
            r#"{"type":"message","timestamp":"2026-12-06T10:00:09.000Z","message":{"role":"user","content":"hello"}}"#,
            r#"{"type":"model_change","id":"m","timestamp":"2026-12-08T10:00:00.000Z"}"#,
            r#"{"type":"custom","customType":"session_exit","timestamp":"2026-12-08T10:00:01.000Z"}"#,
        ]
        .join("\n");
        assert_eq!(session_meta(&file, "fallback").expect("a session").updated_at, Some(1_796_551_209_000));
    }

    #[test]
    fn without_a_name_the_first_prompt_titles_it() {
        let file = [
            r#"{"type":"session","id":"s-2","cwd":"/w/alpha","timestamp":"2026-12-06T10:00:00.000Z"}"#,
            r#"{"type":"message","timestamp":"2026-12-06T10:00:01.000Z","message":{"role":"user","content":"Fix  the\nsidebar filters"}}"#,
        ]
        .join("\n");
        let session = session_meta(&file, "fallback").expect("a session");
        assert_eq!(session.title, "Fix the sidebar filters", "whitespace collapses");
    }

    #[test]
    fn a_system_only_file_is_not_a_session() {
        let file = [
            r#"{"type":"session","id":"s-3","cwd":"/w/alpha"}"#,
            r#"{"type":"message","message":{"role":"system","content":""}}"#,
        ]
        .join("\n");
        assert!(session_meta(&file, "fallback").is_none(), "no prompt, no row");
    }

    #[test]
    fn a_session_file_reads_back_as_items_with_its_calls_and_their_results() {
        let file = [
            r#"{"type":"message","id":"u1","parentId":null,"timestamp":"2026-12-06T10:00:01.000Z","message":{"role":"user","content":"Fix the tests"}}"#,
            r#"{"type":"message","id":"a1","parentId":"u1","timestamp":"2026-12-06T10:00:02.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Looking."},{"type":"toolCall","id":"call_1","name":"bash","arguments":{"command":"ls"}}]}}"#,
            r#"{"type":"message","id":"r1","parentId":"a1","timestamp":"2026-12-06T10:00:03.000Z","message":{"role":"toolResult","toolCallId":"call_1","toolName":"bash","content":[{"type":"text","text":"a.txt"}],"isError":false}}"#,
            r#"{"type":"message","id":"a2","parentId":"r1","timestamp":"2026-12-06T10:00:04.000Z","message":{"role":"assistant","content":[{"type":"text","text":"One test fails."}]}}"#
        ]
        .join("\n");
        let items = session_items(&file);
        let kinds: Vec<&str> = items.iter().filter_map(|item| item.get("kind").and_then(|k| k.as_str())).collect();
        assert_eq!(kinds, vec!["user", "assistant", "tool", "assistant"]);
        assert_eq!(items[0].get("text").and_then(|t| t.as_str()), Some("Fix the tests"));
        assert_eq!(items[2].get("name").and_then(|n| n.as_str()), Some("bash"));
        assert_eq!(items[2].get("output").and_then(|o| o.as_str()), Some("a.txt"));
        assert_eq!(items[2].get("status").and_then(|s| s.as_str()), Some("done"));
        let args = items[2].get("args").and_then(|a| a.as_str()).unwrap_or("");
        assert!(args.contains("ls"), "args were {args:?}");
    }

    #[test]
    fn the_leafs_ancestors_and_latest_compaction_are_the_transcript() {
        // Pi records a fork's attempts in append order, not as one linear conversation.
        // A recorded v3 shape: title, header, an attempt, its tool result, and another attempt.
        let file = [
            r#"{"type":"title","title":"A fork"}"#,
            r#"{"type":"session","version":3,"id":"s1","cwd":"/p"}"#,
            r#"{"type":"message","id":"u1","parentId":null,"timestamp":"2026-01-01T00:00:01.000Z","message":{"role":"user","content":"first","timestamp":1}}"#,
            r#"{"type":"message","id":"a1","parentId":"u1","timestamp":"2026-01-01T00:00:02.000Z","message":{"role":"assistant","content":[{"type":"toolCall","id":"call-old","name":"read","arguments":{"path":"old.ts"}}],"timestamp":2}}"#,
            r#"{"type":"message","id":"r1","parentId":"a1","timestamp":"2026-01-01T00:00:03.000Z","message":{"role":"toolResult","toolCallId":"call-old","content":[{"type":"text","text":"abandoned result"}],"timestamp":3}}"#,
            r#"{"type":"message","id":"a2","parentId":"u1","timestamp":"2026-01-01T00:00:04.000Z","message":{"role":"assistant","content":[{"type":"toolCall","id":"call-new","name":"read","arguments":{"path":"new.ts"}}],"timestamp":4}}"#,
            r#"{"type":"message","id":"r2","parentId":"a2","timestamp":"2026-01-01T00:00:05.000Z","message":{"role":"toolResult","toolCallId":"call-new","content":[{"type":"text","text":"kept result"}],"timestamp":5}}"#,
            r#"{"type":"compaction","id":"c1","parentId":"r2","timestamp":"2026-01-01T00:00:06.000Z","firstKeptEntryId":"a2","summary":"old goes away"}"#,
            r#"{"type":"branch_summary","id":"b1","parentId":"c1","summary":"returned"}"#,
            r#"{"type":"custom_message","id":"x1","parentId":"b1","customType":"goal","content":"hidden goal","display":false}"#,
            r#"{"type":"message","id":"u2","parentId":"x1","timestamp":"2026-01-01T00:00:07.000Z","message":{"role":"user","content":[{"type":"image","data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==","mimeType":"image/png"},{"type":"text","text":"after compaction"}],"timestamp":7}}"#,
        ].join("\n");
        let items = session_items(&file);
        let kinds: Vec<&str> = items.iter().filter_map(|item| item.get("kind").and_then(|kind| kind.as_str())).collect();
        assert_eq!(kinds, vec!["notice", "tool", "notice", "user"], "items were {items:?}");
        assert_eq!(items[0]["text"], "Earlier conversation was compacted");
        assert_eq!(items[1]["name"], "read");
        assert_eq!(items[1]["output"], "kept result");
        assert_eq!(items[1]["status"], "done");
        assert_eq!(items[1]["id"], "t:call-new");
        assert_eq!(items[1]["at"], 4);
        assert!(serde_json::to_string(&items).is_ok_and(|text| !text.contains("abandoned") && !text.contains("hidden goal")));
    }

    #[test]
    fn a_long_active_branch_keeps_every_prompt() {
        let mut lines = Vec::new();
        for at in 0..2100 {
            lines.push(format!(
                r#"{{"type":"message","id":"m{at}","parentId":{},"timestamp":"2026-12-06T10:00:00.000Z","message":{{"role":"user","content":"prompt {at}"}}}}"#, if at == 0 { "null".to_string() } else { format!("\"m{}\"", at - 1) }
            ));
        }
        let items = session_items(&lines.join("\n"));
        assert_eq!(items.len(), 2100, "historyToItems does not truncate the active branch");
        assert_eq!(items[999].get("text").and_then(|t| t.as_str()), Some("prompt 999"));
        assert_eq!(items[2099].get("text").and_then(|t| t.as_str()), Some("prompt 2099"));
    }

    #[test]
    fn a_file_and_a_string_reconstruct_the_same_branch() {
        let dir = std::env::temp_dir().join(format!("awui-history-stream-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("session.jsonl");
        let text = [
            r#"{"type":"session","id":"s1"}"#,
            r#"{"type":"message","id":"a","parentId":null,"message":{"role":"user","content":[{"type":"text","text":"prompt with \"escapes\""}]}}"#,
            r#"{"type":"message","id":"b","parentId":"a","message":{"role":"assistant","content":[{"type":"text","text":"answer"}]}}"#,
            r#"{"type":"message","id":"c","parentId":"a","message":{"role":"assistant","content":[{"type":"text","text":"abandoned"}]}}"#,
            r#"{"type":"message","id":"d","parentId":"b","message":{"role":"assistant","content":[{"type":"toolCall","id":"call","name":"read","arguments":{"path":"file.ts"}}]}}"#,
            r#"{"type":"message","id":"e","parentId":"d","message":{"role":"toolResult","toolCallId":"call","content":"output","timestamp":1}}"#,
            "{\"type\":\"message\",\"id\":\"torn\"",
        ].join("\n");
        std::fs::write(&file, &text).unwrap();
        let streamed = session_items_file(&file).unwrap();
        assert_eq!(streamed, session_items(&text));
        assert_eq!(streamed[1]["text"], "answer");
        assert_eq!(streamed[2]["output"], "output");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn text_blocks_and_large_tool_output_follow_the_reference_bounds() {
        let long = "x".repeat(20_000);
        let file = format!(
            "{}\n{}\n{}\n{}",
            r#"{"type":"session","id":"s1"}"#,
            r#"{"type":"message","id":"a1","parentId":null,"message":{"role":"assistant","content":[{"type":"text","text":"first"},{"type":"text","text":"second"},{"type":"toolCall","id":"c1","name":"bash","arguments":{}}],"model":"m1","timestamp":1}}"#,
            r#"{"type":"message","id":"r1","parentId":"a1","message":{"role":"toolResult","toolCallId":"c1","content":[]}}"#,
            serde_json::json!({"type":"message","id":"r2","parentId":"r1","message":{"role":"toolResult","toolCallId":"c1","content":[{"type":"text","text":long}],"timestamp":20}}),
        );
        let items = session_items(&file);
        assert_eq!(items[0]["text"], "first\nsecond");
        assert_eq!(items[0]["model"], "m1");
        assert_eq!(items[0]["at"], 1);
        assert_eq!(items[1]["status"], "done");
        assert_eq!(items[1]["truncated"], true);
        assert_eq!(items[1]["output"].as_str().unwrap().encode_utf16().count(), 15_984, "16,000 UTF-16 units reduced to the bounded size");
        assert!(items[1]["output"].as_str().unwrap().contains("4040 chars omitted"));
        assert_eq!(items[1]["endedAt"], 20);
    }

    #[test]
    fn real_pi_and_omp_session_files_parse_without_writes() {
        if std::env::var("AWUI_REAL_SESSION_READS").ok().as_deref() != Some("1") { return }
        let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else { return };
        let current = std::env::var("OPENCODE_SESSION_ID").unwrap_or_default();
        let mut seen = 0;
        for root in [home.join(".pi/agent/sessions"),home.join(".omp/agent/sessions")] {
            let Ok(dirs) = std::fs::read_dir(&root) else { continue };
            for dir in dirs.flatten().take(40) {
                let Ok(files) = std::fs::read_dir(dir.path()) else { continue };
                for file in files.flatten() {
                    let path = file.path();
                    if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") || path.to_string_lossy().contains(&current) || seen >= 6 { continue }
                    if file_meta_for_test(&path).is_some() {
                        let items = session_items_file(&path).unwrap_or_default();
                        assert!(!items.is_empty(),"real native record has no visible rows: {}",path.display());
                        seen += 1;
                    }
                }
            }
        }
        assert!(seen > 0,"no recorded native sessions available to validate read-only reconstruction");
    }

    #[test]
    fn a_root_lists_the_projects_inside_it_newest_first() {
        let root = std::env::temp_dir().join(format!("awui-pi-sessions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let inside = root.join(sessions_dir_name("/w/code/one"));
        let outside = root.join(sessions_dir_name("/elsewhere"));
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(
            inside.join("2026-12-06T10-00-00-000Z_one.jsonl"),
            r#"{"type":"session","id":"one","cwd":"/w/code/one","timestamp":"2026-12-06T10:00:00.000Z"}
{"type":"message","timestamp":"2026-12-06T10:00:01.000Z","message":{"role":"user","content":"older"}}"#,
        )
        .unwrap();
        std::fs::write(
            inside.join("2026-12-06T11-00-00-000Z_two.jsonl"),
            r#"{"type":"session","id":"two","cwd":"/w/code/one","timestamp":"2026-12-06T11:00:00.000Z"}
{"type":"message","timestamp":"2026-12-06T11:00:01.000Z","message":{"role":"user","content":"newer"}}"#,
        )
        .unwrap();
        std::fs::write(
            outside.join("2026-12-06T12-00-00-000Z_three.jsonl"),
            r#"{"type":"session","id":"three","cwd":"/elsewhere","timestamp":"2026-12-06T12:00:00.000Z"}
{"type":"message","message":{"role":"user","content":"outside"}}"#,
        )
        .unwrap();
        let mut cache = crate::jsonl::FoldStore::new("pi-meta-test", META_FOLD_SHAPE);
        let recent = list_recent_sessions(&mut cache, &root, &[PathBuf::from("/w/code")], 10, false);
        assert_eq!(recent.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["newer", "older"]);
        let _ = std::fs::remove_dir_all(&root);
    }
    #[test]
    fn omps_own_title_slot_names_a_session_over_its_first_prompt() {
        let scratch = crate::testing::Scratch::new("omp-title-slot");
        let file = scratch.path.join("one.jsonl");
        let write = |title: &str| std::fs::write(&file, [
            format!("{:<200}", serde_json::json!({"type":"title","title":title}).to_string()),
            serde_json::json!({"type":"session","id":"one","cwd":"/w/code","timestamp":"2026-12-06T10:00:00.000Z"}).to_string(),
            serde_json::json!({"type":"message","message":{"role":"user","content":"the prompt"}}).to_string(),
        ].join("\n")).unwrap();
        write("Named by omp");
        assert_eq!(head_title(&file).as_deref(), Some("Named by omp"));
        write("Renamed");
        assert_eq!(head_title(&file).as_deref(), Some("Renamed"), "the slot is rewritten in place, so it is read each time");
    }
    #[test]
    fn native_usage_follows_the_first_record_and_skips_torn_or_non_message_lines() {
        let scratch = crate::testing::Scratch::new("native-usage-record");
        let file = scratch.path.join("native.jsonl");
        let lines = [
            serde_json::json!({"type":"title","title":"recorded title"}),
            serde_json::json!({"type":"session","id":"native","cwd":scratch.path}),
            serde_json::json!({"type":"message","timestamp":"2026-12-06T10:00:01.000Z","message":{"role":"user","content":"no model call"}}),
            serde_json::json!({"type":"message","timestamp":"2026-12-06T10:00:02.000Z","message":{"role":"assistant","usage":{"output":3}}}),
        ];
        std::fs::write(&file,lines.iter().map(Value::to_string).collect::<Vec<_>>().join("\n")).unwrap();
        assert_eq!(native_usage_file(&file,&scratch.path).unwrap()[0].output,3);
        assert_eq!(native_usage_file(&file,Path::new("/elsewhere")).unwrap().len(),1,"Pi skips its leading title slot when checking the project header");
        assert_eq!(native_usage_file(&file,&scratch.path).unwrap()[0].at,1_796_551_202_000);
        assert!(native_usage_file(&file.with_file_name("missing.jsonl"),&scratch.path).is_none());

        let nested = scratch.path.join("2026-12-06T10-00-00-000Z_native");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("agent_native.jsonl"),lines[1].to_string()).unwrap();
        assert!(session_file(&scratch.path,"native").is_some());
        assert!(session_file(&scratch.path,"agent").is_none(),"an artifact file name cannot impersonate a session");
    }
}
