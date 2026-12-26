//! Status and draft editing are pure operations. The app keeps only the resulting
//! value, so caret placement and pasted newlines can be tested without a terminal.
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
    /// Home and End for one logical line of a draft with several.
    pub fn line_edge(&mut self, end: bool) {
        self.cursor = if end { self.text[self.cursor..].find('\n').map_or(self.text.len(), |at| self.cursor + at) } else { self.text[..self.cursor].rfind('\n').map_or(0, |at| at + 1) };
    }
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
        draft.line_edge(false);
        assert_eq!(draft.cursor, 6);
        draft.line_edge(true);
        assert_eq!(draft.cursor, 10);
        assert_eq!(draft.take(), "hello\nworl");
        assert_eq!(draft.cursor, 0);
    }
}
