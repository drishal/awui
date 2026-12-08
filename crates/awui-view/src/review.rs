//! The review panel's model: every finished edit and write by file, the shared line pins that follow later
//! edits, attribution, and a batch prompt (`src/web/review.ts` and the `src/shared/review.ts` it re-exports,
//! ported). Files retain first-touch order, a thread draws once on the newest edit that still shows its line,
//! and a pin whose text is gone stays stale rather than being silently moved. All input is recorded view data.

use crate::turns::{ChatItem, ChatStatus, ToolItem, build_turns};
use crate::words::relative_path;
use awui_client::{DiffLine, ReviewAnchor, ReviewSide, ReviewThread, ReviewThreadStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
/// `turns::ToolItem` reads a diff's totals but keeps its line array alongside that input in `extra`.
/// Returning the owned, bounded lines avoids changing its round-trip model for one consumer.
fn diff_lines(tool: &ToolItem) -> Vec<DiffLine> {
    let raw = tool.diff.as_ref().and_then(|diff| diff.extra.get("lines")).or_else(|| tool.extra.get("diff").and_then(|diff| diff.get("lines")));
    raw.and_then(|lines| serde_json::from_value(lines.clone()).ok()).unwrap_or_default()
}

pub const MAX_REVIEW_LINE_CHARS: usize = 400;

/// One edit and the stored user-turn ordinal it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEdit {
    pub tool: ToolItem,
    pub turn: f64,
}

/// Every edit of one file, with its totals over those edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChanges {
    pub path: String,
    pub edits: Vec<FileEdit>,
    pub added: f64,
    pub removed: f64,
}

/// The old flat comment, retained as a portable model for migration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComment {
    pub key: String,
    pub path: String,
    pub line: DiffLine,
    pub text: String,
}

/// One line a pin may be found at: its side, its file line, and its text's hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineRef {
    pub side: String,
    pub line: Option<u64>,
    pub hash: String,
}

/// Where a pin stands now, or "stale" when no known edit carries its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reanchor {
    Located { line: Option<u64> },
    Stale,
}

/// Where a diff line came from: written by the agent, or changed later by someone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineOrigin { Agent, Changed }

/// A comment thread where a diff line can draw it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacedThread {
    pub thread: ReviewThread,
    /// The line it is drawn under: the pin's line now, or where it was pinned when nothing matches.
    pub line: Option<u64>,
    /// No edit still has the line's text: draw a changed badge, never move it.
    pub stale: bool,
}

/// Threads keyed by `toolId:lineIndex`, and those no current edit's path carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacedThreads {
    pub placed: BTreeMap<String, Vec<PlacedThread>>,
    pub detached: Vec<PlacedThread>,
}

/// A moved open pin to queue for persistence (`PinMove`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinMove { pub id: String, pub line: u64 }

/// Attribution marks grouped for drawing, with per-file counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginMarks {
    pub by_tool: BTreeMap<String, BTreeMap<String, LineOrigin>>,
    pub by_path: BTreeMap<String, OriginCount>,
}

/// Agent-written and subsequently-changed lines of one path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginCount { pub agent: u64, pub changed: u64 }

/// `toolId:lineIndex`, the key of a comment or attribution mark (`commentKey`).
pub fn comment_key(tool_id: &str, index: usize) -> String { format!("{tool_id}:{index}") }

/// A line can take a comment when it is real code, not a hunk header or a fold (`commentable`).
pub fn commentable(line: &DiffLine) -> bool { matches!(line.kind.as_str(), "add" | "del" | "ctx") }

/// A line's identity: djb2 over its trimmed text's UTF-16 code units, wrapping at 32 bits (`hashLine`).
pub fn hash_line(text: &str) -> String {
    let mut hash = 5381u32;
    for unit in crate::strings::trim_js(text).encode_utf16() {
        hash = hash.wrapping_mul(33).wrapping_add(u32::from(unit));
    }
    format!("{hash:08x}")
}

/// Every commentable line of every known edit, keyed by path in edit order (`buildLineIndex`).
pub fn build_line_index(files: &[FileChanges]) -> BTreeMap<String, Vec<LineRef>> {
    let mut index = BTreeMap::<String, Vec<LineRef>>::new();
    for file in files {
        let refs = index.entry(file.path.clone()).or_default();
        for edit in &file.edits {
            for line in diff_lines(&edit.tool) {
                if commentable(&line) {
                    refs.push(LineRef { side: line.kind.clone(), line: line.line, hash: hash_line(&line.text) });
                }
            }
        }
    }
    index
}

/// Follow a pin to the newest line with the same text on the same side (`reanchor`).
pub fn reanchor(anchor: &ReviewAnchor, index: &BTreeMap<String, Vec<LineRef>>) -> Reanchor {
    let Some(refs) = index.get(&anchor.path) else { return Reanchor::Stale };
    if refs.is_empty() { return Reanchor::Stale; }
    let side = anchor.side.as_ref().map(ReviewSide::as_str).unwrap_or("");
    for line in refs.iter().rev() {
        if line.side == side && line.hash == anchor.hash { return Reanchor::Located { line: line.line }; }
    }
    Reanchor::Stale
}

/// The pin a diff line takes: its side, number, hash, and bounded trimmed text (`anchorOf`).
pub fn anchor_of(path: &str, line: &DiffLine) -> ReviewAnchor {
    let text = crate::strings::utf16_slice(crate::strings::trim_js(&line.text), 0, MAX_REVIEW_LINE_CHARS);
    ReviewAnchor {
        path: path.into(),
        side: Some(match line.kind.as_str() { "add" => ReviewSide::Add, "del" => ReviewSide::Del, _ => ReviewSide::Ctx }),
        line: line.line, hash: hash_line(&line.text), text, extra: Default::default(),
    }
}

/// Group the chat's finished edits by file, in the order files were first touched (`collectChanges`).
pub fn collect_changes(items: &[ChatItem], workspace: &str) -> Vec<FileChanges> {
    let mut turn_of = HashMap::<String, f64>::new();
    for turn in build_turns(items.to_vec(), ChatStatus::Idle, None) {
        for item in turn.process.iter().chain(turn.work_after.iter()) { turn_of.insert(item.id().into(), turn.through); }
    }
    let mut files = Vec::<FileChanges>::new();
    for item in items {
        let ChatItem::Tool(tool) = item else { continue };
        if !matches!(tool.category.as_str(), "edit" | "write") || tool.status != "done" { continue; }
        let Some(diff) = &tool.diff else { continue };
        let path = relative_path(tool.paths.first().map_or(tool.summary.as_str(), String::as_str), workspace).into_owned();
        let position = files.iter().position(|file| file.path == path);
        let file = match position { Some(i) => &mut files[i], None => { files.push(FileChanges { path, edits: vec![], added: 0.0, removed: 0.0 }); files.last_mut().unwrap() } };
        file.edits.push(FileEdit { tool: tool.clone(), turn: turn_of.get(&tool.id).copied().unwrap_or(0.0) });
        file.added += diff.added;
        file.removed += diff.removed;
    }
    files
}

fn newest_line_key(files: &[FileChanges], anchor: &ReviewAnchor, line: Option<u64>) -> Option<String> {
    let file = files.iter().find(|file| file.path == anchor.path)?;
    let side = anchor.side.as_ref().map(ReviewSide::as_str).unwrap_or("");
    for edit in file.edits.iter().rev() {
        for (i, at) in diff_lines(&edit.tool).iter().enumerate() {
            if at.kind == side && at.line == line { return Some(comment_key(&edit.tool.id, i)); }
        }
    }
    None
}

/// Threads under their diff lines, and those whose path no edit carries (`placeThreads`).
pub fn place_threads(files: &[FileChanges], threads: &[ReviewThread]) -> PlacedThreads {
    let index = build_line_index(files);
    let mut result = PlacedThreads { placed: BTreeMap::new(), detached: Vec::new() };
    for thread in threads {
        let at = reanchor(&thread.anchor, &index);
        let stale = at == Reanchor::Stale;
        let line = match at { Reanchor::Stale => thread.anchor.line, Reanchor::Located { line } => line };
        let entry = PlacedThread { thread: thread.clone(), line, stale };
        if let Some(key) = newest_line_key(files, &thread.anchor, entry.line) {
            result.placed.entry(key).or_default().push(entry);
        } else {
            result.detached.push(entry);
        }
    }
    result
}

fn anchor_where(anchor: &ReviewAnchor) -> String {
    match anchor.line {
        None => anchor.path.clone(),
        Some(line) if anchor.side == Some(ReviewSide::Del) => format!("{} (removed line {line})", anchor.path),
        Some(line) => format!("{}:{line}", anchor.path),
    }
}

/// A batch of open threads as one numbered prompt. Resolved threads are counted but excluded (`batchPrompt`).
pub fn batch_prompt(threads: &[ReviewThread], stale: Option<&BTreeSet<String>>) -> String {
    let mut open: Vec<&ReviewThread> = threads.iter().filter(|thread| thread.status == Some(ReviewThreadStatus::Open)).collect();
    // Rust orders Unicode scalars where this path tie uses localeCompare. Ordinary English paths agree.
    open.sort_by(|a, b| a.anchor.path.cmp(&b.anchor.path).then_with(|| a.anchor.line.unwrap_or(0).cmp(&b.anchor.line.unwrap_or(0))));
    let parts = open.iter().enumerate().map(|(i, thread)| {
        let changed = stale.is_some_and(|stale| stale.contains(&thread.id)).then_some(" — the line has since changed").unwrap_or("");
        let sign = match thread.anchor.side { Some(ReviewSide::Add) => "+", Some(ReviewSide::Del) => "-", _ => " " };
        let notes = thread.notes.iter().map(|note| format!("   {}", crate::strings::trim_js(&note.text))).collect::<Vec<_>>().join("\n");
        format!("{}. {}{}\n    {} {}\n{}", i + 1, anchor_where(&thread.anchor), changed, sign, thread.anchor.text, notes)
    }).collect::<Vec<_>>();
    let resolved = threads.iter().filter(|thread| thread.status == Some(ReviewThreadStatus::Resolved)).count();
    let footer = format!("{} open thread{} sent{}", open.len(), if open.len() == 1 { "" } else { "s" }, if resolved > 0 { format!("; {resolved} resolved thread{} not included", if resolved == 1 { "" } else { "s" }) } else { String::new() });
    format!("Review comments on your changes:\n\n{}\n\n({footer})", parts.join("\n\n"))
}

/// Attribute added lines, and context lines an earlier edit added, to the agent (`attributeLines`).
pub fn attribute_lines(files: &[FileChanges], present: Option<&BTreeMap<String, BTreeSet<String>>>) -> BTreeMap<String, LineOrigin> {
    let mut marks = BTreeMap::new();
    for file in files {
        let here = present.and_then(|present| present.get(&file.path));
        let mut written = HashSet::new();
        for edit in &file.edits {
            for (i, line) in diff_lines(&edit.tool).iter().enumerate() {
                if !matches!(line.kind.as_str(), "add" | "ctx") { continue; }
                let hash = hash_line(&line.text);
                let mine = line.kind == "add" || written.contains(&hash);
                if line.kind == "add" { written.insert(hash.clone()); }
                if !mine { continue; }
                marks.insert(comment_key(&edit.tool.id, i), if here.is_some_and(|here| !here.contains(&hash)) { LineOrigin::Changed } else { LineOrigin::Agent });
            }
        }
    }
    marks
}

/// The lines a chat's edits wrote, per file, as hashes (`agentHashes`).
pub fn agent_hashes(files: &[FileChanges]) -> BTreeMap<String, BTreeSet<String>> {
    let mut out = BTreeMap::<String, BTreeSet<String>>::new();
    for file in files {
        let set = out.entry(file.path.clone()).or_default();
        for edit in &file.edits {
            for line in diff_lines(&edit.tool) {
                if line.kind == "add" { set.insert(hash_line(&line.text)); }
            }
        }
    }
    out
}

/// Group attribution keys by tool, and count the agent and changed lines per path (`groupMarks`).
pub fn group_marks(files: &[FileChanges], marks: &BTreeMap<String, LineOrigin>) -> OriginMarks {
    let mut result = OriginMarks::default();
    let mut path_of = HashMap::new();
    for file in files {
        result.by_path.entry(file.path.clone()).or_default();
        for edit in &file.edits { path_of.insert(edit.tool.id.clone(), file.path.clone()); }
    }
    for (key, origin) in marks {
        let Some((tool, index)) = key.rsplit_once(':') else { continue };
        let Ok(index) = index.parse::<usize>() else { continue };
        result.by_tool.entry(tool.into()).or_default().insert(index.to_string(), *origin);
        if let Some(counts) = path_of.get(tool).and_then(|path| result.by_path.get_mut(path)) {
            match origin { LineOrigin::Agent => counts.agent += 1, LineOrigin::Changed => counts.changed += 1 }
        }
    }
    result
}

/// Open pins that a known newer edit moved; removed-line numbers stay put (`pinMoves`).
pub fn pin_moves(files: &[FileChanges], threads: &[ReviewThread]) -> Vec<PinMove> {
    let index = build_line_index(files);
    threads.iter().filter_map(|thread| {
        if thread.status != Some(ReviewThreadStatus::Open) || thread.anchor.side == Some(ReviewSide::Del) { return None; }
        match reanchor(&thread.anchor, &index) {
            Reanchor::Located { line: Some(line) } if thread.anchor.line != Some(line) => Some(PinMove { id: thread.id.clone(), line }),
            _ => None,
        }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn tool(id: &str, extra: Value) -> ToolItem {
        let mut value = json!({ "id": id, "name": "edit", "args": "", "status": "done", "output": "", "truncated": false, "category": "edit", "summary": "src/a.ts", "paths": ["src/a.ts"] });
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }
    fn line(kind: &str, text: &str, line: Option<u64>) -> DiffLine { DiffLine { kind: kind.into(), text: text.into(), line } }
    fn file_of(path: &str, lines: Vec<DiffLine>) -> FileChanges {
        FileChanges { path: path.into(), edits: vec![FileEdit { tool: tool("e1", json!({ "diff": { "lines": lines, "added": 1, "removed": 0 } })), turn: 1.0 }], added: 1.0, removed: 0.0 }
    }
    fn thread(id: &str, anchor: ReviewAnchor, notes: &[&str], resolved: bool) -> ReviewThread {
        serde_json::from_value(json!({ "id": id, "chatId": "c1", "anchor": anchor, "notes": notes.iter().enumerate().map(|(i, text)| json!({"id": format!("{id}-n{i}"), "text": text, "at": 1})).collect::<Vec<_>>(), "status": if resolved { "resolved" } else { "open" }, "createdAt": 1 })).unwrap()
    }
    fn items() -> Vec<ChatItem> {
        serde_json::from_value(json!([
            {"kind": "user", "id": "u1", "text": "first"},
            {"kind": "tool", "id": "e1", "name": "edit", "args": "", "status": "done", "output": "", "truncated": false, "category": "edit", "summary": "/p/src/a.ts", "paths": ["/p/src/a.ts"], "diff": {"added": 2, "removed": 1, "lines": [{"kind": "del", "text": "old", "line": 4}, {"kind": "add", "text": "  new();", "line": 4}]}},
            {"kind": "tool", "id": "e2", "name": "edit", "args": "", "status": "done", "output": "", "truncated": false, "category": "edit", "summary": "/p/src/b.ts", "paths": ["/p/src/b.ts"], "diff": {"added": 1, "removed": 1, "lines": []}},
            {"kind": "user", "id": "u2", "text": "second"},
            {"kind": "tool", "id": "e3", "name": "edit", "args": "", "status": "done", "output": "", "truncated": false, "category": "edit", "summary": "/p/src/a.ts", "paths": ["/p/src/a.ts"], "diff": {"added": 3, "removed": 1, "lines": [{"kind": "del", "text": "old", "line": 4}, {"kind": "add", "text": "  new();", "line": 4}]}},
            {"kind": "tool", "id": "e4", "name": "edit", "args": "", "status": "error", "output": "", "truncated": false, "category": "edit", "summary": "/p/src/c.ts", "paths": ["/p/src/c.ts"], "diff": {"added": 1, "removed": 1, "lines": []}}
        ])).unwrap()
    }

    #[test]
    fn groups_finished_edits_by_first_touched_file() {
        let files = collect_changes(&items(), "/p");
        let summary = files.iter().map(|f| (f.path.clone(), f.edits.iter().map(|e| (e.tool.id.clone(), e.turn)).collect::<Vec<_>>(), f.added, f.removed)).collect::<Vec<_>>();
        assert_eq!(summary, vec![("src/a.ts".into(), vec![("e1".into(), 1.0), ("e3".into(), 2.0)], 5.0, 2.0), ("src/b.ts".into(), vec![("e2".into(), 1.0)], 1.0, 1.0)]);
    }

    #[test]
    fn hashes_a_trimmed_line_the_same_everywhere() {
        assert_eq!(hash_line("  new();  "), hash_line("new();"));
        assert_eq!(hash_line("new();").len(), 8);
        assert!(hash_line("new();").chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(hash_line("new();"), hash_line("new(1);"));
        assert_eq!(hash_line("new();"), "0fdc159b");
    }

    #[test]
    fn follows_a_pin_when_its_text_moves_and_marks_it_stale_when_gone() {
        let first = file_of("src/a.ts", vec![line("hunk", "@@ -1,2 +1,2 @@", None), line("ctx", "const a = 1;", Some(1)), line("add", "new();", Some(2))]);
        let pin = anchor_of("src/a.ts", &line("add", "new();", Some(2)));
        assert_eq!(reanchor(&pin, &build_line_index(&[first.clone()])), Reanchor::Located { line: Some(2) });
        let moved = file_of("src/a.ts", vec![line("add", "// one", Some(1)), line("add", "// two", Some(2)), line("add", "new();", Some(4))]);
        assert_eq!(reanchor(&pin, &build_line_index(&[first, moved])), Reanchor::Located { line: Some(4) });
        let changed = file_of("src/a.ts", vec![line("add", "newer();", Some(3))]);
        assert_eq!(reanchor(&pin, &build_line_index(&[changed])), Reanchor::Stale);
        assert_eq!(reanchor(&pin, &build_line_index(&[])), Reanchor::Stale);
        assert_eq!(pin.line, Some(2));
        assert_eq!(pin.hash, hash_line("new();"));
        assert_eq!(pin.text, "new();");
    }

    #[test]
    fn batches_open_threads_and_counts_resolved_ones() {
        let prompt = batch_prompt(&[
            thread("t1", anchor_of("src/a.ts", &line("add", "new();", Some(41))), &["Call it with the config.", "Also pass the timeout here."], false),
            thread("t2", anchor_of("src/a.ts", &line("del", "old", Some(4))), &["Keep this one"], true),
            thread("t3", anchor_of("src/b.ts", &line("ctx", "gone", Some(9))), &["Rename this"], false),
        ], Some(&BTreeSet::from(["t3".into()])));
        assert_eq!(prompt, "Review comments on your changes:\n\n1. src/a.ts:41\n    + new();\n   Call it with the config.\n   Also pass the timeout here.\n\n2. src/b.ts:9 — the line has since changed\n      gone\n   Rename this\n\n(2 open threads sent; 1 resolved thread not included)");
        assert!(batch_prompt(&[thread("t1", anchor_of("src/a.ts", &line("add", "x", Some(1))), &["One"], false)], None).contains("(1 open thread sent)"));
    }

    #[test]
    fn draws_a_thread_once_under_the_newest_edit_that_shows_it() {
        let pinned = thread("t1", ReviewAnchor { side: Some(ReviewSide::Add), line: Some(4), text: "  new();".into(), hash: hash_line("  new();"), ..anchor_of("src/a.ts", &line("add", "new();", Some(4))) }, &["Fix this"], false);
        let result = place_threads(&collect_changes(&items(), "/p"), &[pinned]);
        assert_eq!(result.placed.keys().collect::<Vec<_>>(), vec![&comment_key("e3", 1)]);
        assert_eq!(result.placed[&comment_key("e3", 1)][0].line, Some(4));
        assert!(result.detached.is_empty());
    }

    #[test]
    fn keeps_stale_threads_at_their_pin_and_detaches_missing_paths() {
        let gone = thread("t1", ReviewAnchor { side: Some(ReviewSide::Del), line: Some(4), hash: "00000000".into(), text: "was here".into(), ..anchor_of("src/a.ts", &line("del", "old", Some(4))) }, &["Drop this"], false);
        let elsewhere = thread("t2", anchor_of("src/z.ts", &line("add", "x", Some(2))), &["Also this"], false);
        let result = place_threads(&collect_changes(&items(), "/p"), &[gone, elsewhere]);
        assert_eq!(result.placed[&comment_key("e3", 0)].iter().map(|p| (p.line, p.stale)).collect::<Vec<_>>(), vec![(Some(4), true)]);
        assert_eq!(result.detached.iter().map(|d| (d.thread.id.clone(), d.stale)).collect::<Vec<_>>(), vec![("t2".into(), true)]);
    }

    fn changes(edits: &[(&str, Vec<DiffLine>)]) -> Vec<FileChanges> {
        vec![FileChanges { path: "src/app.ts".into(), edits: edits.iter().map(|(id, lines)| FileEdit { tool: tool(id, json!({"diff": {"added": 1, "removed": 0, "lines": lines.clone()}})), turn: 1.0 }).collect(), added: 1.0, removed: 0.0 }]
    }

    #[test]
    fn attributes_added_lines_and_context_added_by_an_earlier_edit() {
        let files = changes(&[("t1", vec![line("hunk", "@@", None), line("ctx", "const a = 1;", Some(1)), line("add", "const b = 2;", Some(2))]), ("t2", vec![line("ctx", "const a = 1;", Some(1)), line("ctx", "const b = 2;", Some(2)), line("add", "const c = 3;", Some(3))])]);
        let marks = attribute_lines(&files, None);
        assert_eq!(marks.get(&comment_key("t1", 0)), None);
        assert_eq!(marks.get(&comment_key("t1", 1)), None);
        assert_eq!(marks.get(&comment_key("t1", 2)), Some(&LineOrigin::Agent));
        assert_eq!(marks.get(&comment_key("t2", 0)), None);
        assert_eq!(marks.get(&comment_key("t2", 1)), Some(&LineOrigin::Agent));
        assert_eq!(marks.get(&comment_key("t2", 2)), Some(&LineOrigin::Agent));
        assert!(attribute_lines(&changes(&[("t3", vec![line("del", "old", Some(9))])]), None).is_empty());
    }

    #[test]
    fn flips_lines_the_file_no_longer_has_and_leaves_unknown_paths_alone() {
        let files = changes(&[("t1", vec![line("add", "keep me", Some(1)), line("add", "gone now", Some(2))])]);
        let present = BTreeMap::from([("src/app.ts".into(), BTreeSet::from([hash_line("keep me")]))]);
        let marks = attribute_lines(&files, Some(&present));
        assert_eq!(marks[&comment_key("t1", 0)], LineOrigin::Agent);
        assert_eq!(marks[&comment_key("t1", 1)], LineOrigin::Changed);
        let nowhere = BTreeMap::from([("other.ts".into(), BTreeSet::new())]);
        assert_eq!(attribute_lines(&files, Some(&nowhere))[&comment_key("t1", 1)], LineOrigin::Agent);
        let empty = BTreeMap::new();
        assert_eq!(attribute_lines(&files, Some(&empty)).len(), 2);
    }

    #[test]
    fn collects_agent_hashes_and_groups_marks_for_the_panel() {
        let files = changes(&[("t1", vec![line("add", "one", Some(1)), line("ctx", "two", Some(2))])]);
        assert_eq!(agent_hashes(&files).get("src/app.ts").unwrap().iter().collect::<Vec<_>>(), vec![&hash_line("one")]);
        let marks = BTreeMap::from([(comment_key("t1", 0), LineOrigin::Agent), (comment_key("t1", 1), LineOrigin::Changed)]);
        let grouped = group_marks(&files, &marks);
        assert_eq!(grouped.by_tool["t1"], BTreeMap::from([("0".to_string(), LineOrigin::Agent), ("1".to_string(), LineOrigin::Changed)]));
        assert_eq!(grouped.by_path["src/app.ts"], OriginCount { agent: 1, changed: 1 });
    }
}
