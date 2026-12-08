//! Status and draft editing are pure operations. The app keeps only the resulting
//! value, so caret placement and pasted newlines can be tested without a terminal.
use awui_view::model::{Request, RequestKind, RunState};
use awui_view::session::Session;
use serde_json::Value;

pub fn status(session: Option<&Session>) -> String {
    let Some(session) = session else { return "No chat · Tab list · n new chat · ? help".into() };
    let value = &session.value;
    let model = value.pointer("/config/model").and_then(Value::as_str).filter(|model| !model.is_empty()).unwrap_or("default model");
    let permission = value.pointer("/config/permissionMode").and_then(Value::as_str).or_else(|| value.pointer("/config/permission_mode").and_then(Value::as_str)).unwrap_or("default permissions");
    let levels = value.pointer("/config/thinkingLevels").and_then(Value::as_array);
    let effort_present = levels.is_some_and(|levels| !levels.is_empty());
    let effort = value.pointer("/config/thinkingLevel").filter(|_| effort_present).and_then(|level| level.as_str()).filter(|level| !level.is_empty());
    let working = matches!(value.get("status").and_then(Value::as_str), Some("starting" | "running" | "stopping" | "compacting"));
    let asking = value.get("pending").and_then(Value::as_array).is_some_and(|pending| !pending.is_empty());
    let run = if asking { RunState::Asking } else if working { RunState::Working } else if value.get("status").and_then(Value::as_str) == Some("error") { RunState::Failed } else { RunState::Idle };
    let effort = effort.map(|level| format!(" · effort {level}")).unwrap_or_default();
    format!("{model} · {permission}{effort} · {} · {} · Tab focus", run.word(), crate::input::hint(effort_present))
}

pub fn request_status(request: Option<&Request>) -> usize {
    match request.map(|request| &request.kind) { Some(RequestKind::Question { choices }) => choices.len(), _ => 0 }
}

#[derive(Clone, Debug, Default)]
pub struct Draft { pub text: String, pub cursor: usize }

impl Draft {
    pub fn insert(&mut self, character: char) {
        self.text.insert(self.cursor, character);
        self.cursor += character.len_utf8();
    }
    pub fn backspace(&mut self) {
        if let Some(previous) = self.text[..self.cursor].char_indices().next_back() { self.text.remove(previous.0); self.cursor = previous.0; }
    }
    pub fn delete(&mut self) {
        if let Some(next) = self.text[self.cursor..].chars().next() { self.text.replace_range(self.cursor..self.cursor + next.len_utf8(), ""); }
    }
    pub fn left(&mut self) { if let Some(previous) = self.text[..self.cursor].char_indices().next_back() { self.cursor = previous.0; } }
    pub fn right(&mut self) { if let Some(next) = self.text[self.cursor..].chars().next() { self.cursor += next.len_utf8(); } }
    pub fn paste(&mut self, text: &str) { for character in text.chars().filter(|c| !c.is_control() || *c == '\n') { self.insert(character); } }
    /// Bracketed-paste newlines become part of the draft, not separate sends.
    #[cfg(test)]
    pub fn take(&mut self) -> String { self.cursor = 0; std::mem::take(&mut self.text) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_preserves_utf8_caret_boundaries() {
        let mut draft = Draft::default();
        draft.paste("hello\r\nworld");
        draft.left();
        draft.insert('é');
        draft.backspace();
        draft.delete();
        assert_eq!(draft.text, "hello\nworl");
        assert_eq!(draft.take(), "hello\nworl");
        assert_eq!(draft.cursor, 0);
    }
}
