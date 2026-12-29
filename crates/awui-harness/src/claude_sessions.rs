//! Claude Code's session files (`src/server/harness/claude-sessions.ts`), read-only.
//!
//! The CLI writes one JSONL file per session under `$CLAUDE_CONFIG_DIR/projects/<dashed-cwd>/`.
//! Conversation entries form a tree through `uuid`/`parentUuid`; the active branch is the walk
//! from the last one. Between the messages sit entries the transcript never shows (attachments,
//! hook output, titles, cost snapshots). This module folds a listing row, the transcript, the
//! usage baseline, each call's usage, the branches a retry left behind, and a fork cut after the
//! Nth prompt.
//!
//! Two rules matter for a title to be honest: a prompt is a `user` entry that is not a tool
//! result, not a slash command's own stdout, not a hidden marker and not an interruption; and a
//! session with no prompt at all is not listed, because a row titled "Untitled" with nothing in
//! it is worse than no row.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::chats::now_ms;

/// A call the settle pass closes: the transcript was read whole, so its run is over.
const NO_RESULT: &str = "No result: the run ended before this call answered.";

/// A session the CLI wrote to disk, as a listing shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeSession {
    pub id: String,
    pub cwd: Option<String>,
    pub title: String,
    /// The first prompt, kept so a caller can tell a derived title from the prompt itself.
    pub first_prompt: String,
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
        first_prompt: first.clone(),
        updated_at: fold.last,
        prompts: fold.prompts,
    })
}

/// The title Claude Code recorded for a session, a person's own over the generated one.
pub fn named_title(file: &Path) -> Option<String> {
    let mut fold = ClaudeMetaFold::default();
    crate::jsonl::stream_lines(file, |line| {
        if (line.contains("\"custom-title\"") || line.contains("\"ai-title\"")) && let Ok(entry) = serde_json::from_str::<Value>(line) { fold_meta_entry(&mut fold, &entry); }
    }).ok()?;
    fold.custom_title.or(fold.ai_title)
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
    crate::jsonl::fold_lines_parallel(cache, files.clone(), ClaudeMetaFold::default, fold_meta_line).into_iter().zip(files).filter_map(|(fold, path)| {
        let fold = fold?;
        let fallback = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("");
        finish_meta(fold, fallback)
    }).collect()
}

const CONVERSATION_TYPES: [&str; 4] = ["user", "assistant", "system", "attachment"];

/// The active branch, root first: from the last conversation entry back through parentUuid.
///
/// A later compaction starts a fresh chain at its boundary, but print mode keeps appending to the
/// old leaf; the visible branch cuts at the last boundary, so history starts where the model's
/// context does. `head` is the boundary and its summary, which a copy keeps to preserve context.
pub fn visible_branch(entries: &[Value]) -> (Vec<Value>, bool, Vec<Value>) {
    let boundary = entries.iter().rposition(|entry| {
        entry.get("type").and_then(Value::as_str) == Some("system")
            && entry.get("subtype").and_then(Value::as_str) == Some("compact_boundary")
            && entry.get("isSidechain").and_then(Value::as_bool) != Some(true)
    });
    let branch = active_branch(entries);
    let Some(boundary) = boundary else { return (branch, false, Vec::new()) };
    let Some(boundary_entry) = entries.get(boundary) else { return (branch, false, Vec::new()) };
    let boundary_uuid = boundary_entry.get("uuid").and_then(Value::as_str).unwrap_or("");
    let mut head = vec![boundary_entry.clone()];
    head.extend(
        entries[boundary + 1..]
            .iter()
            .filter(|entry| {
                entry.get("type").and_then(Value::as_str) == Some("user")
                    && entry.get("isCompactSummary").and_then(Value::as_bool) == Some(true)
                    && entry.get("parentUuid").and_then(Value::as_str) == Some(boundary_uuid)
            })
            .cloned(),
    );
    let position: HashMap<String, usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(at, entry)| Some((entry.get("uuid")?.as_str()?.to_string(), at)))
        .collect();
    let head_ids: HashSet<String> = head.iter().filter_map(|entry| entry.get("uuid").and_then(Value::as_str).map(str::to_string)).collect();
    let chain = branch
        .into_iter()
        .filter(|entry| {
            entry.get("uuid").and_then(Value::as_str).and_then(|uuid| position.get(uuid)).is_some_and(|at| *at > boundary)
                && !entry.get("uuid").and_then(Value::as_str).is_some_and(|uuid| head_ids.contains(uuid))
        })
        .collect();
    (chain, true, head)
}

fn active_branch(entries: &[Value]) -> Vec<Value> {
    let mut by_id: HashMap<String, &Value> = HashMap::new();
    let mut leaf: Option<&Value> = None;
    for entry in entries {
        let Some(uuid) = entry.get("uuid").and_then(Value::as_str) else { continue };
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true) { continue }
        let ty = entry.get("type").and_then(Value::as_str).unwrap_or("");
        if !CONVERSATION_TYPES.contains(&ty) { continue }
        by_id.insert(uuid.to_string(), entry);
        leaf = Some(entry);
    }
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut current = leaf;
    while let Some(entry) = current {
        let uuid = entry.get("uuid").and_then(Value::as_str).unwrap_or("").to_string();
        if !seen.insert(uuid.clone()) { break }
        chain.push(entry.clone());
        current = entry.get("parentUuid").and_then(Value::as_str).and_then(|parent| by_id.get(parent).copied());
    }
    chain.reverse();
    chain
}

/// One session file's transcript as awui's own items, in the order it was written.
///
/// What it keeps: the person's prompts, each assistant message once (the CLI writes one entry per
/// content block, so entries sharing a message id are one item), and every tool call with the
/// result that closed it, plus a notice where a compaction cut history.
///
/// What it drops, honestly: subagent turns (`isSidechain`), compact summaries and the CLI's own
/// markers — none of them are things either side said to the other.
pub fn session_items(text: &str) -> Vec<Value> {
    // File reads select the active branch; a bare text fixture has no uuid chain, so it is already
    // in the reference's written transcript order and needs the id-less projection.
    let entries: Vec<Value> = text.lines().filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok()).filter(|entry| entry.get("isSidechain").and_then(Value::as_bool) != Some(true)).collect();
    session_items_in_order(&entries)
}

/// One entry indexed shallowly: branch fields and listing fields, held small so a long file
/// is never retained as parsed values just to find its visible branch or its listing row.
struct HeadRec {
    offset: u64,
    ty: String,
    subtype: String,
    uuid: Option<String>,
    parent: Option<String>,
    sidechain: bool,
    compact_summary: bool,
    at: Option<i64>,
}

struct LineParts {
    rec: HeadRec,
    cwd: Option<String>,
    session_id: Option<String>,
    title: Option<String>,
    at: Option<i64>,
    prompt: Option<String>,
}

fn raw_string(raw: Option<&serde_json::value::RawValue>) -> Option<String> {
    raw.and_then(|raw| serde_json::from_str::<String>(raw.get()).ok())
}

fn raw_bool(raw: Option<&serde_json::value::RawValue>) -> bool {
    raw.is_some_and(|raw| raw.get().trim() == "true")
}

#[derive(serde::Deserialize)]
struct RawHead<'a> {
    #[serde(rename = "type", borrow)]
    ty: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow)]
    subtype: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow)]
    uuid: Option<&'a serde_json::value::RawValue>,
    #[serde(rename = "parentUuid", borrow)]
    parent: Option<&'a serde_json::value::RawValue>,
    #[serde(rename = "isSidechain", borrow)]
    sidechain: Option<&'a serde_json::value::RawValue>,
    #[serde(rename = "isCompactSummary", borrow)]
    compact_summary: Option<&'a serde_json::value::RawValue>,
    #[serde(rename = "isMeta", borrow)]
    is_meta: Option<&'a serde_json::value::RawValue>,
    #[serde(rename = "isVisibleInTranscriptOnly", borrow)]
    visible_only: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow)]
    timestamp: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow)]
    cwd: Option<&'a serde_json::value::RawValue>,
    #[serde(rename = "sessionId", borrow)]
    session_id: Option<&'a serde_json::value::RawValue>,
    #[serde(rename = "customTitle", borrow)]
    custom_title: Option<&'a serde_json::value::RawValue>,
    #[serde(rename = "aiTitle", borrow)]
    ai_title: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow)]
    message: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow)]
    attachment: Option<&'a serde_json::value::RawValue>,
}

/// How a slash command's entry begins.
const COMMAND_ENTRY: [&str; 3] = ["<command-name>", "<command-message>", "<command-args>"];
const COMMAND_OUTPUT: &str = "<local-command-stdout>";

/// The command a person typed, when this entry is one stored as tags. The tags open the entry: a prompt that quotes
/// one somewhere in it is still a prompt.
fn typed_command(trimmed: &str) -> Option<String> {
    if !COMMAND_ENTRY.iter().any(|open| trimmed.starts_with(open)) { return None; }
    let command = tag(trimmed, "command-name")?;
    let name = if command.starts_with('/') { command } else { format!("/{command}") };
    Some(match tag(trimmed, "command-args").filter(|args| !args.trim().is_empty()) { Some(args) => format!("{name} {args}"), None => name })
}

/// The tail of classify_user, on the text and marks a shallow read already took.
fn classify_tail(text: &str, has_tool_result: bool, has_image: bool) -> Option<String> {
    if has_tool_result { return None; }
    let trimmed = text.trim();
    if trimmed.is_empty() && !has_image { return None; }
    if trimmed.starts_with("[Request interrupted by user") && trimmed.ends_with(']') { return None; }
    // The boundary is what a compaction leaves in the transcript. A bare /compact after it says nothing more.
    if let Some(typed) = typed_command(trimmed) { return (typed != "/compact").then_some(typed); }
    if trimmed.starts_with(COMMAND_OUTPUT) { return None; }
    for marker in ["<local-command-caveat>", "<local-command-stderr>", "<system-reminder>", TASK_NOTIFICATION] {
        if trimmed.starts_with(marker) { return None; }
    }
    Some(trimmed.to_string())
}

/// prompt_text on the shallow head: a queued attachment prompt, else a user entry reading.
/// Err asks the caller to fall back to the full-Value reader for this line.
fn shallow_prompt(ty: &str, head: &RawHead<'_>) -> Result<Option<String>, ()> {
    if ty == "attachment" {
        let Some(att) = head.attachment else { return Ok(None) };
        #[derive(serde::Deserialize)]
        struct Att<'a> {
            #[serde(rename = "type", borrow)]
            kind: Option<&'a serde_json::value::RawValue>,
            #[serde(borrow)]
            prompt: Option<&'a serde_json::value::RawValue>,
        }
        let att = serde_json::from_str::<Att<'_>>(att.get()).map_err(|_| ())?;
        if raw_string(att.kind).as_deref() != Some("queued_command") { return Ok(None); }
        let prompt = raw_string(att.prompt).filter(|prompt| !prompt.trim().is_empty());
        return Ok(prompt.filter(|prompt| !task_notification(prompt)));
    }
    if ty != "user" { return Ok(None); }
    if raw_bool(head.is_meta) || raw_bool(head.visible_only) || raw_bool(head.compact_summary) { return Ok(None); }
    let Some(message) = head.message else { return Ok(None) };
    #[derive(serde::Deserialize)]
    struct Msg<'a> {
        #[serde(borrow)]
        content: Option<&'a serde_json::value::RawValue>,
    }
    let message = serde_json::from_str::<Msg<'_>>(message.get()).map_err(|_| ())?;
    let Some(content) = message.content else { return Ok(None) };
    let raw = content.get().trim();
    let (text, has_tool_result, has_image) = if raw.starts_with('"') {
        (serde_json::from_str::<String>(raw).map_err(|_| ())?, false, false)
    } else if raw.starts_with('[') {
        #[derive(serde::Deserialize)]
        struct Block<'a> {
            #[serde(rename = "type", borrow)]
            kind: Option<std::borrow::Cow<'a, str>>,
            #[serde(borrow)]
            text: Option<std::borrow::Cow<'a, str>>,
        }
        let blocks = serde_json::from_str::<Vec<Block<'_>>>(raw).map_err(|_| ())?;
        let mut text = String::new();
        let (mut has_tool_result, mut has_image) = (false, false);
        for block in &blocks {
            match block.kind.as_deref() {
                Some("text") => if let Some(part) = &block.text { text.push_str(part); },
                Some("tool_result") => has_tool_result = true,
                Some("image") => has_image = true,
                _ => {}
            }
        }
        (text, has_tool_result, has_image)
    } else { (String::new(), false, false) };
    Ok(classify_tail(&text, has_tool_result, has_image))
}

fn shallow_parts(head: &RawHead<'_>) -> Result<LineParts, ()> {
    let ty = raw_string(head.ty).unwrap_or_default();
    let prompt = shallow_prompt(&ty, head)?;
    let title = match ty.as_str() {
        "custom-title" => raw_string(head.custom_title),
        "ai-title" => raw_string(head.ai_title),
        _ => None,
    };
    Ok(LineParts {
        rec: HeadRec { offset: 0, ty, subtype: raw_string(head.subtype).unwrap_or_default(), uuid: raw_string(head.uuid), parent: raw_string(head.parent), sidechain: raw_bool(head.sidechain), compact_summary: raw_bool(head.compact_summary), at: None },
        cwd: raw_string(head.cwd),
        session_id: raw_string(head.session_id),
        title,
        at: head.timestamp.and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok()).and_then(|value| timestamp(&value)),
        prompt,
    })
}

/// One entry as a shallow index record plus its listing fields. The fast path borrows
/// scalars and keeps message raw; a refusal (duplicate keys, a typed field the shallow
/// shape rejects) falls back to the full-Value reader, so odd lines keep the old reading.
fn line_parts(line: &str) -> Option<LineParts> {
    if let Ok(head) = serde_json::from_str::<RawHead<'_>>(line)
        && let Ok(parts) = shallow_parts(&head)
    {
        return Some(parts);
    }
    let value = serde_json::from_str::<Value>(line).ok()?;
    let entry = value.as_object()?;
    let ty = entry.get("type").and_then(Value::as_str).unwrap_or("").to_string();
    let title = match ty.as_str() {
        "custom-title" => entry.get("customTitle").and_then(Value::as_str).map(str::to_string),
        "ai-title" => entry.get("aiTitle").and_then(Value::as_str).map(str::to_string),
        _ => None,
    };
    Some(LineParts {
        rec: HeadRec { offset: 0, ty, subtype: entry.get("subtype").and_then(Value::as_str).unwrap_or("").to_string(), uuid: entry.get("uuid").and_then(Value::as_str).map(str::to_string), parent: entry.get("parentUuid").and_then(Value::as_str).map(str::to_string), sidechain: entry.get("isSidechain").and_then(Value::as_bool) == Some(true), compact_summary: entry.get("isCompactSummary").and_then(Value::as_bool) == Some(true), at: None },
        cwd: entry.get("cwd").and_then(Value::as_str).map(str::to_string),
        session_id: entry.get("sessionId").and_then(Value::as_str).map(str::to_string),
        title,
        at: entry.get("timestamp").and_then(timestamp),
        prompt: prompt_text(&value),
    })
}

/// fold_meta_entry on shallow parts, in its order: folder and id first, titles, time,
/// then the prompt count (a sidechain turn is not the person prompt).
fn fold_meta_parts(fold: &mut ClaudeMetaFold, parts: &LineParts) {
    if fold.cwd.is_none() { fold.cwd = parts.cwd.clone(); }
    if fold.session_id.is_none() { fold.session_id = parts.session_id.clone(); }
    match parts.rec.ty.as_str() {
        "custom-title" => {
            if let Some(title) = parts.title.as_deref().map(str::trim).filter(|title| !title.is_empty()) {
                fold.custom_title = Some(title.to_string());
            }
        }
        "ai-title" => {
            if let Some(title) = parts.title.as_deref().map(str::trim).filter(|title| !title.is_empty()) {
                fold.ai_title = Some(title.to_string());
            }
        }
        _ => {}
    }
    if let Some(at) = parts.at {
        fold.last = Some(fold.last.map_or(at, |seen| seen.max(at)));
    }
    if parts.rec.sidechain { return; }
    if let Some(prompt) = &parts.prompt {
        fold.prompts += 1;
        if fold.first_prompt.is_none() { fold.first_prompt = Some(collapse(prompt)); }
    }
}

/// The listing fold on one raw line: the shallow index reader, no parsed entry retained,
/// so a cold listing scans bytes instead of building a value tree per line.
pub fn fold_meta_line(fold: &mut ClaudeMetaFold, line: &str) {
    if let Some(parts) = line_parts(line) { fold_meta_parts(fold, &parts); }
}

fn is_boundary(record: &HeadRec) -> bool { record.ty == "system" && record.subtype == "compact_boundary" && !record.sidechain }

/// The visible branch as record indexes, root first, and whether a compaction cut it.
/// The same walk visible_branch makes on parsed entries, on the shallow records.
fn branch_indices(records: &[HeadRec]) -> (Vec<usize>, bool) {
    let boundary = records.iter().rposition(is_boundary);
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut leaf: Option<usize> = None;
    for (at, record) in records.iter().enumerate() {
        if record.sidechain { continue; }
        if !CONVERSATION_TYPES.contains(&record.ty.as_str()) { continue; }
        let Some(uuid) = &record.uuid else { continue };
        by_id.insert(uuid.clone(), at);
        leaf = Some(at);
    }
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut current = leaf;
    while let Some(at) = current {
        let uuid = records[at].uuid.clone().unwrap_or_default();
        if !seen.insert(uuid) { break; }
        chain.push(at);
        current = records[at].parent.as_ref().and_then(|parent| by_id.get(parent).copied());
    }
    chain.reverse();
    let Some(boundary) = boundary else { return (chain, false) };
    let boundary_uuid = records[boundary].uuid.clone().unwrap_or_default();
    let mut head_ids: HashSet<String> = records[boundary].uuid.iter().cloned().collect();
    for record in &records[boundary + 1..] {
        if record.ty == "user" && record.compact_summary && record.parent.as_deref() == Some(boundary_uuid.as_str())
            && let Some(uuid) = &record.uuid { head_ids.insert(uuid.clone()); }
    }
    let position: HashMap<String, usize> = records.iter().enumerate().filter_map(|(at, record)| record.uuid.as_ref().map(|uuid| (uuid.clone(), at))).collect();
    let chain = chain.into_iter().filter(|at| {
        let record = &records[*at];
        record.uuid.as_ref().is_some_and(|uuid| position.get(uuid).is_some_and(|seen_at| *seen_at > boundary) && !head_ids.contains(uuid))
    }).collect();
    (chain, true)
}

/// One file transcript and its listing metadata in one shallow pass: index every entry
/// cheaply, fully parse only the visible branch lines, fold them as the parsed-entry
/// reader does. A file that says it ran elsewhere is the caller check to make.
pub fn transcript_and_meta_file(file: &Path, fallback_id: &str) -> (Option<ClaudeSession>, Vec<Value>) {
    let mut records: Vec<HeadRec> = Vec::new();
    let mut fold = ClaudeMetaFold::default();
    let _ = crate::jsonl::stream_lines_offset(file, |offset, line| {
        if let Some(mut parts) = line_parts(line) {
            fold_meta_parts(&mut fold, &parts);
            parts.rec.offset = offset;
            parts.rec.at = parts.at;
            records.push(parts.rec);
        }
    });
    let meta = finish_meta(fold, fallback_id);
    let (chain, compacted) = branch_indices(&records);
    let offsets: Vec<u64> = chain.iter().map(|at| records[*at].offset).collect();
    let lines = crate::jsonl::read_lines_at(file, &offsets).unwrap_or_default();
    let mut session_fold = SessionFold::default();
    if compacted { session_fold.compaction(records.iter().rfind(|record| is_boundary(record)).and_then(|record| record.at)); }
    for line in lines.iter().flatten() {
        if let Ok(value @ Value::Object(_)) = serde_json::from_str::<Value>(line.trim()) { session_fold.entry(&value); }
    }
    session_fold.settle();
    (meta, session_fold.items)
}

/// What a file holds from before the compaction its transcript starts at (the one stamped `at`, else the last), with any
/// compaction among it in its place.
pub fn earlier_items_file(file: &Path, at: Option<i64>) -> std::io::Result<Vec<Value>> {
    let mut records: Vec<HeadRec> = Vec::new();
    crate::jsonl::stream_lines_offset(file, |offset, line| {
        if let Some(mut parts) = line_parts(line) {
            parts.rec.offset = offset;
            parts.rec.at = parts.at;
            records.push(parts.rec);
        }
    })?;
    let mut cuts: Vec<usize> = records.iter().enumerate().filter(|(_, record)| is_boundary(record)).map(|(at, _)| at).collect();
    if let Some(stamped) = cuts.iter().rposition(|cut| at.is_some() && records[*cut].at == at) { cuts.truncate(stamped + 1); }
    let mut fold = SessionFold::default();
    let mut before = None;
    for cut in cuts {
        let (chain, compacted) = branch_indices(&records[..cut]);
        if compacted { fold.compaction(before); }
        before = records[cut].at;
        let offsets: Vec<u64> = chain.iter().map(|at| records[*at].offset).collect();
        for line in crate::jsonl::read_lines_at(file, &offsets)?.iter().flatten() {
            if let Ok(value @ Value::Object(_)) = serde_json::from_str::<Value>(line.trim()) { fold.entry(&value); }
        }
    }
    fold.settle();
    Ok(fold.items)
}

pub fn session_items_file(file: &Path) -> std::io::Result<Vec<Value>> {
    Ok(transcript_and_meta_file(file, "").1)
}

/// Every entry of one file; a torn last line while the CLI appends still leaves the rest.
pub fn read_entries(file: &Path) -> Vec<Value> {
    let mut entries = Vec::new();
    let _ = crate::jsonl::stream_lines(file, |line| {
        if let Ok(value @ Value::Object(_)) = serde_json::from_str::<Value>(line) { entries.push(value) }
    });
    entries
}

/// The branch's branches: the active path and each abandoned leaf beside it.
///
/// Claude's tree is `uuid`/`parentUuid`, not Pi's `id`/`parentId`; each leaf becomes the row
/// `session_branches::session_branches` builds, so one client draws both harnesses alike.
pub fn session_branches(entries: &[Value]) -> Vec<Value> {
    let mut tree = Vec::new();
    for entry in entries {
        let Some(uuid) = entry.get("uuid").and_then(Value::as_str) else { continue };
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true) { continue }
        let ty = entry.get("type").and_then(Value::as_str).unwrap_or("");
        if !CONVERSATION_TYPES.contains(&ty) { continue }
        let mut copy = entry.clone();
        copy["id"] = Value::String(uuid.to_string());
        if let Some(parent) = entry.get("parentUuid").cloned() { copy["parentId"] = parent }
        // The shared Pi-family tree reader expects `type: message` and a role/content payload.
        // Claude's attachment is promoted to its queued prompt; its `system` marker is not a message.
        let ty = entry.get("type").and_then(Value::as_str).unwrap_or("");
        copy["type"] = json!("message");
        if ty == "attachment" {
            let Some(prompt) = queued_prompt(entry) else { continue };
            copy["message"] = json!({ "role": "user", "content": prompt });
        }
        tree.push(copy);
    }
    crate::session_branches::session_branches(&tree)
}

/// One fork's new file text: the visible branch through the Nth prompt, entries keeping their own
/// uuids and the new session id. A compacted session's copy starts at its boundary and summary.
pub fn fork_session_text(entries: &[Value], through_turns: u32, new_id: &str) -> Result<String, String> {
    let (branch, _, head) = visible_branch(entries);
    // A later compaction starts a new parent chain. Print mode can append the next prompt to the
    // pre-compaction leaf, which is unreachable from the new head: keep those later visible rows too.
    let chain = if head.is_empty() { branch } else {
        let last_boundary = entries.iter().rposition(|entry| {
            let boundary = head.first().and_then(|head| head.get("uuid")).and_then(Value::as_str);
            boundary.is_some() && boundary == entry.get("uuid").and_then(Value::as_str)
        }).unwrap_or(entries.len());
        // The visible branch reaches most of those rows by itself: each is kept once.
        let kept_ids: HashSet<String> = head.iter().chain(&branch).filter_map(|entry| entry.get("uuid").and_then(Value::as_str).map(str::to_string)).collect();
        let mut appended = branch;
        appended.extend(entries.iter().skip(last_boundary + 1).filter(|entry| !entry.get("uuid").and_then(Value::as_str).is_some_and(|id| kept_ids.contains(id))
            && entry.get("isSidechain").and_then(Value::as_bool) != Some(true)
            && CONVERSATION_TYPES.contains(&entry.get("type").and_then(Value::as_str).unwrap_or(""))).cloned());
        appended
    };
    let mut cut = chain.len();
    let mut prompts = 0;
    for (at, entry) in chain.iter().enumerate() {
        if prompt_text(entry).is_none() { continue }
        prompts += 1;
        if prompts > through_turns { cut = at; break }
    }
    let kept = &chain[..cut];
    if !kept.iter().any(|entry| prompt_text(entry).is_some()) {
        return Err("There is nothing before that turn to fork".to_string());
    }
    let head_last = head.last().and_then(|entry| entry.get("uuid").and_then(Value::as_str)).map(str::to_string);
    let lines = head.iter().chain(kept.iter()).enumerate().map(|(at, entry)| {
        let mut copy = entry.clone();
        if at == head.len() && head_last.is_some()
            && let Some(object) = copy.as_object_mut()
        {
            object.insert("parentUuid".to_string(), json!(head_last));
        }
        copy["sessionId"] = json!(new_id);
        serde_json::to_string(&copy).unwrap_or_default()
    }).collect::<Vec<_>>();
    Ok(format!("{}\n", lines.join("\n")))
}

/// Session totals so far: tokens from each call's own usage (one message spans several entries,
/// so each id counts once at its largest output), cost from the CLI's snapshots, turns on the branch.
pub fn usage_baseline(entries: &[Value]) -> UsageBaseline {
    let mut base = UsageBaseline::default();
    let mut calls: HashMap<String, Value> = HashMap::new();
    for entry in entries {
        if entry.get("type").and_then(Value::as_str) == Some("cost-state") {
            base.cost = entry.get("totalCostUSD").and_then(Value::as_f64).unwrap_or(base.cost);
        }
        if entry.get("type").and_then(Value::as_str) != Some("assistant")
            || entry.get("isSidechain").and_then(Value::as_bool) == Some(true)
        { continue }
        let Some(message) = entry.get("message") else { continue };
        let Some(id) = message.get("id").and_then(Value::as_str) else { continue };
        let Some(usage) = message.get("usage").filter(|usage| usage.is_object()) else { continue };
        if message.get("model").and_then(Value::as_str) == Some("<synthetic>") { continue }
        let output = usage.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
        match calls.get(id) {
            Some(seen) if seen.get("output_tokens").and_then(Value::as_u64).unwrap_or(0) > output => {}
            _ => { calls.insert(id.to_string(), usage.clone()); }
        }
    }
    for usage in calls.values() {
        base.input += usage.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
        base.cached_input += usage.get("cache_read_input_tokens").and_then(Value::as_u64).unwrap_or(0);
        base.cache_write += usage.get("cache_creation_input_tokens").and_then(Value::as_u64).unwrap_or(0);
        base.output += usage.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    }
    base.steps = calls.len() as u64;
    for entry in visible_branch(entries).0 {
        if prompt_text(&entry).is_some() { base.turns += 1 }
    }
    base
}

/// Session totals, as the live chat accumulates them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UsageBaseline {
    pub turns: u64,
    pub steps: u64,
    pub input: u64,
    pub cached_input: u64,
    pub cache_write: u64,
    pub output: u64,
    pub cost: f64,
}

/// One entry's call into `calls`, keyed by the API message id (the file repeats it per block).
pub fn fold_usage_entry(calls: &mut HashMap<String, crate::types::UsageEntry>, entry: &Value) {
    if entry.get("type").and_then(Value::as_str) != Some("assistant") { return }
    let Some(message) = entry.get("message") else { return };
    let Some(id) = message.get("id").and_then(Value::as_str) else { return };
    let Some(usage) = message.get("usage").filter(|usage| usage.is_object()) else { return };
    if message.get("model").and_then(Value::as_str) == Some("<synthetic>") { return }
    let call = crate::types::UsageEntry {
        at: entry.get("timestamp").and_then(timestamp).unwrap_or(0),
        model: message.get("model").and_then(Value::as_str).map(str::to_string),
        input: usage.get("input_tokens").and_then(Value::as_i64).unwrap_or(0),
        cached_input: usage.get("cache_read_input_tokens").and_then(Value::as_i64).unwrap_or(0),
        cache_write: usage.get("cache_creation_input_tokens").and_then(Value::as_i64).unwrap_or(0),
        output: usage.get("output_tokens").and_then(Value::as_i64).unwrap_or(0),
        cost: None,
    };
    if calls.get(id).is_none_or(|seen| call.output >= seen.output) { calls.insert(id.to_string(), call); }
}

/// Every call in the file, on any branch, and its listing metadata; `None` when it holds no prompt. Each line is dropped
/// once it is folded: a report reads several long sessions at a time.
pub fn usage_of_file(file: &Path, native_id: &str) -> Option<(ClaudeSession, Vec<crate::types::UsageEntry>)> {
    let mut calls = HashMap::new();
    let mut meta = ClaudeMetaFold::default();
    crate::jsonl::stream_lines(file, |line| {
        let Ok(entry @ Value::Object(_)) = serde_json::from_str::<Value>(line) else { return };
        fold_meta_entry(&mut meta, &entry);
        fold_usage_entry(&mut calls, &entry);
    }).ok()?;
    Some((finish_meta(meta, native_id)?, calls.into_values().collect()))
}

/// The newest `TodoWrite` list on the branch.
pub fn latest_todos(entries: &[Value]) -> Option<Vec<crate::types::TodoItem>> {
    let mut found = None;
    for entry in visible_branch(entries).0 {
        let Some(blocks) = entry.get("message").and_then(|message| message.get("content")).and_then(Value::as_array) else { continue };
        for block in blocks {
            if block.get("type").and_then(Value::as_str) == Some("tool_use") && block.get("name").and_then(Value::as_str) == Some("TodoWrite") {
                if let Some(list) = block.get("input").and_then(|input| input.get("todos")) {
                    let list = crate::todos::normalize(list);
                    if !list.is_empty() { found = Some(list) }
                }
            }
        }
    }
    found
}

/// The items of already-parsed entries: the visible branch, boundary notice first.
pub fn session_items_of(entries: &[Value]) -> Vec<Value> {
    let (chain, compacted, head) = visible_branch(entries);
    let mut fold = SessionFold::default();
    if compacted { fold.compaction(head.first().and_then(|boundary| boundary.get("timestamp")).and_then(timestamp)); }
    for entry in &chain { fold.entry(entry); }
    fold.settle();
    fold.items
}

/// Pi-style messages use their uuid when they have one. A bare transcript keeps its own message
/// numbering: gaps from tool calls and hidden rows leave no hole in its item ids.
fn session_items_in_order(entries: &[Value]) -> Vec<Value> {
    let mut fold = SessionFold::default();
    for entry in entries { fold.entry(entry); }
    fold.settle();
    fold.items
}

#[derive(Default)]
struct SessionFold {
    items: Vec<Value>,
    tools: HashMap<String, usize>,
    open_message: Option<String>,
    assistant_index: Option<usize>,
    /// The answer being read and when its first entry was written.
    answer: (Option<String>, i64),
    next: u64,
}

impl SessionFold {
    /// A compaction in its place; the first row, when the transcript starts there and what came before is read apart.
    fn compaction(&mut self, at: Option<i64>) {
        let mut row = json!({ "kind": "notice", "id": self.new_id(), "level": "info", "text": crate::history::COMPACTED });
        if let Some(at) = at { row["at"] = json!(at); }
        if self.items.is_empty() { row["earlier"] = json!(true); }
        self.items.push(row);
    }
    fn new_id(&mut self) -> String {
        self.next += 1;
        format!("h{}", self.next)
    }

    fn entry(&mut self, entry: &Value) {
        let at = entry.get("timestamp").and_then(timestamp).unwrap_or(0);
        if let Some(prompt) = queued_prompt(entry) {
            self.open_message = None;
            self.answer = (None, 0);
            self.assistant_index = None;
            let id = self.new_id();
            self.items.push(json_item(id, "user", at, prompt));
            return;
        }
        if let Some(text) = task_notice(entry) {
            // A displayed custom message is a notice row inside the turn it arrived in. Its task's
            // id and state ride along as job details, so the call that started it is told how it ended.
            let id = self.new_id();
            let mut item = json!({ "kind": "notice", "id": id, "title": "Background task", "level": "info", "text": text.0, "at": at });
            // Stored as the turn's opening line, not inside a running one: it woke the agent.
            if entry.get("type").and_then(Value::as_str) == Some("user") {
                self.open_message = None;
                self.answer = (None, 0);
                self.assistant_index = None;
                item["wakes"] = json!(true);
            }
            if let Some(job) = text.1 {
                let mut job_row = json!({ "id": job.0, "status": job.1, "label": job.2 });
                if let Some(title) = job.3 { job_row["title"] = json!(title); }
                item["details"] = json!({ "jobs": [job_row] });
            }
            self.items.push(item);
            return;
        }
        match entry.get("type").and_then(Value::as_str).unwrap_or("") {
            "user" => {
                let Some(content) = entry.get("message").and_then(|message| message.get("content")) else { return };
                if let Some(blocks) = content.as_array() {
                    let results = blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result")).collect::<Vec<_>>();
                    if !results.is_empty() {
                        self.open_message = None;
                        self.answer = (None, 0);
                        self.assistant_index = None;
                        let single = results.len() == 1;
                        for block in results {
                            let Some(call) = block.get("tool_use_id").and_then(Value::as_str) else { continue };
                            // render_html's MCP result carries its page on its last line: the card shows the rest.
                            let content = block.get("content").unwrap_or(&Value::Null);
                            let (output, marked) = crate::render_token::split_render_marker(&text_of(content));
                            // A picture with no words still says something came back.
                            let output = if output.is_empty() && image_count(content) > 0 { format!("[{} image{}]", image_count(content), if image_count(content) == 1 { "" } else { "s" }) } else { output };
                            if let Some(index) = self.tools.get(call).copied()
                                && let Some(item) = self.items.get_mut(index)
                            {
                                let category = item.get("category").and_then(Value::as_str).unwrap_or("").to_string();
                                let is_error = block.get("is_error").and_then(Value::as_bool) == Some(true);
                                let (shown, truncated) = crate::history::bound_text(output.as_str(), 16_000);
                                item["output"] = Value::String(shown);
                                item["truncated"] = Value::Bool(truncated);
                                item["status"] = Value::String(if is_error { "error".to_string() } else { "done".to_string() });
                                item["endedAt"] = json!(at);
                                if let Some(page) = &marked { item["htmlRender"] = page.clone(); }
                                // The entry's structured result (an edit's structuredPatch, a Write's
                                // content) says what the call changed; a single result owns it.
                                let structured = marked.clone().map(|page| json!({ "htmlRender": page }))
                                    .or_else(|| if single { entry.get("toolUseResult").cloned().filter(|result| result.is_object()) } else { None });
                                if let Some(structured) = structured {
                                    let args = serde_json::from_str::<Value>(item.get("args").and_then(Value::as_str).unwrap_or_default()).unwrap_or(Value::Null);
                                    if let Some(jobs) = crate::jobs::jobs_from_call(&item.get("name").and_then(Value::as_str).unwrap_or(""), &args, Some(&structured), &output) {
                                        item["jobs"] = json!(jobs.iter().map(crate::jobs::BackgroundJob::to_json).collect::<Vec<_>>());
                                    }
                                    if matches!(category.as_str(), "edit" | "write")
                                        && let Some(diff) = crate::tool_diff::result_diff(&structured, &output)
                                    {
                                        // The harness's own diff wins over the call arguments'; an
                                        // errored edit draws no count.
                                        item["diff"] = diff.to_json();
                                        if is_error { item["diffStat"] = Value::Null; } else { item["diffStat"] = json!({"added": diff.added, "removed": diff.removed}); }
                                    }
                                }
                            }
                        }
                        return;
                    }
                }
                if let Some(prompt) = classify_user(entry) {
                    self.open_message = None;
                    self.answer = (None, 0);
                    self.assistant_index = None;
                    // The person's pictures ride on the row: a count the card shows and the
                    // references the browser fetches through /api/images/:id, as the TS fold
                    // stamps them in historyToItems.
                    let content = user_content(entry.get("message").and_then(|message| message.get("content")).unwrap_or(&Value::Null));
                    let count = image_count(&content);
                    let images = awui_core::image_store::image_refs(Some(&content));
                    let id = self.new_id();
                    let mut item = json_item(id, "user", at, prompt);
                    if count > 0 { item["imageCount"] = json!(count); }
                    if !images.is_empty() { item["images"] = Value::Array(images); }
                    self.items.push(item);
                } else if let Some(stdout) = user_command_output(entry) {
                    self.open_message = None;
                    self.answer = (None, 0);
                    self.assistant_index = None;
                    let id = self.new_id();
                    self.items.push(json!({ "kind": "assistant", "id": id, "text": format!("```text\n{stdout}\n```"), "thinking": "", "streaming": false, "at": at }));
                }
            }
            "assistant" => {
                let message_id = entry.get("message").and_then(|message| message.get("id")).and_then(Value::as_str).map(str::to_string);
                if message_id.is_none() || message_id != self.answer.0 { self.answer = (message_id.clone(), at); }
                let answered_at = self.answer.1;
                let model = entry.get("message").and_then(|message| message.get("model")).and_then(Value::as_str).filter(|model| !model.is_empty() && *model != "<synthetic>");
                let Some(blocks) = entry.get("message").and_then(|message| message.get("content")).and_then(Value::as_array) else { return };
                for block in blocks {
                    match block.get("type").and_then(Value::as_str).unwrap_or("") {
                        "text" => {
                            let text = block.get("text").and_then(Value::as_str).unwrap_or("");
                            if text.trim().is_empty() { continue; }
                            let index = self.assistant_at(message_id.as_deref(), model, at);
                            let mut joined = match std::mem::take(&mut self.items[index]["text"]) {
                                Value::String(text) => text,
                                _ => String::new(),
                            };
                            if !joined.is_empty() { joined.push('\n'); }
                            joined.push_str(text);
                            self.items[index]["text"] = Value::String(joined);
                        }
                        "thinking" => {
                            let thinking = block.get("thinking").and_then(Value::as_str).unwrap_or("");
                            if thinking.trim().is_empty() { continue; }
                            let index = self.assistant_at(message_id.as_deref(), model, at);
                            let mut joined = match std::mem::take(&mut self.items[index]["thinking"]) {
                                Value::String(text) => text,
                                _ => String::new(),
                            };
                            if !joined.is_empty() { joined.push('\n'); }
                            joined.push_str(thinking);
                            self.items[index]["thinking"] = Value::String(joined);
                        }
                        "tool_use" => {
                            let Some(call_id) = block.get("id").and_then(Value::as_str) else { continue };
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                            let args = block.get("input").cloned().unwrap_or_else(|| serde_json::json!({}));
                            let category = crate::tool_kind::tool_category(name).as_str().to_string();
                            // Claude writes one entry per block; the calls of one answer are all stamped with its first.
                            let mut item = json!({ "kind": "tool", "id": call_id, "at": answered_at });
                            item["name"] = Value::String(name.to_string());
                            item["args"] = Value::String(crate::chats::stringify_args(&args));
                            item["status"] = Value::String("running".to_string());
                            item["truncated"] = Value::Bool(false);
                            item["category"] = Value::String(category.clone());
                            item["summary"] = Value::String(crate::chats::tool_summary(&args, name));
                            item["paths"] = json!(crate::chats::tool_paths(&args));
                            // An edit's call-side old/new text is the diff a result may refine.
                            if matches!(category.as_str(), "edit" | "write")
                                && !crate::chats::tool_paths(&args).is_empty()
                                && let Some(diff) = crate::tool_diff::args_diff(&args)
                            {
                                item["diffStat"] = json!({"added": diff.added, "removed": diff.removed});
                                item["diff"] = diff.to_json();
                            }
                            if let Some(plan) = crate::tool_kind::plan_from_args(name, Some(&args)) { item["plan"] = Value::String(plan); }
                            self.tools.insert(call_id.to_string(), self.items.len());
                            self.items.push(item);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn assistant_at(&mut self, message_id: Option<&str>, model: Option<&str>, at: i64) -> usize {
        if self.open_message.as_deref() == message_id && message_id.is_some()
            && let Some(index) = self.assistant_index
        { return index; }
        let mut item = json_item(self.new_id(), "assistant", at, String::new());
        item["thinking"] = json!("");
        item["streaming"] = json!(false);
        if let Some(model) = model { item["model"] = json!(model); }
        self.items.push(item);
        self.open_message = message_id.map(str::to_string);
        self.assistant_index = Some(self.items.len() - 1);
        self.items.len() - 1
    }

    /// The transcript is settled, so a call that never answered was interrupted: no spinner, and a
    /// note where its output was. A task (a delegated run) still shown running can never report
    /// again; a shell job can (a backgrounded command outlives the settle). Background-task
    /// notices fold onto the call that started them first.
    fn settle(&mut self) {
        let now = now_ms();
        let reports = self.job_reports();
        if !reports.is_empty() {
            for item in self.items.iter_mut() {
                if item.get("kind").and_then(Value::as_str) != Some("tool") { continue }
                let Some(jobs) = item.get_mut("jobs").and_then(Value::as_array_mut) else { continue };
                for row in jobs.iter_mut() {
                    let Some(id) = row.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
                    let Some(report) = reports.iter().find(|report| report.0 == id) else { continue };
                    let finished = row.get("status").and_then(Value::as_str) != Some("running");
                    if finished && report.1 == "running" {
                        // A stale poll never reopens a row that already ended.
                        continue;
                    }
                    row["status"] = json!(report.1);
                    if let Some(title) = &report.2 { row["title"] = json!(title); }
                    if !finished { row["endedAt"] = json!(now); }
                }
            }
        }
        for item in self.items.iter_mut() {
            if item.get("kind").and_then(Value::as_str) != Some("tool") { continue }
            // A task run a call still shows running is over: the transcript is settled.
            if let Some(jobs) = item.get_mut("jobs").and_then(Value::as_array_mut) {
                for row in jobs.iter_mut() {
                    if row.get("kind").and_then(Value::as_str) == Some("task") && row.get("status").and_then(Value::as_str) == Some("running") {
                        row["status"] = json!("stopped");
                        row["endedAt"] = json!(now);
                    }
                }
            }
            if item.get("status").and_then(Value::as_str) != Some("running") { continue }
            item["status"] = json!("done");
            item["unfinished"] = json!(true);
            if item.get("output").and_then(Value::as_str).is_none_or(|text| text.is_empty()) {
                item["output"] = json!(NO_RESULT);
            }
        }
    }

    /// The `<task-notification>` notices this fold kept, as (id, status, title) rows.
    fn job_reports(&self) -> Vec<(String, String, Option<String>)> {
        self.items.iter().filter_map(|item| {
            if item.get("kind").and_then(Value::as_str) != Some("notice") { return None }
            if item.get("title").and_then(Value::as_str) != Some("Background task") { return None }
            let jobs = item.get("details")?.get("jobs")?.as_array()?;
            let row = jobs.first()?;
            Some((row.get("id")?.as_str()?.to_string(), row.get("status")?.as_str()?.to_string(), row.get("title").and_then(Value::as_str).map(str::to_string)))
        }).collect()
    }
}


fn json_item(id: String, kind: &str, at: i64, text: String) -> Value {
    serde_json::json!({ "kind": kind, "id": id, "text": text, "at": if at == 0 { 0 } else { at } })
}

/// A queued attachment's text. Claude records both mid-turn prompts and task notices this way.
fn queued_text(entry: &Value) -> Option<String> {
    if entry.get("type").and_then(Value::as_str) != Some("attachment") { return None }
    let attachment = entry.get("attachment")?;
    if attachment.get("type").and_then(Value::as_str) != Some("queued_command") { return None }
    entry_text(attachment.get("prompt")).filter(|prompt| !prompt.trim().is_empty())
}

fn entry_text(value: Option<&Value>) -> Option<String> { value.and_then(Value::as_str).map(str::to_string) }

const TASK_NOTIFICATION: &str = "<task-notification>";

fn task_notification(text: &str) -> bool { text.trim_start().starts_with(TASK_NOTIFICATION) }

/// The task a `<task-notification>` names and the line shown for it; `None` for any other text.
pub(crate) fn task_notice_line(text: &str) -> Option<(String, String)> {
    task_notification(text).then(|| (tag(text, "task-id").unwrap_or_default(), task_summary(tag(text, "summary").unwrap_or_default())))
}

pub(crate) fn task_summary(summary: String) -> String {
    if summary.trim().is_empty() { "A background task finished".to_string() } else { summary }
}

/// A task completion is a notice, never the person's prompt: queued into a running turn, or stored as
/// a user entry when it woke an idle one. Its summary is the row's text, and its task's id and state
/// ride along as the job details a call's row folds.
fn task_notice(entry: &Value) -> Option<(String, Option<(String, String, String, Option<String>)>)> {
    let text = queued_text(entry).or_else(|| {
        (entry.get("type").and_then(Value::as_str) == Some("user")).then(|| entry.get("message")?.get("content").map(text_of)).flatten()
    })?;
    let (_, summary) = task_notice_line(&text)?;
    let job = claude_task_job(&text).map(|(id, status, title)| (id.clone(), status, id, title));
    Some((summary, job))
}

/// A `<task-notification>`'s task as a background job row: its id, its state in our words, and its
/// summary as the title. None when the notification names no task.
fn claude_task_job(text: &str) -> Option<(String, String, Option<String>)> {
    let id = tag(text, "task-id")?;
    if id.is_empty() { return None }
    let state = tag(text, "status").unwrap_or_default();
    Some((id, crate::jobs::status_of(&state).to_string(), tag(text, "summary").filter(|title| !title.is_empty())))
}

/// A queued mid-turn prompt, but never a task completion.
fn queued_prompt(entry: &Value) -> Option<String> {
    queued_text(entry).filter(|text| !task_notification(text))
}

/// The CLI's stdout for a slash command is an assistant message, not the person's prompt.
pub(crate) fn user_command_output(entry: &Value) -> Option<String> {
    if entry.get("isMeta").and_then(Value::as_bool) == Some(true)
        || entry.get("isVisibleInTranscriptOnly").and_then(Value::as_bool) == Some(true)
        || entry.get("isCompactSummary").and_then(Value::as_bool) == Some(true)
    { return None }
    let text = text_of(entry.get("message")?.get("content")?);
    if !text.trim_start().starts_with(COMMAND_OUTPUT) { return None; }
    // What /compact prints is "Compacted" and its hooks' own command lines.
    tag(text.trim(), "local-command-stdout").map(|text| text.trim().to_string()).filter(|text| !text.is_empty() && !compaction_printed(text))
}

fn compaction_printed(text: &str) -> bool {
    text.strip_prefix("Compacted").is_some_and(|rest| !rest.starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_'))
}

/// A prompt the running CLI echoed, as the transcript shows it; `None` when what it echoed is its own bookkeeping.
/// `said` is the words as they were sent: only a command, stored as tags, reads differently.
pub(crate) fn echoed_prompt(frame: &Value, said: &str) -> Option<String> {
    let shown = classify_user(frame)?;
    Some(if typed_command(said.trim()).is_some() { shown } else { said.to_string() })
}

/// A prompt's own text, typed, a slash command, or injected mid-turn; `None` when the entry is not a prompt.
pub fn prompt_text(entry: &Value) -> Option<String> {
    if let Some(prompt) = queued_prompt(entry) { return Some(prompt) }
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
    let has_image = content.as_array().is_some_and(|blocks| blocks.iter().any(|block| block.get("type").and_then(Value::as_str) == Some("image")));
    classify_tail(&text_of(content), false, has_image)
}
/// An image block in the Pi-family shape: Claude keeps the bytes in `source`
/// (`{type: "base64", media_type, data}`), the shared readers want them on the block.
fn pi_image(block: &Value) -> Value {
    let source = block.get("source").cloned().unwrap_or_else(|| json!({}));
    match (
        source.get("type").and_then(Value::as_str),
        source.get("data").and_then(Value::as_str),
        source.get("media_type").and_then(Value::as_str),
    ) {
        (Some("base64"), Some(data), Some(media_type)) => {
            json!({ "type": "image", "data": data, "mimeType": media_type })
        }
        _ => json!({ "type": "image" }),
    }
}

/// User content in the Pi-family shape: its text and image blocks, the rest dropped.
fn user_content(content: &Value) -> Value {
    let Some(blocks) = content.as_array() else { return content.clone() };
    Value::Array(
        blocks
            .iter()
            .filter_map(|block| match block.get("type").and_then(Value::as_str) {
                Some("text") => Some(json!({ "type": "text", "text": block.get("text").and_then(Value::as_str).unwrap_or_default() })),
                Some("image") => Some(pi_image(block)),
                _ => None,
            })
            .collect(),
    )
}

/// How many pictures a projected content holds.
fn image_count(content: &Value) -> usize {
    content
        .as_array()
        .map_or(0, |blocks| blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("image")).count())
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
            .join("\n"),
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
pub(crate) fn rfc3339_ms(text: &str) -> Option<i64> {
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

/// The timestamp value of one entry, as milliseconds (a CLI RFC 3339 string or a number).
pub fn timestamp_ms(value: &Value) -> Option<i64> { timestamp(value) }

/// A file's listing metadata from parsed entries, `None` when it holds no prompt.
pub fn entries_meta(entries: &[Value], fallback_id: &str) -> Option<ClaudeSession> {
    let mut fold = ClaudeMetaFold::default();
    for entry in entries { fold_meta_entry(&mut fold, entry) }
    finish_meta(fold, fallback_id)
}

/// The prompt count of the path that ends at `leaf_id`, `0` when the leaf is not in this file.
pub fn branch_turns(entries: &[Value], leaf_id: &str) -> u32 {
    let Some(leaf) = entries.iter().rposition(|entry| entry.get("uuid").and_then(Value::as_str) == Some(leaf_id)) else { return 0 };
    let by_id: HashMap<String, &Value> = entries.iter().filter_map(|entry| Some((entry.get("uuid")?.as_str()?.to_string(), entry))).collect();
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut current = entries.get(leaf);
    while let Some(entry) = current {
        let uuid = entry.get("uuid").and_then(Value::as_str).unwrap_or("").to_string();
        if !seen.insert(uuid.clone()) { break }
        chain.push(entry.clone());
        current = entry.get("parentUuid").and_then(Value::as_str).and_then(|parent| by_id.get(parent).copied());
    }
    chain.iter().filter(|entry| prompt_text(entry).is_some()).count() as u32
}

/// A fork's file text through one abandoned leaf: the whole path to it, its own prompts kept.
pub struct BranchFork {
    pub id: String,
    pub body: String,
}

pub fn fork_branch_text(entries: &[Value], leaf_id: &str, new_id: &str) -> Result<BranchFork, String> {
    let by_id: HashMap<String, &Value> = entries.iter().filter_map(|entry| Some((entry.get("uuid")?.as_str()?.to_string(), entry))).collect();
    let Some(mut current) = by_id.get(leaf_id).copied() else { return Err("That branch is not in the session".to_string()) };
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    while let Some(entry) = Some(current) {
        let uuid = entry.get("uuid").and_then(Value::as_str).unwrap_or("").to_string();
        if !seen.insert(uuid.clone()) { break }
        chain.push(entry.clone());
        current = match entry.get("parentUuid").and_then(Value::as_str).and_then(|parent| by_id.get(parent).copied()) {
            Some(entry) => entry,
            None => break,
        };
    }
    chain.reverse();
    if !chain.iter().any(|entry| prompt_text(entry).is_some()) { return Err("There is nothing before that turn to fork".to_string()) }
    let lines = chain.iter().map(|entry| {
        let mut copy = entry.clone();
        copy["sessionId"] = json!(new_id);
        serde_json::to_string(&copy).unwrap_or_default()
    }).collect::<Vec<_>>();
    Ok(BranchFork { id: new_id.to_string(), body: format!("{}\n", lines.join("\n")) })
}

/// One line, whitespace collapsed: a title never wraps in a sidebar row.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines(entries: &[&str]) -> String { entries.join("\n") }

    /// The reference's `entry()` helper: each entry chained to the last, unless `chain` is false.
    /// A chain of entries: each hangs off the last, with its own uuid and timestamp.
    struct Chain { n: u32, uuid: u64, parent: Option<String>, entries: Vec<Value> }
    impl Chain {
        fn new() -> Self { Chain { n: 0, uuid: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) * 1000, parent: None, entries: Vec::new() } }
        fn at(&self, s: i64) -> String {
            let day = 1 + s / 86_400;
            let rest = s % 86_400;
            format!("2026-10-{day:02}T{:02}:{:02}:{:02}.000Z", rest / 3600, (rest % 3600) / 60, rest % 60)
        }
        fn entry(&mut self, mut fields: serde_json::Map<String, Value>, chain: bool) -> Value {
            if !chain {
                fields.insert("sessionId".to_string(), json!("s1"));
                return Value::Object(fields);
            }
            self.n += 1;
            self.uuid += 1;
            let uuid = format!("u{}", self.uuid);
            fields.insert("uuid".to_string(), json!(uuid));
            fields.insert("parentUuid".to_string(), self.parent.clone().map(Value::String).unwrap_or(Value::Null));
            fields.insert("sessionId".to_string(), json!("s1"));
            fields.insert("cwd".to_string(), json!("/work/proj"));
            fields.insert("isSidechain".to_string(), json!(false));
            fields.insert("timestamp".to_string(), json!(self.at(self.n as i64)));
            self.parent = Some(uuid);
            let entry = Value::Object(fields);
            self.entries.push(entry.clone());
            entry
        }
        fn user(&mut self, content: Value, extra: Value) -> Value {
            let mut fields = object(json!({"type": "user", "message": {"role": "user", "content": content}}));
            merge(&mut fields, &extra);
            self.entry(fields, true)
        }
        fn assistant(&mut self, id: &str, block: Value) -> Value {
            let usage = json!({"input_tokens": 5, "cache_read_input_tokens": 50, "cache_creation_input_tokens": 7, "output_tokens": 9});
            self.entry(object(json!({"type": "assistant", "message": {"id": id, "model": "claude-opus-5-5", "role": "assistant", "content": [block], "usage": usage}})), true)
        }
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    fn object(value: Value) -> serde_json::Map<String, Value> { value.as_object().cloned().unwrap_or_default() }
    fn merge(fields: &mut serde_json::Map<String, Value>, extra: &Value) {
        if let Some(extra) = extra.as_object() { for (key, value) in extra { fields.insert(key.clone(), value.clone()); } }
    }
    fn unchain(entry: Value) -> Value { let mut map = object(entry); map.insert("sessionId".to_string(), json!("s1")); Value::Object(map) }

    fn session() -> Vec<Value> {
        let mut c = Chain::new();
        let mut out = vec![
            unchain(c.entry(object(json!({"type": "queue-operation", "operation": "enqueue", "content": "hello"})), false)),
            c.user(json!("hello"), json!({})),
            unchain(c.entry(object(json!({"type": "attachment", "attachment": {"type": "skill_listing"}})), true)),
            c.user(json!("<system-reminder>be nice</system-reminder>"), json!({"isMeta": true})),
            c.assistant("m1", json!({"type": "thinking", "thinking": "let me look"})),
            c.assistant("m1", json!({"type": "tool_use", "id": "t1", "name": "Read", "input": {"file_path": "README.md"}})),
            c.user(json!([{"type": "tool_result", "tool_use_id": "t1", "content": "readme text", "is_error": false}]), json!({})),
            unchain(c.entry(object(json!({"type": "attachment", "attachment": {"type": "queued_command", "prompt": "also check the tests", "source_uuid": "q1"}})), true)),
            c.entry(object(json!({"type": "assistant", "message": {"id": "m2", "model": "claude-opus-5-5", "role": "assistant", "content": [{"type": "text", "text": "Done."}], "usage": {"input_tokens": 6, "cache_read_input_tokens": 60, "cache_creation_input_tokens": 0, "output_tokens": 3}}})), true),
        ];
        // A subagent's entry (sidechain, off the main chain) and the interrupted marker never show.
        out.push(json!({"type": "user", "uuid": "side1", "parentUuid": c.parent, "sessionId": "s1", "isSidechain": true, "message": {"role": "user", "content": "subagent prompt"}}));
        out.push(c.user(json!("<command-name>/review</command-name>\n<command-message>review</command-message>\n<command-args>auth module</command-args>"), json!({})));
        out.push(c.user(json!("<local-command-stdout>Reviewed 3 files</local-command-stdout>"), json!({})));
        out.push(c.user(json!([{"type": "text", "text": "[Request interrupted by user]"}]), json!({})));
        out.push(json!({"type": "ai-title", "aiTitle": "Reading the readme", "sessionId": "s1"}));
        out.push(json!({"type": "custom-title", "customTitle": "My title", "sessionId": "s1"}));
        out.push(json!({"type": "cost-state", "totalCostUSD": 0.42, "modelUsage": {}, "sessionId": "s1"}));
        out
    }

    fn items_of(entries: &[Value]) -> Vec<Value> { session_items_of(entries) }

    #[test]
    fn project_folders_are_named_the_way_claude_code_names_them() {
        assert_eq!(project_dir_name("/home/me/.config/my_app"), "-home-me--config-my-app");
    }

    #[test]
    fn the_active_branch_reads_as_a_transcript_with_one_thought_per_message() {
        let items = items_of(&session());
        let rows: Vec<(String, String)> = items.iter().map(|item| {
            let kind = item.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
            let text = match kind.as_str() {
                "user" => item.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
                "assistant" => item.get("text").and_then(Value::as_str).filter(|t| !t.is_empty())
                    .or_else(|| item.get("thinking").and_then(Value::as_str)).unwrap_or("").to_string(),
                "tool" => item.get("output").and_then(Value::as_str).unwrap_or("").to_string(),
                _ => kind.clone(),
            };
            (kind, text)
        }).collect();
        assert_eq!(rows, vec![
            ("user".to_string(), "hello".to_string()),
            ("assistant".to_string(), "let me look".to_string()),
            ("tool".to_string(), "readme text".to_string()),
            ("user".to_string(), "also check the tests".to_string()),
            ("assistant".to_string(), "Done.".to_string()),
            ("user".to_string(), "/review auth module".to_string()),
            ("assistant".to_string(), "```text\nReviewed 3 files\n```".to_string()),
        ], "items were {items:?}");
    }

    #[test]
    fn a_user_prompt_with_pictures_counts_them_and_keeps_only_their_references() {
        let mut c = Chain::new();
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let entries = vec![
            c.user(json!("look"), json!({})),
            c.user(
                json!([
                    {"type": "text", "text": "and this one"},
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png}},
                    {"type": "image", "source": {"type": "base64", "media_type": "image/svg+xml", "data": png}},
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "not base64!"}},
                ]),
                json!({}),
            ),
        ];
        let items = items_of(&entries);
        let with = items.iter().find(|item| item.get("text").and_then(Value::as_str) == Some("and this one")).expect("the picture prompt");
        assert_eq!(with.get("kind").and_then(Value::as_str), Some("user"));
        assert_eq!(with.get("imageCount").and_then(Value::as_u64), Some(3), "every picture block counts, even an unreadable one");
        let refs = with.get("images").and_then(Value::as_array).expect("references");
        assert_eq!(refs.len(), 1, "only the readable picture is kept");
        let id = refs[0]["id"].as_str().expect("an id");
        assert_eq!(id.len(), 32, "the id is the shared store's hash, not a second scheme");
        assert_eq!(refs[0]["mimeType"], "image/png");
        let stored = awui_core::image_store::stored_image(id).expect("the bytes the id names");
        assert_eq!(stored.mime_type, "image/png");
        assert!(stored.bytes.starts_with(&[0x89, b'P', b'N', b'G']), "the bytes survive whole, never a leak into the row");
        assert!(with.get("data").is_none(), "no base64 rides on the item");
        // A text-only prompt carries neither field, as the TS fold stamps them truthy-only.
        let plain = items.first().expect("a row");
        assert!(plain.get("imageCount").is_none());
        assert!(plain.get("images").is_none());
    }
    #[test]
    fn a_background_task_notification_is_a_notice_not_a_prompt_or_a_turn() {
        let mut entries = session();
        let notification = "<task-notification>\n<task-id>b8</task-id>\n<status>completed</status>\n<summary>Background command \"Build\" completed (exit code 0)</summary>\n</task-notification>";
        let last = entries.iter().rev().find_map(|entry| entry.get("uuid").cloned()).unwrap_or(Value::Null);
        entries.push(json!({"type": "attachment", "uuid": "notify1", "parentUuid": last, "sessionId": "s1", "cwd": "/work/proj", "isSidechain": false, "attachment": {"type": "queued_command", "prompt": notification}}));
        let items = items_of(&entries);
        let last = items.last().expect("a row");
        assert_eq!(last.get("kind").and_then(Value::as_str), Some("notice"));
        assert_eq!(last.get("level").and_then(Value::as_str), Some("info"));
        assert_eq!(last.get("title").and_then(Value::as_str), Some("Background task"));
        assert_eq!(last.get("text").and_then(Value::as_str), Some("Background command \"Build\" completed (exit code 0)"));
        assert!(!items.iter().any(|item| item.get("kind").and_then(Value::as_str) == Some("user")
            && item.get("text").and_then(Value::as_str).is_some_and(|t| t.contains("task-notification"))));
        // The same prompts and turns as without it: titles, forks and usage count only what was sent.
        assert_eq!(session_meta_of(&entries).unwrap().prompts, 3);
        assert_eq!(usage_baseline(&entries).turns, 3);
    }

    #[test]
    fn a_task_notification_carries_its_job_and_the_call_that_started_it_shows_how_it_ended() {
        let mut c = Chain::new();
        c.assistant("m1", json!({"type": "tool_use", "id": "bg1", "name": "Bash", "input": {"command": "npm test", "run_in_background": true}}));
        let notification = "<task-notification>\n<task-id>b8</task-id>\n<status>failed</status>\n<summary>Background command \"Launch\" failed with exit code 144</summary>\n</task-notification>";
        // The CLI's own record of a backgrounded command names its task.
        c.user(json!([{"type": "tool_result", "tool_use_id": "bg1", "content": "started in background", "is_error": false}]), json!({"toolUseResult": {"backgroundTaskId": "b8"}}));
        let last = c.entries.iter().rev().find_map(|entry| entry.get("uuid").cloned()).unwrap_or(Value::Null);
        let mut entries = c.entries;
        entries.push(json!({"type": "assistant", "uuid": "a2", "parentUuid": last, "sessionId": "s1", "cwd": "/work/proj", "isSidechain": false, "message": {"role": "assistant", "content": []}}));
        entries.push(json!({"type": "attachment", "uuid": "notify1", "parentUuid": "a2", "sessionId": "s1", "cwd": "/work/proj", "isSidechain": false, "attachment": {"type": "queued_command", "prompt": notification}}));
        let items = items_of(&entries);
        // The notice carries its task as job details.
        let notice = items.iter().find(|item| item.get("kind").and_then(Value::as_str) == Some("notice")).expect("a notice");
        assert_eq!(notice.get("title").and_then(Value::as_str), Some("Background task"));
        let jobs = notice.get("details").and_then(|details| details.get("jobs")).and_then(Value::as_array).expect("job details");
        assert_eq!(jobs[0].get("id").and_then(Value::as_str), Some("b8"));
        assert_eq!(jobs[0].get("status").and_then(Value::as_str), Some("failed"));
        assert_eq!(jobs[0].get("label").and_then(Value::as_str), Some("b8"));
        assert_eq!(jobs[0].get("title").and_then(Value::as_str), Some("Background command \"Launch\" failed with exit code 144"));
        // The call that started a backgrounded command folds the report in.
        let tool = items.iter().find(|item| item.get("id").and_then(Value::as_str) == Some("bg1")).expect("the call");
        let jobs = tool.get("jobs").and_then(Value::as_array).expect("the call's jobs");
        assert_eq!(jobs[0].get("id").and_then(Value::as_str), Some("b8"));
        assert_eq!(jobs[0].get("status").and_then(Value::as_str), Some("failed"), "the report wins");
    }

    #[test]
    fn a_call_that_never_answered_reads_as_interrupted_not_stuck_running() {
        let mut c = Chain::new();
        c.assistant("m1", json!({"type": "tool_use", "id": "t9", "name": "Read", "input": {"file_path": "README.md"}}));
        // The transcript ends with the call still open: it was interrupted.
        let items = items_of(&c.entries);
        let tool = items.iter().find(|item| item.get("id").and_then(Value::as_str) == Some("t9")).expect("the call");
        assert_eq!(tool.get("status").and_then(Value::as_str), Some("done"));
        assert_eq!(tool.get("unfinished").and_then(Value::as_bool), Some(true));
        assert_eq!(tool.get("output").and_then(Value::as_str), Some("No result: the run ended before this call answered."));
    }

    #[test]
    fn a_tool_row_carries_its_summary_paths_and_bounds() {
        let mut c = Chain::new();
        c.assistant("m1", json!({"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "npm test"}}));
        c.user(json!([{"type": "tool_result", "tool_use_id": "t1", "content": "3 passing", "is_error": false}]), json!({}));
        let items = items_of(&c.entries);
        let tool = items.iter().find(|item| item.get("id").and_then(Value::as_str) == Some("t1")).expect("the call");
        assert_eq!(tool.get("summary").and_then(Value::as_str), Some("npm test"));
        assert_eq!(tool.get("paths").and_then(Value::as_array).map(|paths| paths.len()), Some(0), "a command names no file");
        assert_eq!(tool.get("truncated").and_then(Value::as_bool), Some(false));
        assert!(tool.get("endedAt").and_then(Value::as_i64).is_some(), "the result stamps when it ended");
    }

    #[test]
    fn a_stored_row_says_what_a_live_one_does() {
        let mut c = Chain::new();
        c.user(json!("<command-name>/model</command-name><command-args></command-args>"), json!({}));
        c.assistant("m1", json!({"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "yes"}}));
        c.user(json!([{"type": "tool_result", "tool_use_id": "t1", "content": "y".repeat(40_000)}]), json!({}));
        c.assistant("m2", json!({"type": "tool_use", "id": "t2", "name": "Read", "input": {"file_path": "a.png"}}));
        c.user(json!([{"type": "tool_result", "tool_use_id": "t2", "content": [{"type": "image", "source": {}}]}]), json!({}));
        c.assistant("m3", json!({"type": "text", "text": "done"}));
        let last = c.entries.len() - 1;
        c.entries[last]["message"]["model"] = json!("claude-haiku-5-5");
        let items = items_of(&c.entries);
        assert_eq!(items[0]["text"], "/model");
        let call = |id: &str| items.iter().find(|item| item["id"] == id).expect("the call");
        assert_eq!(call("t1")["truncated"], true);
        assert!(call("t1")["output"].as_str().is_some_and(|text| text.len() < 16_100));
        assert_eq!(call("t2")["output"], "[1 image]");
        let answer = items.last().expect("the answer");
        assert_eq!((&answer["model"], &answer["streaming"], &answer["thinking"]), (&json!("claude-haiku-5-5"), &json!(false), &json!("")));
    }

    #[test]
    fn an_errored_tool_result_reads_as_an_error() {
        let mut c = Chain::new();
        c.assistant("m1", json!({"type": "tool_use", "id": "t1", "name": "Edit", "input": {"file_path": "a.ts", "oldText": "a", "newText": "b"}}));
        c.user(json!([{"type": "tool_result", "tool_use_id": "t1", "content": "no match", "is_error": true}]), json!({"toolUseResult": {"type": "update", "structuredPatch": [{"oldStart": 1, "newStart": 1, "lines": [" a", "-b"]}]}}));
        let items = items_of(&c.entries);
        let tool = items.iter().find(|item| item.get("id").and_then(Value::as_str) == Some("t1")).expect("the call");
        assert_eq!(tool.get("status").and_then(Value::as_str), Some("error"));
    }

    #[test]
    fn an_edit_result_diff_follows_the_entry_s_structured_patch() {
        let mut c = Chain::new();
        c.assistant("m1", json!({"type": "tool_use", "id": "t1", "name": "Edit", "input": {"file_path": "a.ts", "oldText": "old", "newText": "new"}}));
        c.user(json!([{"type": "tool_result", "tool_use_id": "t1", "content": "applied", "is_error": false}]), json!({"toolUseResult": {"type": "update", "structuredPatch": [{"oldStart": 5, "newStart": 5, "lines": [" ctx", "-gone", "+here"]}]}}));
        let items = items_of(&c.entries);
        let tool = items.iter().find(|item| item.get("id").and_then(Value::as_str) == Some("t1")).expect("the call");
        let diff = tool.get("diff").expect("the harness's own diff wins");
        assert_eq!(diff["added"], 1);
        assert_eq!(diff["removed"], 1);
        assert_eq!(tool.get("diffStat").and_then(|stat| stat.get("added")).and_then(Value::as_u64), Some(1));
    }

    #[test]
    fn a_write_result_diff_reads_the_content_whole() {
        let mut c = Chain::new();
        c.assistant("m1", json!({"type": "tool_use", "id": "t1", "name": "Write", "input": {"file_path": "notes.md", "content": "one\ntwo"}}));
        c.user(json!([{"type": "tool_result", "tool_use_id": "t1", "content": "created", "is_error": false}]), json!({"toolUseResult": {"type": "create", "content": "one\ntwo", "structuredPatch": []}}));
        let items = items_of(&c.entries);
        let tool = items.iter().find(|item| item.get("id").and_then(Value::as_str) == Some("t1")).expect("the call");
        let diff = tool.get("diff").expect("a create's content is the diff");
        assert_eq!(diff["added"], 2);
        assert_eq!(diff["removed"], 0);
    }

    #[test]
    fn a_title_comes_from_the_custom_title_then_claudes_then_the_first_prompt() {
        let entries = session();
        let meta = session_meta_of(&entries);
        let meta = meta.expect("a session with prompts");
        assert_eq!(meta.id, "s1");
        assert_eq!(meta.cwd.as_deref(), Some("/work/proj"));
        assert_eq!(meta.title, "My title");
        assert_eq!(meta.prompts, 3);
        let untitled: Vec<Value> = entries.into_iter().filter(|e| e.get("type").and_then(Value::as_str) != Some("custom-title") && e.get("type").and_then(Value::as_str) != Some("ai-title")).collect();
        assert_eq!(session_meta_of(&untitled).unwrap().title, "hello");
        assert!(session_meta_of(&[json!({"type": "attachment", "attachment": {}})]).is_none());
    }

    #[test]
    fn usage_totals_each_model_call_and_takes_cost_from_the_cli_snapshot() {
        let baseline = usage_baseline(&session());
        assert_eq!(baseline.turns, 3);
        assert_eq!(baseline.steps, 2);
        assert_eq!(baseline.input, 11);
        assert_eq!(baseline.cached_input, 110);
        assert_eq!(baseline.cache_write, 7);
        assert_eq!(baseline.output, 12);
        assert_eq!(baseline.cost, 0.42);
    }

    #[test]
    fn a_fork_keeps_the_nth_turn_and_nothing_past_it() {
        let text = fork_session_text(&session(), 1, "s2").unwrap();
        let entries: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert!(entries.iter().all(|entry| entry.get("sessionId").and_then(Value::as_str) == Some("s2")));
        let items = items_of(&entries);
        assert_eq!(items.iter().map(|item| item.get("kind").and_then(Value::as_str).unwrap_or("")).collect::<Vec<_>>(), vec!["user", "assistant", "tool"]);
        assert!(fork_session_text(&[], 1, "s3").unwrap_err().contains("nothing"));
    }

    #[test]
    fn a_compacted_session_starts_at_the_compaction() {
        let mut c = Chain::new();
        let before = vec![c.user(json!("old prompt"), json!({})), c.assistant("m0", json!({"type": "text", "text": "old answer"}))];
        let mut d = Chain::new();
        let after = vec![
            d.entry(object(json!({"type": "system", "subtype": "compact_boundary"})), true),
            d.user(json!("summary text"), json!({"isCompactSummary": true})),
            d.user(json!("new prompt"), json!({})),
        ];
        let mut entries = before;
        entries.extend(after);
        let items = items_of(&entries);
        let kinds: Vec<&str> = items.iter().map(|item| {
            match item.get("kind").and_then(Value::as_str) {
                Some("notice") => "notice",
                Some("user") => item.get("text").and_then(Value::as_str).unwrap_or(""),
                other => other.unwrap_or(""),
            }
        }).collect();
        assert_eq!(kinds, vec!["notice", "new prompt"]);
    }

    #[test]
    fn the_cut_is_the_last_compaction_even_when_print_mode_appends_to_the_old_leaf() {
        let mut c = Chain::new();
        let old = vec![c.user(json!("old prompt"), json!({})), c.assistant("m0", json!({"type": "text", "text": "old answer"}))];
        let old_leaf = c.parent.clone();
        let mut b = Chain::new();
        let boundary = b.entry(object(json!({"type": "system", "subtype": "compact_boundary"})), true);
        let summary = b.user(json!("summary text"), json!({"isCompactSummary": true}));
        // Print mode: the next entries hang off the pre-compaction leaf.
        let mut d = Chain::new();
        d.parent = old_leaf;
        let after = vec![
            d.user(json!("<command-name>/compact</command-name>"), json!({})),
            d.user(json!("<local-command-stdout>Compacted PostCompact [./hook.sh] completed successfully</local-command-stdout>"), json!({})),
            d.user(json!("new prompt"), json!({})),
            d.assistant("m1", json!({"type": "text", "text": "new answer"})),
        ];
        let mut entries = old;
        entries.push(boundary.clone());
        entries.push(summary.clone());
        entries.extend(after.clone());
        let items = items_of(&entries);
        let texts: Vec<String> = items.iter().map(|item| match item.get("kind").and_then(Value::as_str) {
            Some("notice") => "notice".to_string(),
            Some("user") | Some("assistant") => item.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            other => other.unwrap_or("").to_string(),
        }).collect();
        assert_eq!(texts, vec!["notice", "new prompt", "new answer"]);
        // A fork keeps the boundary and summary, re-linked into one chain, so the copy has the same context.
        let fork: Vec<Value> = fork_session_text(&entries, 1, "s9").unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let uuids: Vec<&str> = fork.iter().filter_map(|entry| entry.get("uuid").and_then(Value::as_str)).collect();
        let expected = vec![
            boundary.get("uuid").and_then(Value::as_str).unwrap(),
            summary.get("uuid").and_then(Value::as_str).unwrap(),
            after[0].get("uuid").and_then(Value::as_str).unwrap(),
            after[1].get("uuid").and_then(Value::as_str).unwrap(),
            after[2].get("uuid").and_then(Value::as_str).unwrap(),
            after[3].get("uuid").and_then(Value::as_str).unwrap(),
        ];
        assert_eq!(uuids, expected);
        assert_eq!(fork[2].get("parentUuid").and_then(Value::as_str), summary.get("uuid").and_then(Value::as_str));
        assert_eq!(items_of(&fork).iter().map(|i| i.get("kind").and_then(Value::as_str).unwrap_or("")).collect::<Vec<_>>(), vec!["notice", "user", "assistant"]);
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
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#,
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"meta"}}"#,
            r#"{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"summary"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout>Compacted </local-command-stdout>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<command-name>/compact</command-name>\n            <command-message>compact</command-message>\n            <command-args></command-args>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"[Request interrupted by user for tool use]"}}"#,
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
        // One that only quotes such a tag is the person's own words.
        let quoting = r#"{"type":"user","message":{"role":"user","content":"why is <command-name>/compact</command-name> shown?"}}"#;
        assert_eq!(session_meta(quoting, "f").unwrap().title, "why is <command-name>/compact</command-name> shown?");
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
            r#"{"type":"user","uuid":"u1","timestamp":"2026-12-06T10:00:00.000Z","message":{"role":"user","content":"fix the tests"}}"#,
            r#"{"type":"assistant","uuid":"u2","parentUuid":"u1","timestamp":"2026-12-06T10:00:01.000Z","message":{"id":"m1","content":[{"type":"thinking","thinking":"look first"}]}}"#,
            r#"{"type":"assistant","uuid":"u3","parentUuid":"u2","timestamp":"2026-12-06T10:00:02.000Z","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"a.test.ts"}}]}}"#,
            r#"{"type":"user","uuid":"u4","parentUuid":"u3","timestamp":"2026-12-06T10:00:03.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"3 tests"}]}}"#,
            r#"{"type":"assistant","uuid":"u5","parentUuid":"u4","timestamp":"2026-12-06T10:00:04.000Z","message":{"id":"m1","content":[{"type":"text","text":"One is"}]}}"#,
            r#"{"type":"assistant","uuid":"u6","parentUuid":"u5","timestamp":"2026-12-06T10:00:05.000Z","message":{"id":"m1","content":[{"type":"text","text":"failing."}]}}"#,
        ]);
        let items = session_items(&file);
        let path = std::env::temp_dir().join(format!("awui-claude-history-{}.jsonl", rand::random::<u64>()));
        std::fs::write(&path, format!("{file}\n{{\"type\":\"torn\"")).unwrap();
        assert_eq!(session_items_file(&path).unwrap(), items);
        let _ = std::fs::remove_file(path);
        let kinds: Vec<&str> = items.iter().filter_map(|item| item.get("kind").and_then(|k| k.as_str())).collect();
        assert_eq!(kinds, vec!["user", "assistant", "tool", "assistant"], "items were {items:?}");
        assert_eq!(items[0].get("text").and_then(|t| t.as_str()), Some("fix the tests"));
        // What it said after the result is a row of its own, under the call.
        assert_eq!(items[3].get("text").and_then(|t| t.as_str()), Some("One is\nfailing."));
        assert_eq!(items[1].get("thinking").and_then(|t| t.as_str()), Some("look first"));
        assert_eq!(items[2].get("name").and_then(|n| n.as_str()), Some("Read"));
        assert_eq!(items[2].get("output").and_then(|o| o.as_str()), Some("3 tests"));
        assert_eq!(items[2].get("status").and_then(|s| s.as_str()), Some("done"));
        assert_eq!(items[0].get("id").and_then(|i| i.as_str()), Some("h1"));
        assert_eq!(items[2].get("id").and_then(|i| i.as_str()), Some("t1"));
    }

    #[test]
    fn a_subagents_turn_and_the_clis_own_markers_stay_out_of_the_transcript() {
        let file = lines(&[
            r#"{"type":"user","uuid":"u1","message":{"role":"user","content":"mine"}}"#,
            r#"{"type":"user","uuid":"s1","parentUuid":"u1","isSidechain":true,"message":{"role":"user","content":"a subagent's"}}"#,
            r#"{"type":"assistant","uuid":"s2","parentUuid":"s1","isSidechain":true,"message":{"id":"m2","content":[{"type":"text","text":"subagent answer"}]}}"#,
            r#"{"type":"user","uuid":"u2","parentUuid":"u1","isMeta":true,"message":{"role":"user","content":"meta"}}"#,
            r#"{"type":"user","uuid":"u3","parentUuid":"u2","message":{"role":"user","content":"[Request interrupted by user]"}}"#,
        ]);
        let items = session_items(&file);
        assert_eq!(items.len(), 1, "items were {items:?}");
        assert_eq!(items[0].get("text").and_then(|t| t.as_str()), Some("mine"));
    }

    #[test]
    fn branches_list_the_abandoned_leaf_beside_the_active_one() {
        let mut c = Chain::new();
        let first = c.user(json!("first"), json!({}));
        let old = c.assistant("m-old", json!({"type": "text", "text": "old answer"}));
        // The retry appends beside the old answer, off the same prompt.
        let mut r = Chain::new();
        r.parent = first.get("uuid").and_then(Value::as_str).map(str::to_string);
        let new = r.assistant("m-new", json!({"type": "text", "text": "new answer"}));
        let mut s = Chain::new();
        s.parent = new.get("uuid").and_then(Value::as_str).map(str::to_string);
        let second = s.user(json!("second"), json!({}));
        let entries = vec![first, old, new, second];
        let branches = session_branches(&entries);
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[0].get("active").and_then(Value::as_bool), Some(true));
        assert_eq!(branches[0].get("turns").and_then(Value::as_u64), Some(2));
        assert_eq!(branches[1].get("shared").and_then(Value::as_u64), Some(1));
        assert_eq!(branches[1].get("answer").and_then(Value::as_str), Some("old answer"));
    }

    #[test]
    fn the_newest_todo_write_list_on_the_branch_is_the_chats_list() {
        let mut c = Chain::new();
        c.assistant("m1", json!({"type": "tool_use", "id": "t1", "name": "TodoWrite", "input": {"todos": [{"content": "Old", "status": "pending"}]}}));
        c.assistant("m2", json!({"type": "tool_use", "id": "t2", "name": "TodoWrite", "input": {"todos": [{"content": "Ship", "status": "in_progress"}]}}));
        let list = latest_todos(&c.entries).expect("a list");
        assert_eq!(list[0].text, "Ship");
        assert_eq!(list[0].status, "in_progress");
    }

    #[test]
    fn usage_entries_are_one_per_message_id_at_its_fullest_output() {
        let mut c = Chain::new();
        let first = c.assistant("m1", json!({"type": "text", "text": "a"}));
        let mut second = first.clone();
        second["message"]["usage"]["output_tokens"] = json!(30);
        let file = std::env::temp_dir().join(format!("awui-claude-usage-{}.jsonl", rand::random::<u64>()));
        std::fs::write(&file, format!("{}\n{first}\n{second}\n{{torn", Chain::new().user(json!("hi"), json!({})))).unwrap();
        let (_, usage) = usage_of_file(&file, "fallback").expect("a session with a prompt");
        let _ = std::fs::remove_file(&file);
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].output, 30);
    }

    fn session_meta_of(entries: &[Value]) -> Option<ClaudeSession> {
        let mut fold = ClaudeMetaFold::default();
        for entry in entries { fold_meta_entry(&mut fold, entry) }
        finish_meta(fold, "fallback")
    }

    #[test]
    fn a_root_lists_the_sessions_of_the_projects_inside_it() {
        let root = std::env::temp_dir().join(format!("awui-claude-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let inside = root.join("proj-a");
        let outside = root.join("proj-b");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(inside.join("one.jsonl"), r#"{"type":"user","sessionId":"one","cwd":"/w/code/one","message":{"role":"user","content":"inside the root"}}"#).unwrap();
        std::fs::write(outside.join("two.jsonl"), r#"{"type":"user","sessionId":"two","cwd":"/somewhere/else","message":{"role":"user","content":"outside it"}}"#).unwrap();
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
        std::fs::write(dir.join("a.jsonl"), r#"{"type":"user","sessionId":"a","cwd":"/w/alpha","timestamp":"2026-12-06T10:00:00.000Z","message":{"role":"user","content":"older"}}"#).unwrap();
        std::fs::write(dir.join("b.jsonl"), r#"{"type":"user","sessionId":"b","cwd":"/w/alpha","timestamp":"2026-12-06T11:00:00.000Z","message":{"role":"user","content":"newer"}}"#).unwrap();
        std::fs::write(dir.join("c.jsonl"), r#"{"type":"user","sessionId":"c","cwd":"/w/beta","timestamp":"2026-12-06T12:00:00.000Z","message":{"role":"user","content":"elsewhere"}}"#).unwrap();
        let mut cache = crate::jsonl::FoldStore::new("claude-meta-test", META_FOLD_SHAPE);
        let sessions = list_sessions(&mut cache, &root, "/w/alpha");
        assert_eq!(sessions.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["newer", "older"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
