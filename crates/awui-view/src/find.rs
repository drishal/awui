//! Find in chat, ported from `src/web/find.ts`: nonoverlapping offsets, one-line snippets, turn matches, and folds to open.
//! Match positions are UTF-16 code-unit offsets, so a host can hand them to JavaScript without conversion. A snippet's
//! slice snaps to a whole scalar if its requested radius bisects a surrogate pair; Rust strings cannot hold the JS half-pair.
//! `find_turns` and `folds_to_open` accept the tool sentence's three presented fields; no callback, DOM, or tool output parser is needed.

use crate::turns::{ChatItem, ToolItem, Turn};
use serde::{Deserialize, Serialize};

/// All nonoverlapping case-insensitive occurrences, with UTF-16 indices into the original string.
pub fn find_offsets(haystack: &str, needle: &str) -> Vec<usize> {
    let query = needle.to_lowercase();
    if query.is_empty() { return Vec::new(); }
    let lowered = haystack.to_lowercase();
    // Each lowercased scalar remembers its source's byte and UTF-16 length. This is needed when case folding expands one scalar.
    let mut origins = Vec::new();
    let mut utf16 = 0;
    for (byte, c) in haystack.char_indices() {
        let origin = (byte, utf16);
        utf16 += c.len_utf16();
        origins.extend(std::iter::repeat_n(origin, c.to_lowercase().count()));
    }
    let mut out = Vec::new();
    let mut from = 0;
    while from <= lowered.len() {
        let Some(relative) = lowered[from..].find(&query) else { break; };
        let byte = from + relative;
        let char = lowered[..byte].chars().count();
        if let Some((_, source_utf16)) = origins.get(char) { out.push(*source_utf16); }
        from = byte + query.len();
    }
    out
}

/// Byte ranges of every occurrence, for a paint-only mark on drawn text: Rune's `TextHighlight` takes
/// UTF-8 bytes of the string it highlights, while `find_offsets` gives the UTF-16 units a browser's
/// `Range` takes. A range always snaps to whole scalars, so a highlight never holds half a surrogate pair.
pub fn find_byte_ranges(haystack: &str, needle: &str) -> Vec<std::ops::Range<usize>> {
    find_offsets(haystack, needle).into_iter().map(|at| {
        let end = at + needle.encode_utf16().count();
        byte_at_utf16(haystack, at)..byte_at_utf16(haystack, end)
    }).collect()
}

/// One line around the first match, with at most `radius` UTF-16 units either side.
pub fn find_snippet(text: &str, needle: &str, radius: usize) -> String {
    let Some(at) = find_offsets(text, needle).first().copied() else { return String::new(); };
    let needle_len = needle.encode_utf16().count();
    let at_end = at + needle_len;
    let line_start = byte_at_utf16(text, at);
    let line_start = text[..line_start].rfind('\n').map_or(0, |index| index + 1);
    let line_start_utf16 = text[..line_start].encode_utf16().count();
    let end_byte = byte_at_utf16(text, at_end);
    let line_end = text[end_byte..].find('\n').map_or(text.len(), |index| end_byte + index);
    let line_end_utf16 = text[..line_end].encode_utf16().count();
    let from = line_start_utf16.max(at.saturating_sub(radius));
    let to = line_end_utf16.min(at_end + radius);
    let flat = strip_markers(&crate::session_groups::flatten_whitespace(slice_utf16(text, from, to)));
    format!("{}{}{}", if from > line_start_utf16 { "…" } else { "" }, flat.trim(), if to < line_end_utf16 { "…" } else { "" })
}

fn byte_at_utf16(text: &str, wanted: usize) -> usize {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        if wanted <= units { return index; }
        if wanted < units + c.len_utf16() { return index + c.len_utf8(); }
        units += c.len_utf16();
    }
    text.len()
}

fn slice_utf16(text: &str, from: usize, to: usize) -> &str {
    let start = byte_at_utf16(text, from);
    let end = byte_at_utf16(text, to);
    &text[start..end]
}

fn strip_markers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '`' { continue; }
        if matches!(c, '*' | '_') && chars.peek() == Some(&c) { chars.next(); continue; }
        out.push(c);
    }
    out
}

/// What a call draws as plain text, from the shared row wording.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ToolSentence {
    pub text: String,
    #[serde(default)]
    pub facts: Vec<String>,
    pub error: Option<String>,
}

/// A turn match and the text shown around it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnMatch {
    pub index: usize,
    pub turn_id: String,
    pub count: usize,
    /// How many matches sit in the prompt or answer; the rest are in folded work.
    pub visible: usize,
    pub snippet: String,
    pub in_work: bool,
}

fn process_text(turn: &Turn, tool: &impl Fn(&ToolItem) -> ToolSentence) -> String {
    let mut parts = Vec::new();
    for item in turn.process.iter().chain(&turn.work_after) {
        match item {
            ChatItem::Assistant(item) => { parts.push(item.text.clone()); parts.push(item.thinking.clone()); }
            ChatItem::Tool(item) => {
                let sentence = tool(item);
                parts.push(sentence.text);
                parts.push(sentence.facts.join(" "));
                parts.push(sentence.error.unwrap_or_default());
            }
            ChatItem::Notice(item) => parts.push(item.text.clone()),
            _ => {}
        }
    }
    if let Some(answer) = &turn.answer {
        if !answer.thinking.is_empty() { parts.push(answer.thinking.clone()); }
    }
    parts.join("\n")
}

/// Match turns against their visible prompt and answer, and the presented folded-work text.
pub fn find_turns(turns: &[Turn], query: &str, radius: usize, tool: impl Fn(&ToolItem) -> ToolSentence) -> Vec<TurnMatch> {
    if query.trim().is_empty() { return Vec::new(); }
    let mut out = Vec::new();
    for (index, turn) in turns.iter().enumerate() {
        let visible = format!("{}\n{}", turn.prompt.as_ref().map_or("", |prompt| prompt.text.as_str()), turn.answer.as_ref().map_or("", |answer| answer.text.as_str()));
        let work = process_text(turn, &tool);
        let in_visible = find_offsets(&visible, query).len();
        let in_work = find_offsets(&work, query).len();
        if in_visible + in_work == 0 { continue; }
        out.push(TurnMatch { index, turn_id: turn.id.clone(), count: in_visible + in_work, visible: in_visible, snippet: find_snippet(if in_visible > 0 { &visible } else { &work }, query, radius), in_work: in_visible == 0 });
    }
    out
}

/// Prompt turns with a match in folded work.
pub fn folds_to_open(turns: &[Turn], query: &str, tool: impl Fn(&ToolItem) -> ToolSentence) -> Vec<String> {
    if query.trim().is_empty() { return Vec::new(); }
    turns.iter().filter(|turn| turn.prompt.is_some() && !find_offsets(&process_text(turn, &tool), query).is_empty()).map(|turn| turn.id.clone()).collect()
}

/// Step through matches, wrapping at either end. No matches gives -1.
pub fn step_match(current: f64, count: f64, step: i64) -> f64 {
    if count == 0.0 { return -1.0; }
    if current < 0.0 { return if step == 1 { 0.0 } else { count - 1.0 }; }
    (current + step as f64 + count) % count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{build_turns, ChatStatus};
    use serde_json::json;

    fn user(id: &str, text: &str) -> ChatItem { serde_json::from_value(json!({"kind": "user", "id": id, "text": text})).unwrap() }
    fn answer(id: &str, text: &str) -> ChatItem { serde_json::from_value(json!({"kind": "assistant", "id": id, "text": text, "thinking": "", "streaming": false})).unwrap() }
    fn read(id: &str, path: &str) -> ChatItem { serde_json::from_value(json!({"kind": "tool", "id": id, "name": "read", "args": "", "status": "done", "output": "", "truncated": false, "category": "read", "summary": path, "paths": [path]})).unwrap() }
    fn tool_row(item: &ToolItem) -> ToolSentence {
        let text = format!("Read {}", crate::words::relative_path(&item.summary, ""));
        ToolSentence { text, facts: vec![], error: None }
    }

    #[test]
    fn finds_every_occurrence_without_case_and_does_not_overlap() {
        assert_eq!(find_offsets("Echo echo ECHO", "echo"), [0, 5, 10]);
        assert_eq!(find_offsets("aaaa", "aa"), [0, 2]);
        assert_eq!(find_offsets("hello 😀 world", "WORLD"), [9]);
        assert_eq!(find_offsets("hello 😀 world", "😀"), [6]);
        assert!(find_offsets("abc", "").is_empty());
    }

    #[test]
    fn wraps_match_navigation_in_both_directions() {
        assert_eq!(step_match(-1.0, 3.0, 1), 0.0);
        assert_eq!(step_match(2.0, 3.0, 1), 0.0);
        assert_eq!(step_match(0.0, 3.0, -1), 2.0);
        assert_eq!(step_match(0.0, 0.0, 1), -1.0);
    }

    #[test]
    fn byte_ranges_reach_the_drawn_text_a_native_highlight_paints() {
        assert_eq!(find_byte_ranges("Echo echo ECHO", "echo"), [0..4, 5..9, 10..14]);
        // UTF-16 units are not bytes: an emoji ahead of the match moves it by four bytes, not two.
        let text = "😀 punct needle here";
        assert_eq!(find_offsets(text, "needle"), [9]);
        assert_eq!(find_byte_ranges(text, "needle"), [11..17]);
        assert_eq!(&text[11..17], "needle");
        // A case-folded scalar keeps whole bytes: İ lowercases to two scalars and its range still covers one char.
        let dotted = "İstanbul";
        assert_eq!(find_byte_ranges(dotted, "İ"), [0..2]);
        assert_eq!(find_byte_ranges(dotted, "i"), [0..2]);
        assert_eq!(&dotted[0..2], "İ");
        assert_eq!(find_byte_ranges("aaaa", "aa"), [0..2, 2..4]);
        assert!(find_byte_ranges("abc", "").is_empty());
        assert!(find_byte_ranges("abc", "zz").is_empty());
    }

    #[test]
    fn bounds_a_snippet_by_its_line_radius_and_markdown() {
        assert_eq!(find_snippet(&format!("{}needle{}", "a".repeat(100), "b".repeat(100)), "needle", 5), "…aaaaaneedlebbbbb…");
        assert_eq!(find_snippet("read src/a.ts\nedit src/needle.ts done\nread src/b.ts", "needle", 30), "edit src/needle.ts done");
        assert_eq!(find_snippet(" **the** `needle` ", "NEEDLE", 36), "the needle");
        assert_eq!(find_snippet("no match", "needle", 36), "");
        assert_eq!(find_offsets("😀 punct needle here", "needle"), [9]);
        assert_eq!(find_snippet("😀 punct needle here", "needle", 13), "😀 punct needle here");
        assert_eq!(find_snippet("😀 punct needle here", "needle", 5), "…unct needle here");
    }

    #[test]
    fn lists_turn_matches_and_opens_only_prompt_folds() {
        let items = vec![user("u1", "go"), read("t1", "src/needle.ts"), answer("a1", "done"), user("u2", "find the Needle please"), answer("a2", "the needle is in src and the other needle is not"), user("u3", "unrelated"), answer("a3", "nothing")];
        let turns = build_turns(items, ChatStatus::Idle, None);
        let found = find_turns(&turns, "NEEDLE", 36, tool_row);
        assert_eq!(found.iter().map(|found| (found.index, found.count, found.visible, found.in_work)).collect::<Vec<_>>(), [(0, 1, 0, true), (1, 3, 3, false)]);
        assert!(found[1].snippet.contains("Needle"));
        assert_eq!(folds_to_open(&turns, "NEEDLE", tool_row), ["u1"]);
        assert!(find_turns(&turns, "  ", 36, tool_row).is_empty());
    }
}
