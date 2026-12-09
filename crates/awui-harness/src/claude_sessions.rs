//! Claude Code's session files (`src/server/harness/claude-sessions.ts`), as far as a listing
//! needs them.
//!
//! The CLI writes one JSONL file per session under `$CLAUDE_CONFIG_DIR/projects/<dashed-cwd>/`.
//! A sidebar row needs four things from it: the session's own id, the folder it ran in, a title,
//! and when it was last touched. This module folds exactly those, and nothing else — no
//! transcript, no usage, no branch ordering, which are separate ports.
//!
//! Two rules matter for a title to be honest: a prompt is a `user` entry that is not a tool
//! result, not a slash command's own stdout, not a hidden marker and not an interruption; and a
//! session with no prompt at all is not listed, because a row titled "Untitled" with nothing in
//! it is worse than no row.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// A session the CLI wrote to disk, as a listing shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeSession {
    pub id: String,
    pub cwd: Option<String>,
    pub title: String,
    pub updated_at: Option<i64>,
    pub prompts: u32,
}

/// The folder the CLI keeps one working directory's sessions in: every symbol becomes a dash.
pub fn project_dir_name(cwd: &str) -> String {
    cwd.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect()
}

/// Fold one session file's lines into a listing row; `None` when it holds no prompt.
/// Fold one session file's lines into a listing row; `None` when it holds no prompt.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ClaudeMetaFold {
    cwd: Option<String>,
    session_id: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    last: Option<i64>,
    prompts: u32,
    first_prompt: Option<String>,
}

pub const META_FOLD_SHAPE: &str = "cwd,session_id,custom_title,ai_title,last,prompts,first_prompt";

pub fn fold_meta_entry(fold: &mut ClaudeMetaFold, entry: &Value) {
    if fold.cwd.is_none() { fold.cwd = entry.get("cwd").and_then(Value::as_str).map(str::to_string); }
    if fold.session_id.is_none() { fold.session_id = entry.get("sessionId").and_then(Value::as_str).map(str::to_string); }
    match entry.get("type").and_then(Value::as_str).unwrap_or("") {
        "custom-title" => {
            if let Some(title) = entry.get("customTitle").and_then(Value::as_str).map(str::trim)
                && !title.is_empty()
            {
                fold.custom_title = Some(title.to_string());
            }
        }
        "ai-title" => {
            if let Some(title) = entry.get("aiTitle").and_then(Value::as_str).map(str::trim)
                && !title.is_empty()
            {
                fold.ai_title = Some(title.to_string());
            }
        }
        _ => {}
    }
    if let Some(at) = entry.get("timestamp").and_then(timestamp) {
        fold.last = Some(fold.last.map_or(at, |seen| seen.max(at)));
    }
    // A subagent's own turn is not the person's prompt.
    if entry.get("isSidechain").and_then(Value::as_bool) == Some(true) { return; }
    if let Some(prompt) = prompt_text(entry) {
        fold.prompts += 1;
        if fold.first_prompt.is_none() { fold.first_prompt = Some(collapse(&prompt)); }
    }
}

pub fn finish_meta(fold: ClaudeMetaFold, fallback_id: &str) -> Option<ClaudeSession> {
    if fold.prompts == 0 { return None; }
    let first = fold.first_prompt.unwrap_or_default();
    let title = fold.custom_title.or(fold.ai_title).or_else(|| {
        let cut: String = first.chars().take(80).collect();
        (!cut.is_empty()).then_some(cut)
    }).unwrap_or_else(|| "Untitled".to_string());
    Some(ClaudeSession {
        id: fold.session_id.unwrap_or_else(|| fallback_id.to_string()),
        cwd: fold.cwd,
        title,
        updated_at: fold.last,
        prompts: fold.prompts,
    })
}

pub fn session_meta(text: &str, fallback_id: &str) -> Option<ClaudeSession> {
    finish_meta(crate::jsonl::fold_jsonl_text(text, ClaudeMetaFold::default, fold_meta_entry), fallback_id)
}

/// Every session file of one working directory, newest first.
///
/// A file's own `cwd` decides, not the folder name: the folder name is lossy (two paths can
/// dash to the same name), so a session that says it ran elsewhere is skipped.
pub fn list_sessions(cache: &mut crate::jsonl::FoldStore<ClaudeMetaFold>, projects_root: &Path, cwd: &str) -> Vec<ClaudeSession> {
    let dir = projects_root.join(project_dir_name(cwd));
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("jsonl") { files.push(path); }
        }
    }
    let mut out = map_files(cache, files.into_iter());
    out.retain_mut(|session| session.cwd.as_ref().is_none_or(|other| other == cwd));
    out.sort_by(|a, b| b.updated_at.unwrap_or(0).cmp(&a.updated_at.unwrap_or(0)).then_with(|| b.id.cmp(&a.id)));
    cache.flush();
    out
}

/// Every session under `projects_root` whose own folder is inside one of `roots`, newest first.
/// Files are statted newest first, but every file's cached metadata participates in root
/// filtering before the bounded result is sorted. A workspace with many files cannot hide a
/// workspace with fewer files merely because parsing stopped early.
pub fn list_recent_sessions(cache: &mut crate::jsonl::FoldStore<ClaudeMetaFold>, projects_root: &Path, roots: &[std::path::PathBuf], limit: usize) -> Vec<ClaudeSession> {
    let mut files = Vec::new();
    if let Ok(dirs) = std::fs::read_dir(projects_root) {
        for dir in dirs.flatten() {
            if let Ok(entries) = std::fs::read_dir(dir.path()) {
                for file in entries.flatten() {
                    let path = file.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("jsonl") { continue; }
                    let Ok(metadata) = path.metadata() else { continue };
                    if !metadata.is_file() { continue; }
                    let mtime = metadata.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i128);
                    files.push((mtime, path));
                }
            }
        }
    }
    files.sort_by(|(at, a), (bt, b)| bt.cmp(at).then_with(|| b.cmp(a)));
    let mut out = map_files(cache, files.into_iter().map(|(_, path)| path)).into_iter()
        .filter(|session| session.cwd.as_ref().is_some_and(|cwd| roots.iter().any(|root| std::path::Path::new(cwd).starts_with(root))))
        .collect::<Vec<_>>();
    out.sort_by(|a, b| b.updated_at.unwrap_or(0).cmp(&a.updated_at.unwrap_or(0)).then_with(|| b.id.cmp(&a.id)));
    out.truncate(limit);
    cache.flush();
    out
}

/// Listing files through one cache; the helper keeps one-project and all-project reads alike.
fn map_files(cache: &mut crate::jsonl::FoldStore<ClaudeMetaFold>, files: impl Iterator<Item = PathBuf>) -> Vec<ClaudeSession> {
    let files = files.collect::<Vec<_>>();
    crate::jsonl::fold_jsonl_parallel(cache, files.clone(), ClaudeMetaFold::default, fold_meta_entry).into_iter().zip(files).filter_map(|(fold, path)| {
        let fold = fold?;
        let fallback = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("");
        finish_meta(fold, fallback)
    }).collect()
}

/// One session file's transcript as awui's own items, in the order it was written.
///
/// The reference folds these entries into a Pi-family transcript and then into items; this goes
/// straight to items, which is the same shape one step shorter. What it keeps: the person's
/// prompts, each assistant message once (the CLI writes one entry per content block, so entries
/// sharing a message id are one item), and every tool call with the result that closed it.
///
/// What it drops, honestly: subagent turns (`isSidechain`), compact summaries and the CLI's own
/// markers — none of them are things either side said to the other.
pub fn session_items(text: &str) -> Vec<Value> {
    let mut items: Vec<Value> = Vec::new();
    // An assistant message spans several entries; the id keeps them together.
    let mut open_message: Option<String> = None;
    let mut next = 0u64;
    // `h` marks an item read from a file; a live item is `{chat_id}-i{n}`, so the two never clash
    // inside one chat and a resumed chat can carry on appending its own.
    let mut new_id = |next: &mut u64| {
        *next += 1;
        format!("h{next}")
    };

    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let at = entry.get("timestamp").and_then(timestamp).unwrap_or(0);
        match entry.get("type").and_then(Value::as_str).unwrap_or("") {
            "user" => {
                let Some(content) = entry.get("message").and_then(|message| message.get("content")) else { continue };
                // The results of the calls this turn made close those items.
                if let Some(blocks) = content.as_array() {
                    let results: Vec<&Value> = blocks
                        .iter()
                        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
                        .collect();
                    if !results.is_empty() {
                        for block in results {
                            let Some(call) = block.get("tool_use_id").and_then(Value::as_str) else { continue };
                            let output = text_of(block.get("content").unwrap_or(&Value::Null));
                            let is_error = block.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                            if let Some(item) = items
                                .iter_mut()
                                .find(|item| item.get("id").and_then(|id| id.as_str()) == Some(call))
                            {
                                item["output"] = Value::String(output);
                                item["status"] = Value::String("done".to_string());
                                if is_error {
                                    item["isError"] = Value::Bool(true);
                                }
                            }
                        }
                        continue;
                    }
                }
                if let Some(prompt) = classify_user(&entry) {
                    // A prompt starts a new turn, so the next assistant block is its own message.
                    open_message = None;
                    let id = new_id(&mut next);
                    items.push(json_item(id, "user", at, prompt));
                }
            }
            "assistant" => {
                let message_id = entry
                    .get("message")
                    .and_then(|message| message.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let Some(blocks) = entry.get("message").and_then(|message| message.get("content")).and_then(Value::as_array)
                else {
                    continue;
                };
                for block in blocks {
                    match block.get("type").and_then(Value::as_str).unwrap_or("") {
                        "text" => {
                            let text = block.get("text").and_then(Value::as_str).unwrap_or("");
                            if text.trim().is_empty() {
                                continue;
                            }
                            let at_index = assistant_at(&mut items, &mut open_message, message_id.as_deref(), at, &mut next);
                            let item = &mut items[at_index];
                            let joined = format!("{}{}", item.get("text").and_then(|t| t.as_str()).unwrap_or(""), text);
                            item["text"] = Value::String(joined);
                        }
                        "thinking" => {
                            let thinking = block.get("thinking").and_then(Value::as_str).unwrap_or("");
                            if thinking.trim().is_empty() {
                                continue;
                            }
                            let at_index = assistant_at(&mut items, &mut open_message, message_id.as_deref(), at, &mut next);
                            let item = &mut items[at_index];
                            let joined =
                                format!("{}{}", item.get("thinking").and_then(|t| t.as_str()).unwrap_or(""), thinking);
                            item["thinking"] = Value::String(joined);
                        }
                        "tool_use" => {
                            let Some(call_id) = block.get("id").and_then(Value::as_str) else { continue };
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                            let args = block.get("input").cloned().unwrap_or_else(|| serde_json::json!({}));
                            let mut item = json_item(call_id.to_string(), "tool", at, String::new());
                            item["name"] = Value::String(name.to_string());
                            item["args"] = Value::String(crate::chats::stringify_args(&args));
                            item["status"] = Value::String("running".to_string());
                            item["category"] =
                                Value::String(crate::tool_kind::tool_category(name).as_str().to_string());
                            item["paths"] = serde_json::to_value(crate::chats::tool_paths(&args)).unwrap_or_default();
                            items.push(item);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    items
}

/// The item index of the assistant message being written, opening it when this entry carries a
/// new message id. A message's entries arrive in any order — thinking can precede its text — so
/// the item exists from the first block, not from the first text.
fn assistant_at(
    items: &mut Vec<Value>,
    open: &mut Option<String>,
    message_id: Option<&str>,
    at: i64,
    next: &mut u64,
) -> usize {
    if open.as_deref() == message_id && message_id.is_some() {
        if let Some(index) = items.iter().rposition(|item| item.get("kind").and_then(|k| k.as_str()) == Some("assistant")) {
            return index;
        }
    }
    *next += 1;
    let id = format!("h{next}");
    let mut item = json_item(id, "assistant", at, String::new());
    item["text"] = Value::String(String::new());
    items.push(item);
    *open = message_id.map(str::to_string);
    items.len() - 1
}

fn json_item(id: String, kind: &str, at: i64, text: String) -> Value {
    serde_json::json!({ "kind": kind, "id": id, "text": text, "at": if at == 0 { 0 } else { at } })
}

/// The text of a prompt the person sent: typed, a slash command, or injected mid-turn.
fn prompt_text(entry: &Value) -> Option<String> {
    // A message sent while the turn ran is stored as a `queued_command` attachment; Claude
    // Code's own "a background task finished" note is the same shape and is not a prompt.
    if entry.get("type").and_then(Value::as_str) == Some("attachment") {
        let attachment = entry.get("attachment")?;
        if attachment.get("type").and_then(Value::as_str) != Some("queued_command") {
            return None;
        }
        let prompt = attachment.get("prompt").and_then(Value::as_str)?;
        if prompt.trim().is_empty() || prompt.trim_start().starts_with("<task-notification>") {
            return None;
        }
        return Some(prompt.to_string());
    }
    if entry.get("type").and_then(Value::as_str) != Some("user") {
        return None;
    }
    classify_user(entry)
}

/// What a `user` entry is, as the transcript shows it: only a prompt counts here.
fn classify_user(entry: &Value) -> Option<String> {
    if entry.get("isMeta").and_then(Value::as_bool) == Some(true)
        || entry.get("isVisibleInTranscriptOnly").and_then(Value::as_bool) == Some(true)
        || entry.get("isCompactSummary").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let content = entry.get("message")?.get("content")?;
    if let Some(blocks) = content.as_array() {
        // A tool's own result is not something the person said.
        if blocks.iter().any(|block| block.get("type").and_then(Value::as_str) == Some("tool_result")) {
            return None;
        }
    }
    let text = text_of(content);
    let trimmed = text.trim();
    let has_image = content
        .as_array()
        .map(|blocks| blocks.iter().any(|block| block.get("type").and_then(Value::as_str) == Some("image")))
        .unwrap_or(false);
    if trimmed.is_empty() && !has_image {
        return None;
    }
    if trimmed.starts_with("[Request interrupted by user") && trimmed.ends_with(']') {
        return None;
    }
    // A slash command is stored as tags; it reads as the command the person typed.
    if let Some(command) = tag(trimmed, "command-name") {
        let name = if command.starts_with('/') { command } else { format!("/{command}") };
        return Some(match tag(trimmed, "command-args") {
            Some(args) => format!("{name} {args}"),
            None => name,
        });
    }
    if tag(trimmed, "local-command-stdout").is_some() {
        return None;
    }
    for marker in ["<local-command-caveat>", "<local-command-stderr>", "<system-reminder>"] {
        if trimmed.starts_with(marker) {
            return None;
        }
    }
    Some(trimmed.to_string())
}

/// The inside of `<name>…</name>`, when the text holds one.
fn tag(text: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].to_string())
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

/// A timestamp as milliseconds: an RFC 3339 string the CLI writes, or a number.
fn timestamp(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => rfc3339_ms(text),
        _ => None,
    }
}

/// `2026-12-06T16:34:54.501Z` as milliseconds, which is all a listing needs.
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
    // Days since the epoch, by the civil-from-days algorithm: no date crate for one field.
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1_000 + millis.unwrap_or(0))
}

/// One line, whitespace collapsed: a title never wraps in a sidebar row.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(entries: &[&str]) -> String {
        entries.join("\n")
    }

    #[test]
    fn a_typed_prompt_titles_the_session_and_counts_as_one_turn() {
        let file = lines(&[
            r#"{"type":"user","sessionId":"s-1","cwd":"/w/alpha","timestamp":"2026-12-06T10:00:00.000Z","message":{"role":"user","content":"Fix   the sidebar\nfilters"}}"#,
            r#"{"type":"assistant","timestamp":"2026-12-06T10:00:30.000Z","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}"#,
        ]);
        let session = session_meta(&file, "fallback").expect("a prompt makes a session");
        assert_eq!(session.id, "s-1");
        assert_eq!(session.cwd.as_deref(), Some("/w/alpha"));
        assert_eq!(session.title, "Fix the sidebar filters", "whitespace collapses in a title");
        assert_eq!(session.prompts, 1);
        // 2026-12-06T10:00:30.000Z, checked against the interpreter's own clock conversion.
        assert_eq!(session.updated_at, Some(1_796_551_230_000), "the newest entry's own time");
    }

    #[test]
    fn a_custom_title_wins_over_the_first_prompt_and_an_ai_title_comes_between() {
        let prompt = r#"{"type":"user","timestamp":"2026-12-06T10:00:00.000Z","message":{"role":"user","content":"the first prompt"}}"#;
        let ai = r#"{"type":"ai-title","aiTitle":"A generated name","timestamp":"2026-12-06T10:01:00.000Z"}"#;
        let custom = r#"{"type":"custom-title","customTitle":"My own name","timestamp":"2026-12-06T10:02:00.000Z"}"#;
        assert_eq!(session_meta(&lines(&[prompt, ai]), "f").unwrap().title, "A generated name");
        assert_eq!(session_meta(&lines(&[prompt, ai, custom]), "f").unwrap().title, "My own name");
    }

    #[test]
    fn what_is_not_a_prompt_is_not_counted() {
        let cases = [
            // A tool's own result.
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#,
            // The CLI's own markers.
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"meta"}}"#,
            r#"{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"summary"}}"#,
            // A slash command's stdout.
            r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout>Compacted </local-command-stdout>"}}"#,
            // An interruption.
            r#"{"type":"user","message":{"role":"user","content":"[Request interrupted by user for tool use]"}}"#,
            // A background task's notification, which is a queued attachment.
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"<task-notification><summary>done</summary></task-notification>"}}"#,
        ];
        for case in cases {
            assert!(session_meta(case, "f").is_none(), "not a prompt: {case}");
        }
    }

    #[test]
    fn a_slash_command_reads_as_the_command_the_person_typed() {
        let entry = r#"{"type":"user","message":{"role":"user","content":"<command-name>/review</command-name>\n<command-args>the diff</command-args>"}}"#;
        assert_eq!(session_meta(entry, "f").unwrap().title, "/review the diff");
    }

    #[test]
    fn a_sidechain_turn_is_a_subagents_prompt_not_the_persons() {
        let subagent = r#"{"type":"user","isSidechain":true,"message":{"role":"user","content":"read this file"}}"#;
        assert!(session_meta(subagent, "f").is_none());
    }

    #[test]
    fn a_mid_turn_message_counts_as_a_prompt() {
        let queued = r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"also fix the tests"}}"#;
        assert_eq!(session_meta(queued, "f").unwrap().title, "also fix the tests");
    }

    #[test]
    fn a_timestamp_is_read_from_the_cli_s_own_shape() {
        assert_eq!(rfc3339_ms("2026-12-06T16:34:54.501Z"), Some(1_796_574_894_501));
        assert_eq!(rfc3339_ms("2026-12-06T16:34:54Z"), Some(1_796_574_894_000));
        assert_eq!(rfc3339_ms("not a time"), None);
    }

    #[test]
    fn a_session_file_reads_back_as_items_in_the_order_it_was_written() {
        let file = lines(&[
            r#"{"type":"user","timestamp":"2026-12-06T10:00:00.000Z","message":{"role":"user","content":"fix the tests"}}"#,
            r#"{"type":"assistant","timestamp":"2026-12-06T10:00:01.000Z","message":{"id":"m1","content":[{"type":"thinking","thinking":"look first"}]}}"#,
            r#"{"type":"assistant","timestamp":"2026-12-06T10:00:02.000Z","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"a.test.ts"}}]}}"#,
            r#"{"type":"user","timestamp":"2026-12-06T10:00:03.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"3 tests"}]}}"#,
            r#"{"type":"assistant","timestamp":"2026-12-06T10:00:04.000Z","message":{"id":"m1","content":[{"type":"text","text":"One is"}]}}"#,
            r#"{"type":"assistant","timestamp":"2026-12-06T10:00:05.000Z","message":{"id":"m1","content":[{"type":"text","text":" failing."}]}}"#,
        ]);
        let items = session_items(&file);
        let kinds: Vec<&str> = items.iter().filter_map(|item| item.get("kind").and_then(|k| k.as_str())).collect();
        // The answer, then the calls it made: the order the live path folds them in, and the CLI
        // keeps one message id across the tool result, so its text stays in one item.
        assert_eq!(kinds, vec!["user", "assistant", "tool"], "items were {items:?}");
        assert_eq!(items[0].get("text").and_then(|t| t.as_str()), Some("fix the tests"));
        assert_eq!(items[1].get("text").and_then(|t| t.as_str()), Some("One is failing."));
        assert_eq!(items[1].get("thinking").and_then(|t| t.as_str()), Some("look first"));
        assert_eq!(items[2].get("name").and_then(|n| n.as_str()), Some("Read"));
        assert_eq!(items[2].get("output").and_then(|o| o.as_str()), Some("3 tests"));
        assert_eq!(items[2].get("status").and_then(|s| s.as_str()), Some("done"));
        assert!(items.iter().filter(|item| item.get("kind").and_then(|kind| kind.as_str()) == Some("assistant")).all(|item| item.get("thinking").and_then(Value::as_str).is_some()));
        assert_eq!(items[2]["paths"], serde_json::json!(["a.test.ts"]));
        // Ids are the chat's own, and a tool item keeps the harness's call id so a result finds it.
        assert_eq!(items[0].get("id").and_then(|i| i.as_str()), Some("h1"));
        assert_eq!(items[2].get("id").and_then(|i| i.as_str()), Some("t1"));
    }

    #[test]
    fn a_subagents_turn_and_the_clis_own_markers_stay_out_of_the_transcript() {
        let file = lines(&[
            r#"{"type":"user","message":{"role":"user","content":"mine"}}"#,
            r#"{"type":"user","isSidechain":true,"message":{"role":"user","content":"a subagent's"}}"#,
            r#"{"type":"assistant","isSidechain":true,"message":{"id":"m2","content":[{"type":"text","text":"subagent answer"}]}}"#,
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"meta"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"[Request interrupted by user]"}}"#,
        ]);
        let items = session_items(&file);
        assert_eq!(items.len(), 1, "items were {items:?}");
        assert_eq!(items[0].get("text").and_then(|t| t.as_str()), Some("mine"));
    }

    #[test]
    fn a_root_lists_the_sessions_of_the_projects_inside_it() {
        let root = std::env::temp_dir().join(format!("awui-claude-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let inside = root.join("proj-a");
        let outside = root.join("proj-b");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(
            inside.join("one.jsonl"),
            r#"{"type":"user","sessionId":"one","cwd":"/w/code/one","message":{"role":"user","content":"inside the root"}}"#,
        )
        .unwrap();
        std::fs::write(
            outside.join("two.jsonl"),
            r#"{"type":"user","sessionId":"two","cwd":"/somewhere/else","message":{"role":"user","content":"outside it"}}"#,
        )
        .unwrap();
        let mut cache = crate::jsonl::FoldStore::new("claude-meta-test", META_FOLD_SHAPE);
        let recent = list_recent_sessions(&mut cache, &root, &[std::path::PathBuf::from("/w/code")], 10);
        assert_eq!(recent.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["inside the root"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_lists_its_own_sessions_newest_first_and_skips_another_folder_s() {
        let root = std::env::temp_dir().join(format!("awui-claude-sessions-{}", std::process::id()));
        let dir = root.join(project_dir_name("/w/alpha"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.jsonl"),
            r#"{"type":"user","sessionId":"a","cwd":"/w/alpha","timestamp":"2026-12-06T10:00:00.000Z","message":{"role":"user","content":"older"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("b.jsonl"),
            r#"{"type":"user","sessionId":"b","cwd":"/w/alpha","timestamp":"2026-12-06T11:00:00.000Z","message":{"role":"user","content":"newer"}}"#,
        )
        .unwrap();
        // A file the folder name suggests belongs here, but says it ran elsewhere.
        std::fs::write(
            dir.join("c.jsonl"),
            r#"{"type":"user","sessionId":"c","cwd":"/w/beta","timestamp":"2026-12-06T12:00:00.000Z","message":{"role":"user","content":"elsewhere"}}"#,
        )
        .unwrap();
        let mut cache = crate::jsonl::FoldStore::new("claude-meta-test", META_FOLD_SHAPE);
        let sessions = list_sessions(&mut cache, &root, "/w/alpha");
        assert_eq!(sessions.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["newer", "older"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
