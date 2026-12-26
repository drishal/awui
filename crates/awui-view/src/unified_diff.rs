//! Shared unified-diff normalization (`src/shared/unified-diff.ts`). The browser and server agree on one
//! bounded `ToolDiff` shape; GitHub patches and harness patches use the same rules. Binary payloads are
//! removed without being copied into a rendered diff.

use crate::strings::{utf16_len, utf16_slice};
use serde::{Deserialize, Serialize};

const MAX_DIFF_LINES: usize = 800;
const MAX_DIFF_CHARS: usize = 40_000;
const MAX_LINE_CHARS: usize = 400;

/// One line of a tool's diff. `line` is its file number: new side for add/ctx, old for del.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffKind { Add, Del, Ctx, Hunk, Gap }
/// A bounded patch and its unbounded original change counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDiff { pub lines: Vec<DiffLine>, pub added: usize, pub removed: usize }
impl DiffLine {
    pub(crate) fn new(kind: DiffKind, text: impl Into<String>) -> Self { Self { kind, text: text.into(), line: None } }
}

fn finish(lines: Vec<DiffLine>) -> Option<ToolDiff> {
    let added = lines.iter().filter(|line| line.kind == DiffKind::Add).count();
    let removed = lines.iter().filter(|line| line.kind == DiffKind::Del).count();
    if added + removed == 0 { return None; }
    let mut kept = Vec::new();
    let mut chars = 0;
    for mut line in lines.iter().cloned() {
        if kept.len() >= MAX_DIFF_LINES || chars > MAX_DIFF_CHARS { break; }
        if utf16_len(&line.text) > MAX_LINE_CHARS {
            line.text = format!("{}…", utf16_slice(&line.text, 0, MAX_LINE_CHARS));
        }
        chars += utf16_len(&line.text);
        kept.push(line);
    }
    let more = lines.len() - kept.len();
    if more > 0 { kept.push(DiffLine::new(DiffKind::Gap, format!("{more} more line{}", if more == 1 { "" } else { "s" }))); }
    Some(ToolDiff { lines: kept, added, removed })
}

/// Apply the binary patch pattern at line starts. The payload run has no spaces; importantly, it may end
/// before a line's newline, so `literal` in `literal 2` is consumed even when the rest of that row stays.
fn patch_body(text: &str) -> String {
    let marker_end = |rest: &str| {
        if rest.starts_with("GIT binary patch\n") { return Some(17); }
        for prefix in ["literal ", "delta "] {
            if let Some(tail) = rest.strip_prefix(prefix) {
                let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 && tail.as_bytes().get(digits) == Some(&b'\n') { return Some(prefix.len() + digits + 1); }
            }
        }
        None
    };
    let mut out = String::new();
    let mut copied = 0;
    let mut at = 0;
    while at < text.len() {
        let Some(end) = marker_end(&text[at..]) else {
            at = text[at..].find('\n').map_or(text.len(), |newline| at + newline + 1);
            continue;
        };
        out.push_str(&text[copied..at]);
        at += end;
        // Payload characters are all ASCII, matching the pattern's explicit character class.
        while at < text.len() {
            let start = at;
            while text.as_bytes().get(at).is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')) { at += 1; }
            if text.as_bytes().get(at) == Some(&b'\n') { at += 1; }
            if at == start { break; }
        }
        copied = at;
    }
    out.push_str(&text[copied..]);
    out
}

fn hunk(line: &str) -> Option<(u64, u64, Option<&str>)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(' ')?;
    let new = rest.strip_prefix('+')?;
    let (new, after) = new.split_once(' ')?;
    let description = after.strip_prefix("@@")?.strip_prefix(' ');
    let old_start = old.split(',').next()?.parse().ok()?;
    let new_start = new.split(',').next()?.parse().ok()?;
    Some((old_start, new_start, if description.is_some_and(|text| text.is_empty()) { None } else { description }))
}

/// A unified diff (`@@ -a,b +c,d @@` hunks); file headers dropped.
pub fn parse_unified(text: &str) -> Option<ToolDiff> {
    let mut out = Vec::new();
    let mut old_no = None;
    let mut new_no = None;
    for line in patch_body(text).split('\n') {
        if line.starts_with("--- ") || line.starts_with("+++ ") || line.starts_with("diff --git") || line.starts_with("index ") || line.starts_with("new file mode") || line.starts_with("deleted file mode") { continue; }
        if let Some((old, new, description)) = hunk(line) {
            if !out.is_empty() { out.push(DiffLine::new(DiffKind::Gap, "")); }
            old_no = Some(old);
            new_no = Some(new);
            if let Some(description) = description { out.push(DiffLine::new(DiffKind::Hunk, description)); }
            continue;
        }
        if line.starts_with("@@") {
            out.push(DiffLine::new(DiffKind::Hunk, line.strip_prefix("@@").unwrap().trim_start_matches(' ')));
            continue;
        }
        let sign = line.chars().next();
        let body = &line[sign.map_or(0, char::len_utf8)..];
        match sign {
            Some('+') => {
                let mut diff = DiffLine::new(DiffKind::Add, body);
                if let Some(number) = new_no.as_mut() { diff.line = Some(*number); *number += 1; }
                out.push(diff);
            }
            Some('-') => {
                let mut diff = DiffLine::new(DiffKind::Del, body);
                if let Some(number) = old_no.as_mut() { diff.line = Some(*number); *number += 1; }
                out.push(diff);
            }
            Some(' ') => {
                let mut diff = DiffLine::new(DiffKind::Ctx, body);
                diff.line = new_no;
                if let Some(number) = old_no.as_mut() { *number += 1; }
                if let Some(number) = new_no.as_mut() { *number += 1; }
                out.push(diff);
            }
            _ if line == "\\ No newline at end of file" || line.is_empty() => {}
            _ if line.starts_with("*** ") => {
                for action in ["Update", "Add", "Delete"] {
                    if let Some(file) = line.strip_prefix(&format!("*** {action} File: ")) {
                        if !file.is_empty() { out.push(DiffLine::new(DiffKind::Hunk, file)); }
                    }
                }
            }
            _ => {}
        }
    }
    finish(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(diff: &ToolDiff) -> Vec<String> {
        diff.lines.iter().map(|line| format!("{}{}|{}", match line.kind { DiffKind::Add => '+', DiffKind::Del => '-', DiffKind::Ctx => ' ', DiffKind::Hunk => '@', DiffKind::Gap => '~' }, line.line.map_or(String::new(), |n| n.to_string()), line.text)).collect()
    }

    #[test]
    fn reads_hunks_and_keeps_their_line_numbers() {
        let diff = parse_unified("--- a/f\n+++ b/f\n@@ -3,3 +3,4 @@ fn main\n keep\n-old\n+new\n+more\n tail\n").unwrap();
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert_eq!(shape(&diff), ["@|fn main", " 3|keep", "-4|old", "+4|new", "+5|more", " 6|tail"]);
    }

    #[test]
    fn reads_file_actions_and_nonstandard_hunks_without_inventing_numbers() {
        let diff = parse_unified("*** Update File: src/a.ts\n@@ custom hunk\n-old\n+new\n").unwrap();
        assert_eq!(shape(&diff), ["@|src/a.ts", "@|custom hunk", "-|old", "+|new"]);
    }

    #[test]
    fn removes_only_encoded_rows_directly_under_a_binary_marker() {
        let diff = parse_unified("--- a/f\n+++ b/f\nGIT binary patch\nliteral 2\n+Zm9v\n-YmFy\nliteral 0\n@@ -1 +1 @@\n-a\n+b\n").unwrap();
        assert_eq!(shape(&diff), [" |2", "+|Zm9v", "-|YmFy", "~|", "-1|a", "+1|b"]);
    }

    #[test]
    fn returns_none_when_no_line_was_added_or_removed() {
        assert_eq!(parse_unified(""), None);
        assert_eq!(parse_unified("keep\n context line\n"), None);
    }

    #[test]
    fn keeps_lines_and_characters_bounded_in_utf16_units() {
        let long = format!("@@ -1 +1 @@\n-a\n+{}", "x".repeat(401));
        let diff = parse_unified(&long).unwrap();
        assert_eq!(utf16_len(&diff.lines[1].text), 401);
        assert!(diff.lines[1].text.ends_with('…'));
        let lines = (0..805).map(|n| format!("+line {n}\n")).collect::<String>();
        let diff = parse_unified(&format!("@@ -1,0 +1,805 @@\n{lines}")).unwrap();
        assert_eq!(diff.added, 805);
        assert_eq!(diff.lines.len(), 801);
        assert_eq!(diff.lines.last().unwrap().text, "5 more lines");
    }
}
