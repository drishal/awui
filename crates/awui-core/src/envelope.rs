//! The hidden envelope and the memory block: machine contracts that travel inside a send and are
//! never chat content. Like TypeScript's envelope.ts, the markers are bytes only; what a contract
//! means is the caller's. Recall sends earlier notes after the person's words, so a harness that
//! names a session by its first characters still names it by those, and a slash command still
//! opens the line.
use serde_json::{Map, Value};

pub const ENVELOPE_BEGIN: &str = "<<<AWUI_BOARD_CONTROL";
pub const ENVELOPE_END: &str = "AWUI_BOARD_CONTROL";

/// The two lines every block starts with: `<memory>` alone is a tag a person can write, both
/// lines together are awui's.
pub const MEMORY_BEGIN: &str = "<memory>\nEarlier notes for context only. Current instructions take precedence. Use the memory tool for details.";
pub const MEMORY_END: &str = "</memory>";

/// What a settled answer leaves visible: a message that is exactly one envelope carries no
/// showable text, and any other message is shown whole.
pub fn visible_of_envelope(text: &str) -> String {
    let trimmed = text.trim();
    if !trimmed.starts_with(ENVELOPE_BEGIN) {
        return text.to_string();
    }
    // Search after the begin marker: the end's bytes are inside the begin's.
    match trimmed[ENVELOPE_BEGIN.len()..].find(ENVELOPE_END) {
        None => text.to_string(),
        Some(at) => trimmed[ENVELOPE_BEGIN.len() + at + ENVELOPE_END.len()..].trim().to_string(),
    }
}

/// The block a sent prompt carries, or None.
pub fn memory_block_of(text: &str) -> Option<String> {
    let at = text.find(MEMORY_BEGIN)?;
    match text[at..].find(MEMORY_END) {
        None => Some(text[at..].to_string()),
        Some(end) => Some(text[at..at + end + MEMORY_END.len()].to_string()),
    }
}

/// A prompt as the person wrote it: without the envelope before it and without the recalled
/// notes after it.
pub fn visible_of_prompt(text: &str) -> String {
    let visible = visible_of_envelope(text);
    match memory_block_of(&visible) {
        None => visible,
        Some(block) => visible.replacen(&block, "", 1).trim_end().to_string(),
    }
}

/// A stored title without recalled notes. A harness makes one from the prompt's first
/// characters, often with its line breaks folded, so the block can be cut anywhere: whatever
/// tail is a start of the block goes, from `<mem` on.
pub fn title_without_memory(title: &str) -> String {
    let Some(at) = title.rfind("<mem") else { return title.to_string() };
    let tail = title[at..].split_whitespace().collect::<Vec<_>>().join(" ");
    let tail = if let Some(stripped) = tail.strip_suffix('…') {
        stripped.trim_end().to_string()
    } else if let Some(stripped) = tail.strip_suffix("...") {
        stripped.trim_end().to_string()
    } else {
        tail
    };
    let begin = MEMORY_BEGIN.replacen('\n', " ", 1);
    if begin.starts_with(&tail) || tail.starts_with(&begin) {
        title[..at].trim_end().to_string()
    } else {
        title.to_string()
    }
}

/// `visible_items` over a shared, cached transcript: copied only when a prompt in it hides something.
pub fn visible_shared(items: std::sync::Arc<Vec<Value>>) -> std::sync::Arc<Vec<Value>> {
    let hides = |item: &Value| item["kind"] == "user" && item["text"].as_str().is_some_and(|text| text.contains(MEMORY_BEGIN) || text.contains(ENVELOPE_BEGIN));
    if items.iter().any(hides) { std::sync::Arc::new(visible_items(items.to_vec())) } else { items }
}

/// A stored transcript's items with each prompt as the person wrote it, for a reader that opens
/// no chat.
pub fn visible_items(items: Vec<Value>) -> Vec<Value> {
    items
        .into_iter()
        .map(|item| {
            let is_user = item.get("kind").and_then(Value::as_str) == Some("user");
            let Some(text) = item.get("text").and_then(Value::as_str) else { return item };
            if !is_user {
                return item;
            }
            let visible = visible_of_prompt(text);
            if visible == text {
                return item;
            }
            let mut object: Map<String, Value> = match item {
                Value::Object(map) => map,
                other => return other,
            };
            object.insert("text".into(), Value::String(visible));
            Value::Object(object)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn block_comes_off_a_prompt_and_a_tag_the_person_wrote_stays() {
        let block = format!("{MEMORY_BEGIN}\n- a note\n{MEMORY_END}");
        assert_eq!(visible_of_prompt(&format!("fix it\n\n{block}")), "fix it");
        assert_eq!(visible_of_prompt("what does <memory> mean in $& html </memory>"), "what does <memory> mean in $& html </memory>");
        assert!(memory_block_of("plain").is_none());
    }

    #[test]
    fn block_comes_off_a_title_wherever_the_harness_cut_it_folded_or_not() {
        let block = format!("{MEMORY_BEGIN}\n- a note\n{MEMORY_END}");
        let full = format!("fix the build\n\n{block}");
        let start = "fix the build\n\n<mem".len();
        for n in start..=full.len() {
            if !full.is_char_boundary(n) {
                continue;
            }
            assert_eq!(title_without_memory(&full[..n]), "fix the build", "cut at {n}");
            let folded = format!("{}…", full[..n].split_whitespace().collect::<Vec<_>>().join(" "));
            assert_eq!(title_without_memory(&folded), "fix the build", "folded cut at {n}");
        }
        assert_eq!(title_without_memory("explain the <memory> element"), "explain the <memory> element");
        assert_eq!(title_without_memory("a <memo> tag"), "a <memo> tag");
    }

    #[test]
    fn visible_items_strip_only_user_prompts() {
        let block = format!("{MEMORY_BEGIN}\n- a note\n{MEMORY_END}");
        let items = visible_items(vec![
            json!({"kind":"user","id":"u1","text":format!("which palette\n\n{block}")}),
            json!({"kind":"assistant","id":"a1","text":format!("assistant {block}")}),
            json!({"kind":"notice","id":"n1","text":"notice"}),
        ]);
        assert_eq!(items[0]["text"], "which palette");
        assert_eq!(items[1]["text"], format!("assistant {block}"));
        assert_eq!(items[2]["text"], "notice");
    }

    #[test]
    fn envelope_visibility_matches_the_reference() {
        assert_eq!(visible_of_envelope("<<<AWUI_BOARD_CONTROL\n{\"a\":1}\nAWUI_BOARD_CONTROL\nhello"), "hello");
        assert_eq!(visible_of_envelope("plain words"), "plain words");
    }

    #[test]
    fn utf8_prompts_are_never_split_inside_a_character() {
        let block = format!("{MEMORY_BEGIN}\n- 日本語のメモ\n{MEMORY_END}");
        let prompt = format!("日本語の質問\n\n{block}");
        assert_eq!(visible_of_prompt(&prompt), "日本語の質問");
        let full = format!("日本語のタイトル\n\n{block}");
        for n in "日本語のタイトル\n\n<mem".len()..=full.len() {
            if !full.is_char_boundary(n) {
                continue;
            }
            assert_eq!(title_without_memory(&full[..n]), "日本語のタイトル");
        }
    }
}
