//! Pi's session files (`src/server/harness/session-files.ts` + `pi.ts`'s listing), as far as a
//! session listings and resumed histories need them.
//!
//! The format is documented by the installed package (`docs/session-format.md`): one JSON object
//! per line, a `session` header carrying `id` and `cwd`, `message` entries carrying a role and
//! content, and a `session_info` entry that may name the session. The folder is
//! `~/.pi/agent/sessions/--<path with its symbols dashed>--/`.
//!
//! The listing parser reads only what a sidebar row shows — id, folder, title, last activity.
//! History reconstruction walks the entry tree below rather than mistaking append order for one branch.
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

pub const META_FOLD_SHAPE: &str = "id,cwd,name,first_user,messages,last";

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
    cwd: Option<&'a str>,
    name: Option<&'a str>,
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
            fold.cwd = entry.cwd.map(str::to_string);
        }
        "session_info" => {
            if let Some(shown) = entry.name.map(str::trim)
                && !shown.is_empty()
            { fold.name = Some(shown.to_string()); }
        }
        "message" => {
            let Some(raw) = entry.message else { return };
            let Ok(message) = serde_json::from_str::<RawMessage>(raw.get()) else { return };
            let role = message.role.unwrap_or("");
            if role != "user" && role != "assistant" { return; }
            fold.messages += 1;
            if role == "user" && fold.first_user.is_none() {
                let first = serde_json::from_str::<FirstMessage>(raw.get()).ok();
                let collapsed = first.and_then(|first| first.content).map_or_else(String::new, |content| first_text_value(content.get()))
                    .split_whitespace().collect::<Vec<_>>().join(" ");
                if !collapsed.is_empty() { fold.first_user = Some(collapsed); }
            }
        }
        _ => {}
    }
    if let Some(at) = entry.timestamp.as_ref().and_then(timestamp) {
        fold.last = Some(fold.last.map_or(at, |seen| seen.max(at)));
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

/// Every session under `sessions_root` whose own folder is inside one of `roots`, newest first.
pub fn list_recent_sessions(cache: &mut crate::jsonl::FoldStore<PiMetaFold>, sessions_root: &Path, roots: &[PathBuf], limit: usize) -> Vec<PiSession> {
    let mut out = list_files(cache, sessions_root, roots);
    out.sort_by(|a, b| b.updated_at.unwrap_or(0).cmp(&a.updated_at.unwrap_or(0)).then_with(|| b.id.cmp(&a.id)));
    out.truncate(limit);
    cache.flush();
    out
}

fn list_files(cache: &mut crate::jsonl::FoldStore<PiMetaFold>, sessions_root: &Path, roots: &[PathBuf]) -> Vec<PiSession> {
    let paths = folded_paths(sessions_root);
    let folded = crate::jsonl::fold_lines_parallel(cache, paths.clone(), PiMetaFold::default, fold_meta_line);
    let mut out = Vec::new();
    for (file, fold) in paths.into_iter().zip(folded) {
        if let Some(fold) = fold {
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let fallback = stem.rsplit_once('_').map(|(_, id)| id).unwrap_or(stem);
            if let Some(session) = finish_meta(fold, fallback)
                && session.cwd.as_ref().is_some_and(|cwd| roots.iter().any(|root| Path::new(cwd).starts_with(root)))
            { out.push(session); }
        }
    }
    out
}

fn folded_paths(sessions_root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(dirs) = std::fs::read_dir(sessions_root) else { return files };
    for dir in dirs.flatten() {
        let Ok(entries) = std::fs::read_dir(dir.path()) else { continue };
        for file in entries.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl")
                || !file.file_type().map(|kind| kind.is_file()).unwrap_or(false)
            { continue; }
            files.push(path);
        }
    }
    files
}

/// One session file's active-branch conversation as awui's items.
///
/// The last entry is the leaf: its ancestors exclude attempts left behind by a fork. The latest
/// compaction keeps its own tail, with a notice for the earlier conversation it replaced.
pub fn session_items(text: &str) -> Vec<Value> {
    let messages = crate::history::branch_messages(text);
    let mut items: Vec<Value> = Vec::new();
    // A long session keeps the newest items, with a notice naming the older rows left out.
    const KEEP: usize = 2000;
    let mut next = 0u64;
    for message in &messages {
        let at = message.get("timestamp").and_then(timestamp).unwrap_or(0);
        match message.get("role").and_then(Value::as_str).unwrap_or("") {
            "user" => {
                let text = content_text(message.get("content"));
                if text.trim().is_empty() {
                    continue;
                }
                next += 1;
                items.push(serde_json::json!({ "kind": "user", "id": format!("h{next}"), "text": text, "at": at }));
            }
            "assistant" => {
                let content = message.get("content");
                let text = content_text(content);
                if !text.trim().is_empty() {
                    next += 1;
                    items.push(serde_json::json!({ "kind": "assistant", "id": format!("h{next}"), "text": text, "thinking": "", "streaming": false, "at": at }));
                }
                // A call rides after the text that asked for it, as the live path draws it.
                for block in content.and_then(Value::as_array).into_iter().flatten() {
                    if block.get("type").and_then(Value::as_str) != Some("toolCall") {
                        continue;
                    }
                    let Some(id) = block.get("id").and_then(Value::as_str) else { continue };
                    let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                    let args = block.get("arguments").cloned().unwrap_or_else(|| serde_json::json!({}));
                    let mut item = serde_json::json!({
                        "kind": "tool",
                        "id": id,
                        "name": name,
                        "args": crate::chats::stringify_args(&args),
                        "status": "running",
                        "category": crate::tool_kind::tool_category(name).as_str(),
                        "paths": crate::chats::tool_paths(&args), "at": at,
                    });
                    if item.get("category").is_none() {
                        item["category"] = Value::String(crate::tool_kind::tool_category(name).as_str().to_string());
                    }
                    items.push(item);
                }
            }
            // The result of a call closes its own item.
            "toolResult" => {
                let Some(call) = message.get("toolCallId").and_then(Value::as_str) else { continue };
                let output = content_text(message.get("content"));
                let is_error = message.get("isError").and_then(Value::as_bool).unwrap_or(false);
                if let Some(item) = items.iter_mut().find(|item| item.get("id").and_then(|id| id.as_str()) == Some(call)) {
                    item["output"] = Value::String(output);
                    item["status"] = Value::String(if is_error { "error" } else { "done" }.to_string());
                }
            }
            "compactionSummary" => {
                next += 1;
                items.push(serde_json::json!({"kind":"notice","id":format!("hn{next}"),"level":"info","text":"Earlier conversation was compacted","at":at}));
            }
            "branchSummary" => {
                next += 1;
                items.push(serde_json::json!({"kind":"notice","id":format!("hn{next}"),"level":"info","text":"Returned from another branch (summarized)"}));
            }
            _ => {}
        }
    }
    if items.len() > KEEP {
        let dropped = items.len() - KEEP;
        items.drain(..dropped);
        items.insert(
            0,
            serde_json::json!({
                "kind": "notice",
                "id": "h0-truncated",
                "level": "info",
                "text": format!("{dropped} earlier items are not shown"),
                "at": 0,
            }),
        );
    }
    items
}

/// The file of one session id under `sessions_root`, wherever its folder is.
pub fn session_file(sessions_root: &Path, native_id: &str) -> Option<PathBuf> {
    let dirs = std::fs::read_dir(sessions_root).ok()?;
    for dir in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(dir.path()) else { continue };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if stem.rsplit_once('_').map(|(_, id)| id) == Some(native_id) {
                return Some(path);
            }
        }
    }
    None
}

fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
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
        assert!(items.iter().filter(|item| item.get("kind").and_then(|kind| kind.as_str()) == Some("assistant")).all(|item| item.get("thinking").and_then(Value::as_str).is_some()));
        assert!(items.iter().filter(|item| item.get("kind").and_then(|kind| kind.as_str()) == Some("tool")).all(|item| item.get("paths").and_then(Value::as_array).is_some()));
        assert_eq!(items[2]["paths"].as_array().map(Vec::len), Some(0), "a command names no file, but its paths field is present");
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
        assert_eq!(items[1]["id"], "call-new");
        assert_eq!(items[1]["at"], 4);
        assert!(serde_json::to_string(&items).is_ok_and(|text| !text.contains("abandoned") && !text.contains("hidden goal")));
    }

    #[test]
    fn a_very_long_session_keeps_its_newest_items_and_says_what_it_dropped() {
        let mut lines = Vec::new();
        for at in 0..2100 {
            lines.push(format!(
                r#"{{"type":"message","id":"m{at}","parentId":{},"timestamp":"2026-12-06T10:00:00.000Z","message":{{"role":"user","content":"prompt {at}"}}}}"#, if at == 0 { "null".to_string() } else { format!("\"m{}\"", at - 1) }
            ));
        }
        let items = session_items(&lines.join("\n"));
        assert_eq!(items.len(), 2001, "one notice and the kept items");
        assert_eq!(items[0].get("kind").and_then(|k| k.as_str()), Some("notice"));
        assert!(
            items[0].get("text").and_then(|t| t.as_str()).unwrap_or("").contains("100 earlier items"),
            "the notice counts what it dropped: {:?}",
            items[0].get("text")
        );
        assert_eq!(items[2000].get("text").and_then(|t| t.as_str()), Some("prompt 2099"), "the newest item is kept");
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
        let recent = list_recent_sessions(&mut cache, &root, &[PathBuf::from("/w/code")], 10);
        assert_eq!(recent.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["newer", "older"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
