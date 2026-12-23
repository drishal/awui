// Edit and write calls as line diffs, one shape for every harness
// (`src/server/harness/tool-diff.ts`).
//
// A harness's own diff wins when its result carries one; until then, and for harnesses
// that give none, the diff comes from the call's arguments (old and new text, a patch, a
// file's new content). This module is the part every one of those ends at: two lists of
// lines aligned so a client can draw unchanged, removed and added rows.
//
// Alignment is a longest-common-subsequence walk, bounded: past the cell cap the middle is
// shown as removed-then-added rather than aligned, because a pathological edit must not
// cost a server its memory. What a row carries is bounded too — lines, characters per line,
// and a total — so a huge file cannot become a huge payload.
//
// One deliberate divergence: the reference counts and cuts by UTF-16 code units, because
// that is what a JavaScript string is. Rust strings cannot hold a lone surrogate, so a cut
// that would fall inside an astral character moves to the nearest boundary instead. That
// changes a row only when a 400-unit line ends mid-emoji.

use serde_json::{Value, json};

/// Lines, and characters, kept per diff on the wire; the stat still counts them all.
const MAX_DIFF_LINES: usize = 800;
const MAX_DIFF_CHARS: usize = 40_000;
const MAX_LINE_CHARS: usize = 400;
/// Above this many old×new lines, the middle is shown as removed-then-added instead of aligned.
const MAX_LCS_CELLS: usize = 4_000_000;

/// One row of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    /// `ctx`, `add`, `del`, or `gap` for a folded stretch.
    pub kind: &'static str,
    pub text: String,
    /// The file line this row sits at, when the caller named one.
    pub line: Option<u32>,
}

impl DiffLine {
    fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        out.insert("kind".into(), Value::String(self.kind.into()));
        out.insert("text".into(), Value::String(self.text.clone()));
        if let Some(line) = self.line {
            out.insert("line".into(), json!(line));
        }
        Value::Object(out)
    }
}

/// A call's diff: the rows a card draws, and the counts its header states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDiff {
    pub lines: Vec<DiffLine>,
    pub added: usize,
    pub removed: usize,
}

impl ToolDiff {
    pub fn to_json(&self) -> Value {
        json!({
            "lines": self.lines.iter().map(DiffLine::to_json).collect::<Vec<_>>(),
            "added": self.added,
            "removed": self.removed,
        })
    }
}

/// A harness's own numbered diff (Pi's and omp's `details.diff`): ` 9 text`, `-11|old`, `+11 new`,
/// and `...` for a folded stretch. The numbers are the file's own, so the card keeps them; exactly one
/// separator after the number belongs to the format, and the rest is the line as the file has it.
fn parse_numbered(text: &str) -> Option<ToolDiff> {
    let mut lines: Vec<DiffLine> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(line) = numbered_line(raw) {
            lines.push(line);
        } else if matches!(raw.trim(), "" | "...") && lines.last().is_some_and(|line| line.kind != "gap") {
            lines.push(DiffLine { kind: "gap", text: String::new(), line: None });
        }
    }
    while lines.last().is_some_and(|line| line.kind == "gap") {
        lines.pop();
    }
    finish(lines)
}

fn numbered_line(raw: &str) -> Option<DiffLine> {
    let kind = match raw.chars().next()? { '+' => "add", '-' => "del", ' ' => "ctx", _ => return None };
    let rest = raw[1..].trim_start();
    let body = rest.trim_start_matches(|ch: char| ch.is_ascii_digit());
    let line = rest[..rest.len() - body.len()].parse().ok()?;
    let mut after = body.chars();
    match after.next() {
        None | Some('|') => {}
        Some(ch) if ch.is_whitespace() => {}
        Some(_) => return None,
    }
    Some(DiffLine { kind, text: after.as_str().to_string(), line: Some(line) })
}

/// The numbered diff a result's details carry.
pub fn details_diff(details: &Value) -> Option<ToolDiff> {
    parse_numbered(details.get("diff").and_then(Value::as_str)?)
}

/// A hashline insert's own numbered lines: its `patch` is that shape and names no file.
pub fn insert_diff(details: &Value) -> Option<ToolDiff> {
    parse_numbered(details.get("patch").and_then(Value::as_str)?)
}

/// A file's lines: a trailing newline ends the last line, it does not start an empty one.
pub fn split_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// UTF-16 length, as a JavaScript string counts, capped at a boundary Rust can hold.
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The first `max` UTF-16 units, ending on a character boundary.
fn cut_utf16(text: &str, max: usize) -> &str {
    let mut units = 0;
    for (at, ch) in text.char_indices() {
        let width = ch.len_utf16();
        if units + width > max {
            return &text[..at];
        }
        units += width;
    }
    text
}

/// Stop at the bounds, and say how many rows were left out.
fn finish(lines: Vec<DiffLine>) -> Option<ToolDiff> {
    let added = lines.iter().filter(|line| line.kind == "add").count();
    let removed = lines.iter().filter(|line| line.kind == "del").count();
    if added + removed == 0 {
        return None;
    }
    let mut kept: Vec<DiffLine> = Vec::new();
    let mut chars = 0usize;
    for line in &lines {
        if kept.len() >= MAX_DIFF_LINES || chars > MAX_DIFF_CHARS {
            break;
        }
        let width = utf16_len(&line.text);
        let text = if width > MAX_LINE_CHARS {
            format!("{}…", cut_utf16(&line.text, MAX_LINE_CHARS))
        } else {
            line.text.clone()
        };
        chars += utf16_len(&text);
        kept.push(DiffLine {
            kind: line.kind,
            text,
            line: line.line,
        });
    }
    let more = lines.len().saturating_sub(kept.len());
    if more > 0 {
        kept.push(DiffLine {
            kind: "gap",
            text: format!("{more} more line{}", if more == 1 { "" } else { "s" }),
            line: None,
        });
    }
    Some(ToolDiff {
        lines: kept,
        added,
        removed,
    })
}

/// Lines of `a` and `b` aligned: unchanged ones as context, the rest removed or added.
pub fn line_diff(a: &[String], b: &[String], first_line: Option<u32>) -> Vec<DiffLine> {
    let mut head = 0;
    while head < a.len() && head < b.len() && a[head] == b[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail < a.len() - head && tail < b.len() - head && a[a.len() - 1 - tail] == b[b.len() - 1 - tail] {
        tail += 1;
    }
    let mid_a = &a[head..a.len() - tail];
    let mid_b = &b[head..b.len() - tail];
    let mut out: Vec<DiffLine> = Vec::new();
    let mut old_no = first_line.unwrap_or(0);
    let mut new_no = first_line.unwrap_or(0);
    let number = |n: u32, first: Option<u32>| if first.is_some() { Some(n) } else { None };
    let push_ctx = |out: &mut Vec<DiffLine>, text: &str, old_no: &mut u32, new_no: &mut u32| {
        out.push(DiffLine {
            kind: "ctx",
            text: text.to_string(),
            line: number(*new_no, first_line),
        });
        *old_no += 1;
        *new_no += 1;
    };
    for text in &a[..head] {
        push_ctx(&mut out, text, &mut old_no, &mut new_no);
    }
    let (n, m) = (mid_a.len(), mid_b.len());
    if n.saturating_mul(m) > MAX_LCS_CELLS {
        // Too big to align: every old line goes, then every new one.
        for text in mid_a {
            out.push(DiffLine {
                kind: "del",
                text: text.clone(),
                line: number(old_no, first_line),
            });
            old_no += 1;
        }
        for text in mid_b {
            out.push(DiffLine {
                kind: "add",
                text: text.clone(),
                line: number(new_no, first_line),
            });
            new_no += 1;
        }
    } else if n > 0 || m > 0 {
        // Longest common subsequence, walked forward; removals before additions in each run.
        let w = m + 1;
        let mut lcs = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lcs[i * w + j] = if mid_a[i] == mid_b[j] {
                    lcs[(i + 1) * w + j + 1] + 1
                } else {
                    lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < n || j < m {
            if i < n && j < m && mid_a[i] == mid_b[j] {
                push_ctx(&mut out, &mid_a[i], &mut old_no, &mut new_no);
                i += 1;
                j += 1;
            } else if j >= m || (i < n && lcs[(i + 1) * w + j] >= lcs[i * w + j + 1]) {
                out.push(DiffLine {
                    kind: "del",
                    text: mid_a[i].clone(),
                    line: number(old_no, first_line),
                });
                old_no += 1;
                i += 1;
            } else {
                out.push(DiffLine {
                    kind: "add",
                    text: mid_b[j].clone(),
                    line: number(new_no, first_line),
                });
                new_no += 1;
                j += 1;
            }
        }
    }
    for text in &a[a.len() - tail..] {
        push_ctx(&mut out, text, &mut old_no, &mut new_no);
    }
    out
}

/// Context beyond this many lines either side of a change folds into a gap.
const CONTEXT: usize = 3;

/// Fold the stretches of unchanged lines a reader does not need into one gap row.
pub fn fold_context(lines: &[DiffLine]) -> Vec<DiffLine> {
    let mut near = vec![false; lines.len()];
    for (i, line) in lines.iter().enumerate() {
        if line.kind == "ctx" {
            continue;
        }
        let from = i.saturating_sub(CONTEXT);
        let to = (i + CONTEXT).min(lines.len().saturating_sub(1));
        for slot in near.iter_mut().take(to + 1).skip(from) {
            *slot = true;
        }
    }
    let mut out: Vec<DiffLine> = Vec::new();
    let mut skipped = 0usize;
    for (i, line) in lines.iter().enumerate() {
        if line.kind != "ctx" || near[i] {
            if skipped > 0 {
                out.push(DiffLine {
                    kind: "gap",
                    text: format!("{skipped} unchanged line{}", if skipped == 1 { "" } else { "s" }),
                    line: None,
                });
            }
            skipped = 0;
            out.push(line.clone());
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 && !out.is_empty() {
        out.push(DiffLine {
            kind: "gap",
            text: format!("{skipped} unchanged line{}", if skipped == 1 { "" } else { "s" }),
            line: None,
        });
    }
    out
}

/// The diff of one call, bounded, or `None` when nothing changed.
pub fn diff_of(old: &str, new: &str, first_line: Option<u32>) -> Option<ToolDiff> {
    finish(line_diff(&split_lines(old), &split_lines(new), first_line))
}

/// The keys a caller puts the whole new file in, for a write.
const OLD_KEYS: [&str; 5] = ["oldText", "old_string", "oldString", "oldStr", "original"];
const NEW_KEYS: [&str; 5] = ["newText", "new_string", "newString", "newStr", "updated"];

fn first_string(args: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| args.get(*key).and_then(Value::as_str).map(str::to_string))
}

/// Every line is new: a file written whole, or text inserted at an anchor.
fn all_deleted(content: &str) -> Option<ToolDiff> {
    finish(split_lines(content).into_iter().enumerate().map(|(i, text)| DiffLine { kind: "del", text, line: Some(i as u32 + 1) }).collect())
}

/// Bounded parsing used by the shared browser/server unified-diff reader.
fn unified_diff(text: &str) -> Option<ToolDiff> {
    let parsed = awui_core::unified_diff::parse_unified(text)?;
    let added = parsed.get("added").and_then(Value::as_u64).unwrap_or(0) as usize;
    let removed = parsed.get("removed").and_then(Value::as_u64).unwrap_or(0) as usize;
    let lines = parsed.get("lines").and_then(Value::as_array).into_iter().flatten().filter_map(|line| Some(DiffLine {
        kind: match line.get("kind").and_then(Value::as_str) {
            Some("add") => "add", Some("del") => "del", Some("hunk") => "hunk", Some("gap") => "gap", _ => "ctx",
        },
        text: line.get("text").and_then(Value::as_str)?.to_string(),
        line: line.get("line").and_then(Value::as_u64).map(|line| line as u32),
    })).collect::<Vec<_>>();
    Some(ToolDiff { lines, added, removed })
}

/// Codex names each file beside its patch, one hunk per file, not one concatenated patch.
pub fn parse_file_changes(changes: &[Value]) -> Option<ToolDiff> {
    let mut lines = Vec::new();
    for change in changes {
        let Some(path) = change.get("path").and_then(Value::as_str) else { continue };
        let kind = change.get("kind").and_then(|kind| kind.get("type")).and_then(Value::as_str);
        let body = change.get("diff").and_then(Value::as_str).unwrap_or("");
        let part = match kind {
            Some("add") => all_added(body),
            Some("delete") => all_deleted(body),
            _ => unified_diff(body),
        };
        let Some(part) = part else { continue };
        if !lines.is_empty() { lines.push(DiffLine { kind: "gap", text: String::new(), line: None }); }
        lines.push(DiffLine { kind: "hunk", text: path.to_string(), line: None });
        lines.extend(part.lines);
    }
    finish(lines)
}

/// A patch a call's own arguments carry: a unified body, or the `input` block omp and Codex edit with.
fn args_patch(args: &Value) -> Option<ToolDiff> {
    ["diff", "patch", "unifiedDiff"].into_iter().filter_map(|key| args.get(key).and_then(Value::as_str))
        .filter(|text| text.contains('\n')).find_map(unified_diff)
        .or_else(|| parse_patch_block(args.get("input")?.as_str()?))
}

/// omp's and Codex's patch block: `[path#hash]` or `*** Update File: path` names a file, `@@` a place in
/// it, and `+`, `-`, `~` or a space each start a line. The block says no line numbers, so none are drawn.
fn parse_patch_block(input: &str) -> Option<ToolDiff> {
    if !input.contains("*** Begin Patch") && !input.lines().any(|line| crate::history::hashline_path(line).is_some()) { return None; }
    let mut lines = Vec::new();
    for raw in input.lines() {
        if raw.is_empty() || raw.starts_with("*** Begin Patch") || raw.starts_with("*** End Patch") { continue; }
        let (kind, text) = match raw.as_bytes()[0] {
            b'+' => ("add", &raw[1..]),
            b'-' => ("del", &raw[1..]),
            b'~' | b' ' => ("ctx", &raw[1..]),
            _ => {
                let file = ["*** Update File: ", "*** Add File: ", "*** Delete File: "].into_iter().find_map(|lead| raw.strip_prefix(lead));
                ("hunk", file.or_else(|| crate::history::hashline_path(raw)).unwrap_or_else(|| raw.strip_prefix("@@").map_or(raw, str::trim_start)))
            }
        };
        lines.push(DiffLine { kind, text: text.to_string(), line: None });
    }
    finish(lines)
}

/// The edits a script's result says it ran (omp's `eval`, Pi's codemode): each call's own diff under its file.
fn calls_diff(details: &Value) -> Option<ToolDiff> {
    let (mut lines, mut added, mut removed) = (Vec::new(), 0, 0);
    for (args, diff) in changing_calls(details) {
        if !lines.is_empty() { lines.push(DiffLine { kind: "gap", text: String::new(), line: None }); }
        if let Some(path) = first_string(&args, &["path", "file_path", "filePath"]).filter(|path| !path.is_empty()) {
            lines.push(DiffLine { kind: "hunk", text: path, line: None });
        }
        added += diff.added;
        removed += diff.removed;
        lines.extend(diff.lines);
    }
    finish(lines).map(|diff| ToolDiff { added, removed, ..diff })
}

fn changing_calls(details: &Value) -> impl Iterator<Item = (Value, ToolDiff)> {
    details.get("calls").and_then(Value::as_array).into_iter().flatten().filter_map(|call| {
        let args = match call.get("args").or_else(|| call.get("arguments"))? {
            Value::String(text) => serde_json::from_str(text).ok()?,
            args => args.clone(),
        };
        let diff = args_diff(&args)?;
        Some((args, diff))
    })
}

/// The files those calls changed: the script's own arguments name none.
pub fn call_paths(details: &Value) -> Vec<String> {
    changing_calls(details).flat_map(|(args, _)| crate::history::tool_paths(&args)).collect()
}

/// A result's own structured diff takes precedence over the patch a call requested.
pub fn result_diff(details: &Value, output: &str) -> Option<ToolDiff> {
    if let Some(object) = details.as_object() {
        if let Some(text) = object.get("diff").and_then(Value::as_str).filter(|text| !text.trim().is_empty()) {
            if let Some(diff) = details_diff(&json!({ "diff": text })).or_else(|| unified_diff(text)) { return Some(diff); }
        }
        if let Some(changes) = object.get("changes").and_then(Value::as_array).filter(|changes| !changes.is_empty())
            && let Some(diff) = parse_file_changes(changes)
        { return Some(diff); }
        // Claude Code's Edit result carries its hunks as `structuredPatch`: ` `/`-`/`+` lines
        // with the old and new start each hunk cuts at.
        if let Some(hunks) = object.get("structuredPatch").and_then(Value::as_array).filter(|hunks| !hunks.is_empty())
            && let Some(diff) = parse_structured_patch(hunks)
        { return Some(diff); }
        // Claude Code's Write of a new file: no patch, only the content.
        if object.get("type").and_then(Value::as_str) == Some("create")
            && let Some(content) = object.get("content").and_then(Value::as_str)
            && let Some(diff) = all_added(content)
        { return Some(diff); }
        if let Some(diff) = calls_diff(details) { return Some(diff); }
    }
    let trimmed = output.trim_start();
    if trimmed.starts_with('{') && trimmed.contains("\"diff\"")
        && let Ok(payload) = serde_json::from_str::<Value>(trimmed)
        && let Some(diff) = payload.get("diff").and_then(Value::as_str)
    { return unified_diff(diff); }
    None
}

/// Claude Code's `structuredPatch`: hunks of ` `/`-`/`+` lines with their start lines.
/// Context and additions count the new file, deletions the old one; a `\` line is the
/// "No newline at end of file" marker and draws nothing.
fn parse_structured_patch(hunks: &[Value]) -> Option<ToolDiff> {
    let mut out: Vec<DiffLine> = Vec::new();
    for hunk in hunks {
        let Some(lines) = hunk.get("lines").and_then(Value::as_array) else { continue };
        if !out.is_empty() {
            out.push(DiffLine { kind: "gap", text: String::new(), line: None });
        }
        let mut old_no = hunk.get("oldStart").and_then(Value::as_u64).unwrap_or(1);
        let mut new_no = hunk.get("newStart").and_then(Value::as_u64).unwrap_or(1);
        for raw in lines {
            let Some(line) = raw.as_str() else { continue };
            let body = &line[1.min(line.len())..];
            if let Some(body) = line.strip_prefix('+') {
                out.push(DiffLine { kind: "add", text: body.to_string(), line: Some(new_no as u32) });
                new_no += 1;
            } else if let Some(body) = line.strip_prefix('-') {
                out.push(DiffLine { kind: "del", text: body.to_string(), line: Some(old_no as u32) });
                old_no += 1;
            } else if line.starts_with('\\') {
                continue;
            } else {
                out.push(DiffLine { kind: "ctx", text: body.to_string(), line: Some(new_no as u32) });
                old_no += 1;
                new_no += 1;
            }
        }
    }
    finish(out)
}

fn all_added(content: &str) -> Option<ToolDiff> {
    finish(
        split_lines(content)
            .into_iter()
            .enumerate()
            .map(|(i, text)| DiffLine {
                kind: "add",
                text,
                line: Some(i as u32 + 1),
            })
            .collect(),
    )
}

/// The diff a call's own arguments describe, or `None` when they say nothing changed.
///
/// A patch the call wrote comes first, then old and new text, an insert, a list of edits, and
/// last a whole new file.
pub fn args_diff(args: &Value) -> Option<ToolDiff> {
    if !args.is_object() {
        return None;
    }
    if let Some(diff) = args_patch(args) { return Some(diff); }
    let old_text = first_string(args, &OLD_KEYS);
    let new_text = first_string(args, &NEW_KEYS);
    if old_text.is_some() || new_text.is_some() {
        let old = split_lines(&old_text.unwrap_or_default());
        let new = split_lines(&new_text.unwrap_or_default());
        return finish(fold_context(&line_diff(&old, &new, None)));
    }
    // Pi's hashline insert: the text arrives beside an anchor line, so it is all new.
    if args.get("anchor").is_some_and(Value::is_string)
        && args.get("direction").is_some_and(Value::is_string)
        && let Some(text) = args.get("text").and_then(Value::as_str)
    {
        return all_added(text);
    }
    // Pi's hashline replace_match: the match becomes the replacement, so read it as old/new.
    if let (Some(matched), Some(replacement)) = (
        args.get("match").and_then(Value::as_str),
        args.get("replacement").and_then(Value::as_str),
    ) {
        return finish(fold_context(&line_diff(
            &split_lines(matched),
            &split_lines(replacement),
            None,
        )));
    }
    // An edit may carry several changes; each becomes its own stretch, told apart by a gap.
    if let Some(edits) = args.get("edits").and_then(Value::as_array) {
        let mut lines: Vec<DiffLine> = Vec::new();
        for entry in edits {
            let Some(sub) = args_diff(entry) else { continue };
            if !lines.is_empty() {
                lines.push(DiffLine {
                    kind: "gap",
                    text: String::new(),
                    line: None,
                });
            }
            lines.extend(sub.lines);
        }
        return finish(lines);
    }
    // A write: the whole new file.
    if let Some(content) = args.get("content").and_then(Value::as_str) {
        return all_added(content);
    }
    None
}

/// The unified patch an ACP result's old/new text describes (`unifiedDiff`). It remains text here
/// because the chat also treats the harness's own patch as a document. Bounded by the same limits.
pub fn render_unified_diff(path: &str, old: &str, new: &str) -> String {
    let old = split_lines(old);
    let new = split_lines(new);
    let old = old.iter().take(MAX_DIFF_LINES).cloned().collect::<Vec<_>>();
    let new = new.iter().take(MAX_DIFF_LINES).cloned().collect::<Vec<_>>();
    let body = line_diff(&old, &new, None);
    let mut old_count = 0usize;
    let mut new_count = 0usize;
    let mut rows = Vec::new();
    for line in body.into_iter().take(MAX_DIFF_LINES) {
        match line.kind {
            "add" => { new_count += 1; rows.push(format!("+{}", line.text)); }
            "del" => { old_count += 1; rows.push(format!("-{}", line.text)); }
            "ctx" => { old_count += 1; new_count += 1; rows.push(format!(" {}", line.text)); }
            _ => {}
        }
    }
    let safe = path.replace(['\r', '\n'], "");
    let mut text = format!("--- a/{safe}\n+++ b/{safe}\n@@ -1,{old_count} +1,{new_count} @@\n{}", rows.join("\n"));
    if text.len() > MAX_DIFF_CHARS {
        let mut cut = MAX_DIFF_CHARS;
        while !text.is_char_boundary(cut) { cut -= 1; }
        text.truncate(cut);
    }
    text
}

/// A reported unified patch as the display's aligned lines (`parseUnified` for this module).
/// Header and count lines are structural, never invented as tool-output text.
pub fn unified_patch(text: &str) -> Option<ToolDiff> {
    let mut lines = Vec::new();
    let mut old_no = 1u32;
    let mut new_no = 1u32;
    let mut counting = false;
    for raw in text.lines() {
        if raw.starts_with("--- ") || raw.starts_with("+++ ") { continue; }
        if let Some(header) = raw.strip_prefix("@@ ") {
            let numbers = header.split_whitespace().collect::<Vec<_>>();
            old_no = numbers.first().and_then(|part| part.strip_prefix('-')).and_then(|n| n.split(',').next()).and_then(|n| n.parse().ok()).unwrap_or(old_no);
            new_no = numbers.get(1).and_then(|part| part.strip_prefix('+')).and_then(|n| n.split(',').next()).and_then(|n| n.parse().ok()).unwrap_or(new_no);
            counting = true;
            continue;
        }
        if raw.starts_with('\\') || raw.is_empty() && !counting { continue; }
        let Some(first) = raw.chars().next() else { continue };
        let body = &raw[first.len_utf8()..];
        let line = match first {
            '-' => { let line = DiffLine { kind: "del", text: body.to_string(), line: counting.then_some(old_no) }; old_no += 1; line }
            '+' => { let line = DiffLine { kind: "add", text: body.to_string(), line: counting.then_some(new_no) }; new_no += 1; line }
            ' ' | '\t' => { let line = DiffLine { kind: "ctx", text: body.to_string(), line: counting.then_some(new_no) }; old_no += 1; new_no += 1; line }
            _ => continue,
        };
        lines.push(line);
    }
    let added = lines.iter().filter(|line| line.kind == "add").count();
    let removed = lines.iter().filter(|line| line.kind == "del").count();
    ((added + removed) > 0).then_some(ToolDiff { lines, added, removed })
}

/// `result_diff` for a caller that may have no details at all (the ACP and Grok folds).
pub fn result_diff_opt(details: Option<&Value>, output: &str) -> Option<ToolDiff> { result_diff(details.unwrap_or(&Value::Null), output) }

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(a: &str, b: &str) -> Vec<(String, String)> {
        let old = split_lines(a);
        let new = split_lines(b);
        line_diff(&old, &new, None)
            .into_iter()
            .map(|line| (line.kind.to_string(), line.text))
            .collect()
    }

    #[test]
    fn a_trailing_newline_ends_the_last_line() {
        assert_eq!(split_lines("a\nb\n"), vec!["a".to_string(), "b".to_string()]);
        assert_eq!(split_lines("a\nb"), vec!["a".to_string(), "b".to_string()]);
        assert!(split_lines("").is_empty());
    }

    #[test]
    fn an_unchanged_file_has_no_diff() {
        assert!(diff_of("a\nb\n", "a\nb\n", None).is_none(), "nothing changed, nothing to draw");
    }

    #[test]
    fn an_added_line_is_an_add_between_context() {
        assert_eq!(
            texts("a\nc", "a\nb\nc"),
            vec![
                ("ctx".to_string(), "a".to_string()),
                ("add".to_string(), "b".to_string()),
                ("ctx".to_string(), "c".to_string()),
            ]
        );
    }

    #[test]
    fn a_removed_line_is_a_del_between_context() {
        assert_eq!(
            texts("a\nb\nc", "a\nc"),
            vec![
                ("ctx".to_string(), "a".to_string()),
                ("del".to_string(), "b".to_string()),
                ("ctx".to_string(), "c".to_string()),
            ]
        );
    }

    #[test]
    fn a_replacement_removes_before_it_adds() {
        assert_eq!(
            texts("a\nold\nz", "a\nnew\nz"),
            vec![
                ("ctx".to_string(), "a".to_string()),
                ("del".to_string(), "old".to_string()),
                ("add".to_string(), "new".to_string()),
                ("ctx".to_string(), "z".to_string()),
            ],
            "a reader sees what went before what arrived"
        );
    }

    #[test]
    fn numbering_counts_named_and_unnamed_rows_apart() {
        let old = split_lines("a\nold");
        let new = split_lines("a\nnew");
        // Unnamed: no row carries a line.
        assert!(line_diff(&old, &new, None).iter().all(|line| line.line.is_none()));
        // Named: context and adds count the new file, dels the old one.
        let named = line_diff(&old, &new, Some(10));
        let numbered: Vec<(String, Option<u32>)> = named
            .iter()
            .map(|line| (line.kind.to_string(), line.line))
            .collect();
        assert_eq!(
            numbered,
            vec![
                ("ctx".to_string(), Some(10)),
                ("del".to_string(), Some(11)),
                ("add".to_string(), Some(11)),
            ]
        );
    }

    #[test]
    fn a_change_past_the_cell_cap_is_removed_then_added() {
        // Each side is longer than the cap allows to align, so the middle is not walked.
        let old: Vec<String> = (0..2_100).map(|n| format!("old-{n}")).collect();
        let new: Vec<String> = (0..2_100).map(|n| format!("new-{n}")).collect();
        let diff = line_diff(&old, &new, None);
        assert_eq!(diff.len(), 4_200, "every line is shown, none aligned");
        assert!(diff[..2_100].iter().all(|line| line.kind == "del"));
        assert!(diff[2_100..].iter().all(|line| line.kind == "add"));
    }

    #[test]
    fn the_counts_are_of_the_whole_change_even_when_rows_are_dropped() {
        let old: Vec<String> = (0..1_200).map(|n| format!("old-{n}")).collect();
        let new: Vec<String> = Vec::new();
        let diff = finish(line_diff(&old, &new, None)).expect("a diff");
        assert_eq!(diff.removed, 1_200, "the stat counts them all");
        assert!(diff.lines.len() <= MAX_DIFF_LINES + 1, "the rows are bounded");
        assert_eq!(diff.lines.last().map(|line| line.kind), Some("gap"));
    }

    #[test]
    fn a_very_long_line_is_cut_and_says_so() {
        let long = "x".repeat(MAX_LINE_CHARS + 50);
        let diff = diff_of("a", &format!("a\n{long}"), None).expect("a diff");
        let added = diff.lines.iter().find(|line| line.kind == "add").unwrap();
        assert!(added.text.ends_with('…'));
        assert_eq!(utf16_len(&added.text), MAX_LINE_CHARS + 1);
    }

    #[test]
    fn folding_keeps_three_lines_either_side_of_a_change() {
        let rows: Vec<DiffLine> = (0..20)
            .map(|n| DiffLine {
                kind: if n == 10 { "add" } else { "ctx" },
                text: format!("line {n}"),
                line: None,
            })
            .collect();
        let folded = fold_context(&rows);
        let kinds: Vec<&str> = folded.iter().map(|line| line.kind).collect();
        assert_eq!(kinds.first(), Some(&"gap"), "the head folds");
        assert_eq!(kinds.last(), Some(&"gap"), "the tail folds");
        // Six unchanged rows survive: three either side of the change, and it is not one.
        assert_eq!(folded.iter().filter(|line| line.kind == "ctx").count(), 6);
        assert!(folded.iter().any(|line| line.kind == "add"));
    }

    /// The reference's own answers, generated by `tests/unit/tool-diff-fixtures.test.ts` and
    /// kept in `tests/fixtures/tool-diff/cases.json`. This is the check that the port aligns
    /// lines the way the TypeScript server does, not merely that it is self-consistent.
    #[test]
    fn the_alignment_matches_the_reference_case_for_case() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests/fixtures/tool-diff/cases.json");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("the fixture at {} must be readable: {error}", path.display())
        });
        let cases: Vec<Value> = serde_json::from_str(&text).expect("the fixture is JSON");
        assert!(!cases.is_empty(), "the fixture holds cases");
        let mut checked = 0;
        for case in &cases {
            let name = case["name"].as_str().unwrap_or("?");
            let first = case["firstLine"].as_u64().map(|n| n as u32);
            // The same inputs the generator used: the fixture carried the answers, not the
            // inputs, so they are rebuilt from the name.
            let (old, new) = inputs_for(name);
            let rows = line_diff(&split_lines(&old), &split_lines(&new), first);
            let expected: Vec<Value> = case["rows"].as_array().cloned().unwrap_or_default();
            assert_eq!(rows.len(), expected.len(), "{name}: row count");
            for (at, (row, want)) in rows.iter().zip(expected.iter()).enumerate() {
                assert_eq!(row.kind, want["kind"].as_str().unwrap_or(""), "{name}: kind at {at}");
                assert_eq!(row.text, want["text"].as_str().unwrap_or(""), "{name}: text at {at}");
                assert_eq!(
                    row.line.map(|n| n as u64),
                    want["line"].as_u64(),
                    "{name}: line at {at}"
                );
            }
            checked += 1;
        }
        assert_eq!(checked, cases.len());
    }

    /// The inputs each fixture case was generated from, by name.
    fn inputs_for(name: &str) -> (String, String) {
        match name {
            "identical" => ("a\nb\n".into(), "a\nb\n".into()),
            "add-middle" => ("a\nc".into(), "a\nb\nc".into()),
            "del-middle" => ("a\nb\nc".into(), "a\nc".into()),
            "replace" => ("a\nold\nz".into(), "a\nnew\nz".into()),
            "add-head" => ("b\nc".into(), "a\nb\nc".into()),
            "add-tail" => ("a\nb".into(), "a\nb\nc".into()),
            "del-all" => ("a\nb\nc".into(), String::new()),
            "add-all" => (String::new(), "a\nb\nc".into()),
            "interleaved" => ("1\n2\n3\n4\n5".into(), "1\nX\n3\nY\n5".into()),
            "duplicate-lines" => ("a\na\na".into(), "a\na".into()),
            "trailing-newline" => ("a\nb".into(), "a\nb\n".into()),
            "blank-lines" => ("a\n\nb".into(), "a\nb".into()),
            "long-line" => ("a".into(), format!("a\n{}", "x".repeat(450))),
            other => panic!("no inputs recorded for fixture case {other}"),
        }
    }

    #[test]
    fn an_edit_argument_becomes_its_diff() {
        let args = json!({ "path": "src/a.ts", "oldText": "a\nold\nz", "newText": "a\nnew\nz" });
        let diff = args_diff(&args).expect("a diff");
        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 1);
        let kinds: Vec<&str> = diff.lines.iter().map(|line| line.kind).collect();
        assert_eq!(kinds, vec!["ctx", "del", "add", "ctx"]);
    }

    #[test]
    fn a_write_is_every_line_added() {
        let diff = args_diff(&json!({ "path": "notes.md", "content": "one\ntwo\n" })).expect("a diff");
        assert_eq!(diff.added, 2);
        assert_eq!(diff.removed, 0);
        assert_eq!(diff.lines[0].line, Some(1));
        assert_eq!(diff.lines[1].line, Some(2));
    }

    #[test]
    fn several_edits_are_told_apart_by_a_gap() {
        let args = json!({ "edits": [
            { "oldText": "a", "newText": "b" },
            { "oldText": "c", "newText": "d" },
        ]});
        let diff = args_diff(&args).expect("a diff");
        assert_eq!(diff.added, 2);
        assert_eq!(diff.removed, 2);
        assert!(
            diff.lines.iter().any(|line| line.kind == "gap" && line.text.is_empty()),
            "the stretches are separated"
        );
    }

    #[test]
    fn a_replace_match_reads_as_old_against_new() {
        let args = json!({ "match": "old line", "replacement": "new line" });
        let diff = args_diff(&args).expect("a diff");
        assert_eq!(diff.removed, 1);
        assert_eq!(diff.added, 1);
    }

    #[test]
    fn a_call_that_changes_nothing_has_no_diff() {
        assert!(args_diff(&json!({ "path": "a.ts" })).is_none());
        assert!(args_diff(&json!({ "oldText": "same", "newText": "same" })).is_none());
        assert!(args_diff(&json!("not an object")).is_none());
        // A unified patch body is not read yet, and is not guessed at.
        assert!(args_diff(&json!({ "diff": "--- a\n+++ b\n" })).is_none());
    }

    /// The reference's answers for whole calls, generated the same way as the alignment
    /// fixture. This is what makes `args_diff` a port rather than a resemblance.
    #[test]
    fn the_argument_shapes_match_the_reference_case_for_case() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests/fixtures/tool-diff/args.json");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("the fixture at {} must be readable: {error}", path.display())
        });
        let cases: Vec<Value> = serde_json::from_str(&text).expect("the fixture is JSON");
        assert!(!cases.is_empty());
        for case in &cases {
            let name = case["name"].as_str().unwrap_or("?");
            let diff = args_diff(&case["args"]);
            let expected_rows = case["rows"].as_array();
            match (expected_rows, &diff) {
                (None, None) => {}
                (None, Some(found)) => panic!("{name}: the reference has no diff, this has {}", found.lines.len()),
                (Some(_), None) => panic!("{name}: the reference has a diff, this has none"),
                (Some(rows), Some(found)) => {
                    assert_eq!(
                        found.added,
                        case["added"].as_u64().unwrap_or(0) as usize,
                        "{name}: added"
                    );
                    assert_eq!(
                        found.removed,
                        case["removed"].as_u64().unwrap_or(0) as usize,
                        "{name}: removed"
                    );
                    assert_eq!(found.lines.len(), rows.len(), "{name}: rows");
                    for (at, (row, want)) in found.lines.iter().zip(rows.iter()).enumerate() {
                        assert_eq!(row.kind, want["kind"].as_str().unwrap_or(""), "{name}: kind {at}");
                        assert_eq!(row.text, want["text"].as_str().unwrap_or(""), "{name}: text {at}");
                        assert_eq!(row.line.map(|n| n as u64), want["line"].as_u64(), "{name}: line {at}");
                    }
                }
            }
        }
    }

    #[test]
    fn codex_begin_patch_arguments_keep_their_file_headers() {
        let args = json!({ "input": "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** Add File: b.txt\n+fresh\n*** End Patch" });
        let diff = args_diff(&args).expect("the recorded compound patch");
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert!(diff.lines.iter().any(|line| line.kind == "hunk" && line.text == "a.txt"));
        assert!(diff.lines.iter().any(|line| line.kind == "hunk" && line.text == "b.txt"));
    }

    #[test]
    fn codex_file_changes_are_numbered_hunks_per_file() {
        let changes = json!([
            { "path": "/w/a.txt", "kind": { "type": "update" }, "diff": "@@ -1 +1 @@\n-old\n+new\n" },
            { "path": "/w/b.txt", "kind": { "type": "add" }, "diff": "fresh\n" },
        ]);
        let diff = parse_file_changes(changes.as_array().unwrap()).expect("two changed files");
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert_eq!(diff.lines.iter().filter(|line| line.kind == "hunk").map(|line| line.text.as_str()).collect::<Vec<_>>(), vec!["/w/a.txt", "/w/b.txt"]);
        assert_eq!(diff.lines.iter().find(|line| line.kind == "del").unwrap().line, Some(1));
        assert!(result_diff(&json!({ "changes": changes }), "").is_some());
        assert_eq!(result_diff(&Value::Null, "{\"diff\":\"@@ -1 +1 @@\\n-a\\n+b\\n\"}").unwrap().added, 1);
    }
    #[test]
    fn a_claude_structured_patch_hunks_with_start_lines() {
        // The reference's own case: context and adds count the new file, dels the old one.
        let claude = result_diff(&json!({ "type": "update", "structuredPatch": [{ "oldStart": 5, "newStart": 5, "lines": [" a", "-b", "+c"] }] }), "The file was updated").expect("a diff");
        let numbered: Vec<(String, Option<u32>)> = claude.lines.iter().map(|line| (line.kind.to_string(), line.line)).collect();
        assert_eq!(numbered, vec![("ctx".to_string(), Some(5)), ("del".to_string(), Some(6)), ("add".to_string(), Some(6))]);
        assert_eq!((claude.added, claude.removed), (1, 1));
    }

    #[test]
    fn a_claude_structured_patch_counts_hunks_apart_by_a_gap() {
        let diff = result_diff(&json!({ "structuredPatch": [
            { "oldStart": 1, "newStart": 1, "lines": ["-a", "+b"] },
            { "oldStart": 9, "newStart": 9, "lines": [" ctx", "+d"] },
        ]}), "").expect("a diff");
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert!(diff.lines.iter().any(|line| line.kind == "gap" && line.text.is_empty()), "the hunks are separated");
        let del = diff.lines.iter().find(|line| line.kind == "del").unwrap();
        assert_eq!(del.line, Some(1));
    }

    #[test]
    fn a_claude_write_result_is_every_line_added() {
        // The reference's own case: a create with an empty patch, only the content.
        let diff = result_diff(&json!({ "type": "create", "content": "new\nfile", "structuredPatch": [] }), "").expect("a diff");
        assert_eq!((diff.added, diff.removed), (2, 0));
        assert_eq!(diff.lines[0].line, Some(1));
        assert_eq!(diff.lines[1].line, Some(2));
    }

    #[test]
    fn a_structured_patch_without_lines_claims_nothing() {
        assert!(result_diff(&json!({ "structuredPatch": [{ "oldStart": 1 }] }), "").is_none());
        assert!(result_diff(&json!({ "structuredPatch": [] }), "").is_none());
        // The hunks win over the output's own JSON, as in the reference.
        let diff = result_diff(&json!({ "structuredPatch": [{ "oldStart": 1, "newStart": 1, "lines": ["-a", "+b"] }] }), "{\"diff\":\"@@ -1 +1 @@\\n-x\\n+y\\n\"}").expect("a diff");
        assert_eq!((diff.added, diff.removed), (1, 1));
    }

    #[test]
    fn a_bounded_row_wire_shape_carries_its_numbers() {
        let diff = diff_of("a", "b", Some(1)).expect("a diff");
        let json = diff.to_json();
        assert_eq!(json["added"], 1);
        assert_eq!(json["removed"], 1);
        assert_eq!(json["lines"][0]["line"], 1);
    }
}
