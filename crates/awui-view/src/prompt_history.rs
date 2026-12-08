//! Terminal-style prompt recall in the composer, ported from `src/web/prompt-history.ts`.
//! Up in an empty composer walks back through this chat's sent prompts; Down walks forward and,
//! past the newest, empties the box again. Typing into a recalled prompt makes it a draft and
//! ends the walk. Carets use the browser's UTF-16 code-unit indices.

use awui_client::ChatItem;
use serde::{Deserialize, Serialize};

use crate::strings::{trim_js, utf16_slice};

/// This chat's prompts, newest first, a prompt sent twice in a row once (`sentPrompts`).
pub fn sent_prompts(items: &[ChatItem]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items.iter().rev() {
        let ChatItem::User(item) = item else { continue };
        let text = trim_js(&item.text).to_string();
        if !text.is_empty() && out.last() != Some(&text) { out.push(text); }
    }
    out
}

/// The recalled prompt on show: its place in `sent_prompts` and its text as recalled (`Recall`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recall {
    pub index: usize,
    pub text: String,
}

/// What Up or Down does to the composer (`{recall, text}` in the web).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecallStep {
    pub recall: Option<Recall>,
    pub text: String,
}

/// Handle Up or Down, or return `None` to leave the key to the textarea (`recallStep`).
/// Both `value` and `caret` describe the text before the key is applied.
pub fn recall_step(prompts: &[String], recall: Option<&Recall>, up: bool, value: &str, caret: usize) -> Option<RecallStep> {
    let walking = recall.is_some_and(|recall| value == recall.text);
    if !walking && !value.is_empty() { return None; }
    // Inside a recalled prompt of several lines, arrows move the caret until it reaches the edge.
    let length = crate::strings::utf16_len(value);
    let before = utf16_slice(value, 0, caret);
    let after = utf16_slice(value, caret, length);
    if up && before.contains('\n') || !up && after.contains('\n') { return None; }
    let at = match recall { Some(recall) if walking => Some(recall.index), _ => None };
    if up {
        let next = at.map_or(0, |index| index.saturating_add(1));
        let text = prompts.get(next)?.clone();
        Some(RecallStep { recall: Some(Recall { index: next, text: text.clone() }), text })
    } else {
        let index = at?;
        let next = index.checked_sub(1);
        let text = next.map_or_else(String::new, |next| prompts.get(next).cloned().unwrap_or_default());
        Some(RecallStep { recall: next.map(|index| Recall { index, text: text.clone() }), text })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn item(value: Value) -> ChatItem { serde_json::from_value(value).unwrap() }
    fn user(id: &str, text: &str) -> ChatItem { item(json!({"kind": "user", "id": id, "text": text})) }
    fn reply(id: &str, text: &str) -> ChatItem {
        item(json!({"kind": "assistant", "id": id, "text": text, "thinking": "", "streaming": false}))
    }
    fn prompts() -> Vec<String> {
        sent_prompts(&[user("u1", "first"), reply("a1", "ok"), user("u2", "second"), user("u3", "second"), user("u4", "two\nlines")])
    }
    fn strings(values: &[&str]) -> Vec<String> { values.iter().map(|value| (*value).into()).collect() }
    fn recall(index: usize, text: &str) -> Recall { Recall { index, text: text.into() } }

    #[test]
    fn lists_the_chats_prompts_newest_first_a_repeat_once() {
        assert_eq!(prompts(), strings(&["two\nlines", "second", "first"]));
    }

    #[test]
    fn walks_back_from_an_empty_composer_and_forward_to_an_empty_one_again() {
        let prompts = prompts();
        let mut step = recall_step(&prompts, None, true, "", 0);
        assert_eq!(step.as_ref().map(|step| step.text.as_str()), Some("two\nlines"));
        // On the first line of a two-line prompt, Up walks on.
        step = recall_step(&prompts, step.as_ref().and_then(|step| step.recall.as_ref()), true, "two\nlines", 0);
        assert_eq!(step.as_ref().map(|step| step.text.as_str()), Some("second"));
        step = recall_step(&prompts, step.as_ref().and_then(|step| step.recall.as_ref()), true, "second", 6);
        assert_eq!(step.as_ref().map(|step| step.text.as_str()), Some("first"));
        assert_eq!(recall_step(&prompts, step.as_ref().and_then(|step| step.recall.as_ref()), true, "first", 5), None);
        step = recall_step(&prompts, step.as_ref().and_then(|step| step.recall.as_ref()), false, "first", 5);
        assert_eq!(step.as_ref().map(|step| step.text.as_str()), Some("second"));
        step = recall_step(&prompts, step.as_ref().and_then(|step| step.recall.as_ref()), false, "second", 6);
        step = recall_step(&prompts, step.as_ref().and_then(|step| step.recall.as_ref()), false, "two\nlines", 9);
        assert_eq!(step, Some(RecallStep { recall: None, text: "".into() }));
    }

    #[test]
    fn leaves_the_keys_alone_in_a_draft_an_edited_recall_or_inside_a_prompt_of_several_lines() {
        let prompts = prompts();
        assert_eq!(recall_step(&prompts, None, true, "typing", 6), None);
        assert_eq!(recall_step(&prompts, Some(&recall(1, "second")), true, "second!", 7), None);
        assert_eq!(recall_step(&prompts, Some(&recall(0, "two\nlines")), true, "two\nlines", 9), None);
        assert_eq!(recall_step(&prompts, None, false, "", 0), None);
    }
}
