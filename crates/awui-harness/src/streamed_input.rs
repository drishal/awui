//! A tool call's arguments while the model is still writing them: JSON that is not whole yet. A call is worth showing
//! the moment it starts, and its first fields (the command, the path) say what it is long before a file's whole body has
//! arrived. This reads the top-level fields that are finished and leaves the one being written out, so a row never shows
//! half a path. Only the fields that name a call are given: an edit whose old text has arrived and whose new text has not
//! would draw as a deletion. Each piece is scanned once, however long the arguments grow. (streamed-input.ts's twin.)
use serde_json::{Map, Value};

/// Past this the arguments are not read again until they are whole: what names a call comes first.
const MAX_STREAMED_INPUT: usize = 64 * 1024;
/// What a call is told apart by, over every tool that has it.
const NAMING_FIELDS: [&str; 12] = ["command", "description", "file_path", "notebook_path", "path", "pattern", "glob", "query", "url", "skill", "subagent_type", "title"];

#[derive(Default)]
pub(crate) struct StreamedInput {
    text: String,
    scanned: usize,
    depth: i32,
    in_string: bool,
    escaped: bool,
    /// Whether a top-level string that closes now is a value (after its colon) rather than a key.
    after_colon: bool,
    cut: usize,
    given: usize,
}

impl StreamedInput {
    /// Take the next piece. The naming fields that are whole now, when this piece finished one.
    pub(crate) fn push(&mut self, chunk: &str) -> Option<Value> {
        if self.text.len() >= MAX_STREAMED_INPUT { return None; }
        self.text.push_str(chunk);
        let before = self.cut;
        // Every mark JSON is built from is one byte, and no byte of a longer character can be one of them.
        for (at, byte) in self.text.bytes().enumerate().skip(self.scanned) {
            if self.in_string {
                if self.escaped { self.escaped = false; }
                else if byte == b'\\' { self.escaped = true; }
                else if byte == b'"' {
                    self.in_string = false;
                    if self.depth == 1 && self.after_colon { self.cut = at + 1; }
                }
                continue;
            }
            match byte {
                b'"' => self.in_string = true,
                b'{' | b'[' => self.depth += 1,
                b'}' | b']' => {
                    self.depth -= 1;
                    if self.depth == 1 { self.cut = at + 1; }
                }
                b':' if self.depth == 1 => self.after_colon = true,
                b',' if self.depth == 1 => {
                    self.after_colon = false;
                    // A number or a word has no end of its own: the comma after it is what says it is whole.
                    self.cut = self.cut.max(at);
                }
                _ => {}
            }
        }
        self.scanned = self.text.len();
        // The comma right after a value moves the mark by nothing new.
        if self.cut == before || self.text[before..self.cut].trim().is_empty() { return None; }
        let fields: Map<String, Value> = serde_json::from_str(&format!("{}}}", &self.text[..self.cut])).ok()?;
        let named: Map<String, Value> = NAMING_FIELDS.iter().filter_map(|key| fields.get(*key).map(|value| (key.to_string(), value.clone()))).collect();
        if named.len() == self.given { return None; }
        self.given = named.len();
        Some(Value::Object(named))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn push_all(json: &str, size: usize) -> Vec<Value> {
        let mut input = StreamedInput::default();
        let chars: Vec<char> = json.chars().collect();
        chars.chunks(size).filter_map(|chunk| input.push(&chunk.iter().collect::<String>())).collect()
    }

    #[test]
    fn a_field_is_named_once_it_is_whole_however_the_json_is_cut() {
        let input = json!({"file_path": "src/é \"quoted\" {name}.ts", "content": "x".repeat(50)}).to_string();
        for size in [1, 2, 3, 7, 1000] { assert_eq!(push_all(&input, size).last(), Some(&json!({"file_path": "src/é \"quoted\" {name}.ts"})), "in pieces of {size}"); }
        assert_eq!(push_all(&input, 1).len(), 1);
    }

    #[test]
    fn half_a_value_is_never_shown() {
        let mut input = StreamedInput::default();
        assert_eq!(input.push(r#"{"command":"rm -rf ./bui"#), None);
        assert_eq!(input.push("ld/tmp"), None);
        assert_eq!(input.push("\""), Some(json!({"command": "rm -rf ./build/tmp"})));
        assert_eq!(input.push(r#","description":"Clean"}"#), Some(json!({"command": "rm -rf ./build/tmp", "description": "Clean"})));
    }

    #[test]
    fn deeper_names_other_fields_and_other_shapes_say_nothing() {
        let input = json!({"edits": [{"file_path": "inner"}], "options": {"command": "inner"}, "limit": 5, "pattern": "TODO"}).to_string();
        assert_eq!(push_all(&input, 1), vec![json!({"pattern": "TODO"})]);
        assert!(push_all(r#"["command","x"]"#, 1).is_empty());
        let mut input = StreamedInput::default();
        assert_eq!(input.push(&format!("{{\"content\":\"{}\"", "x".repeat(70_000))), None);
        assert_eq!(input.push(r#","command":"late"}"#), None, "past its bound it waits for the whole call");
    }
}
