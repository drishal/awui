//! `src/web/chapters.ts`: the transcript's genuine prompt turns as navigation, without a second summary or invented headings.
//! Each chapter derives its plain-text label from the first useful prompt line; only an unanswered request or the last
//! prompted turn's bad ending adds a mark. A failed call is ordinary work, not a chapter state.

use crate::{turns::{Turn, TurnEnding}, working_phase::waiting_on_you};
use serde::{Deserialize, Serialize};

/// The one small state shown beside a chapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterMark {
    pub kind: String,
    pub text: String,
}

/// A prompt's ordinal in the full transcript and its navigation label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub id: String,
    pub ordinal: usize,
    pub label: String,
    pub mark: Option<ChapterMark>,
}

const MAX_CHAPTERS: usize = 80;
const LABEL_MAX: usize = 80;

/// Use a nonblank, unquoted line when possible. Markdown emphasis is stripped because the outline is plain text.
fn chapter_label(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let line = lines.iter().find(|line| !line.trim().is_empty() && !line.trim_start().starts_with('>'))
        .or_else(|| lines.iter().find(|line| !line.trim().is_empty())).copied().unwrap_or("");
    let mut markers_removed = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' => {}
            '*' if chars.peek() == Some(&'*') => { chars.next(); }
            '_' if chars.peek() == Some(&'_') => { chars.next(); }
            _ => markers_removed.push(c),
        }
    }
    let flat = markers_removed.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() { return "Untitled request".into(); }
    truncate_label(&flat)
}

/// JavaScript's 80-code-unit title cap leaves one unit for its single-character ellipsis.
fn truncate_label(text: &str) -> String {
    if text.encode_utf16().count() <= LABEL_MAX { return text.into(); }
    let mut units = 0;
    let mut end = 0;
    for (at, c) in text.char_indices() {
        if units + c.len_utf16() >= LABEL_MAX { break; }
        units += c.len_utf16();
        end = at + c.len_utf8();
    }
    format!("{}…", &text[..end])
}

/// A later prompt means the person has already acted on an earlier turn's ending, so only the last one carries it.
fn ended_mark(turn: &Turn) -> Option<ChapterMark> {
    match turn.ending.as_ref()? {
        TurnEnding::Error { reason } => Some(ChapterMark { kind: "error".into(), text: format!("Stopped: {reason}") }),
        TurnEnding::Stopped { reason } => Some(ChapterMark { kind: "stopped".into(), text: if reason == "Stopped" { "Stopped".into() } else { format!("Stopped: {reason}") } }),
    }
}

/// The most recent 80 prompted turns, with ordinals retained from the full transcript.
pub fn chapters(turns: &[Turn]) -> Vec<Chapter> {
    let prompted: Vec<&Turn> = turns.iter().filter(|turn| turn.prompt.is_some()).collect();
    let last_id = prompted.last().map(|turn| turn.id.as_str());
    let chapters: Vec<Chapter> = prompted.iter().enumerate().map(|(i, turn)| {
        let mark = if waiting_on_you(turn) {
            Some(ChapterMark { kind: "waiting".into(), text: "Waiting for you".into() })
        } else if Some(turn.id.as_str()) == last_id { ended_mark(turn) } else { None };
        Chapter { id: turn.id.clone(), ordinal: i + 1, label: chapter_label(&turn.prompt.as_ref().map_or("", |prompt| prompt.text.as_str())), mark }
    }).collect();
    chapters[chapters.len().saturating_sub(MAX_CHAPTERS)..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{build_turns, ChatItem, ChatStatus};
    use serde_json::{json, Value};

    fn item(value: Value) -> ChatItem { serde_json::from_value(value).unwrap() }
    fn user(id: &str, text: &str) -> ChatItem { item(json!({"kind": "user", "id": id, "text": text})) }
    fn answer(text: &str, error: Option<&str>) -> ChatItem { item(json!({"kind": "assistant", "id": "a", "text": text, "thinking": "", "streaming": false, "error": error})) }
    fn tool(status: &str) -> ChatItem { item(json!({"kind": "tool", "id": "t1", "name": "read", "args": "", "status": status, "output": "", "truncated": false, "category": "read", "summary": "", "paths": []})) }
    fn request() -> ChatItem { item(json!({"kind": "request", "id": "r1", "request": {"id": "perm-1", "kind": "confirm", "title": "Allow edit?", "createdAt": 1}})) }
    fn turns(items: Vec<ChatItem>) -> Vec<Turn> { build_turns(vec![user("u1", "go")].into_iter().chain(items).collect(), ChatStatus::Idle, None) }
    fn labels(items: Vec<ChatItem>) -> Vec<String> { chapters(&turns(items)).into_iter().map(|chapter| chapter.label).collect() }

    #[test]
    fn genuine_prompts_get_their_true_ordinals_and_labels() {
        let list = chapters(&build_turns(vec![user("u1", "Fix the failing checkout test"), tool("done"), user("u2", "Now run the whole suite")], ChatStatus::Idle, None));
        assert_eq!(list.iter().map(|chapter| chapter.ordinal).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(list.iter().map(|chapter| chapter.id.as_str()).collect::<Vec<_>>(), ["u1", "u2"]);
        assert_eq!(list.iter().map(|chapter| chapter.label.as_str()).collect::<Vec<_>>(), ["Fix the failing checkout test", "Now run the whole suite"]);
        assert_eq!(chapters(&[]), []);
    }

    #[test]
    fn titles_prefer_unquoted_lines_and_remove_markers() {
        assert_eq!(labels(Vec::new()), ["go"]);
        let list = chapters(&build_turns(vec![user("u1", "> earlier reply\n**Fix** the `loop` in checkout"), user("u2", "   \n  \nsecond one")], ChatStatus::Idle, None));
        assert_eq!(list.iter().map(|chapter| chapter.label.as_str()).collect::<Vec<_>>(), ["Fix the loop in checkout", "second one"]);
        assert_eq!(labels(vec![user("u2", "   ")]), ["go", "Untitled request"]);
        let long = chapters(&build_turns(vec![user("u", "x".repeat(200).as_str())], ChatStatus::Idle, None));
        assert_eq!(long[0].label.encode_utf16().count(), 80);
        assert!(long[0].label.ends_with('…'));
        // Rust keeps whole scalar values. JavaScript's UTF-16 slice can split a surrogate pair, which has no valid UTF-8 equivalent.
        assert_eq!(chapters(&build_turns(vec![user("u", "\u{1f600}".repeat(100).as_str())], ChatStatus::Idle, None))[0].label.encode_utf16().count(), 79);
    }

    #[test]
    fn failed_tools_and_ordinary_answers_have_no_mark() {
        assert_eq!(chapters(&turns(vec![tool("error"), answer("fixed it", None)]))[0].mark, None);
        assert_eq!(chapters(&turns(vec![tool("error")]))[0].mark, None);
        assert_eq!(chapters(&build_turns(vec![user("u", "go"), tool("running")], ChatStatus::Running, None))[0].mark, None);
        assert_eq!(chapters(&turns(vec![answer("done", None)]))[0].mark, None);
        assert_eq!(chapters(&turns(vec![tool("done")]))[0].mark, None);
    }

    #[test]
    fn waiting_applies_either_live_or_settled() {
        for status in [ChatStatus::Running, ChatStatus::Idle] {
            assert_eq!(chapters(&build_turns(vec![user("u", "go"), request()], status, None))[0].mark, Some(ChapterMark { kind: "waiting".into(), text: "Waiting for you".into() }));
        }
    }

    #[test]
    fn failures_and_stops_mark_only_the_last_prompt() {
        let failed = chapters(&turns(vec![answer("", Some("Provider refused\nthe request"))]));
        assert_eq!(failed[0].mark, Some(ChapterMark { kind: "error".into(), text: "Stopped: Provider refused".into() }));
        let notice = chapters(&turns(vec![item(json!({"kind": "notice", "id": "n", "level": "error", "text": "stream dropped"}))]));
        assert_eq!(notice[0].mark, Some(ChapterMark { kind: "error".into(), text: "Stopped: stream dropped".into() }));
        let stopped = chapters(&build_turns(vec![user("u", "go"), answer("Stopped", Some("Stopped"))], ChatStatus::Idle, None));
        assert_eq!(stopped[0].mark, Some(ChapterMark { kind: "stopped".into(), text: "Stopped".into() }));
        let continued = chapters(&build_turns(vec![user("u1", "go"), answer("Stopped", Some("Stopped")), user("u2", "continue"), answer("carried on", None)], ChatStatus::Idle, None));
        assert_eq!(continued[0].mark, None);
        assert_eq!(continued[1].mark, None);
    }

    #[test]
    fn keeps_the_last_eighty_without_renumbering() {
        let list = chapters(&build_turns((1..=85).map(|i| user(&format!("u{i}"), &format!("prompt {i}"))).collect(), ChatStatus::Idle, None));
        assert_eq!(list.len(), 80);
        assert_eq!(list[0].ordinal, 6);
        assert_eq!(list[0].label, "prompt 6");
        assert_eq!(list[79].ordinal, 85);
        assert_eq!(list[79].label, "prompt 85");
    }
}
