//! A draft as text, file references, and quoted passages (`src/web/draft-segments.ts`). The composer chips are a view
//! of these segments; serializing them produces exactly the `@path` and Markdown block-quote text sent to the harness.

use crate::strings::{is_js_whitespace, trim_js};
use serde::{Deserialize, Serialize};

/// One part of a draft. A file carries an optional starting line; a quote carries its plain text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DraftSegment {
    Text { text: String },
    File { path: String, #[serde(default, skip_serializing_if = "Option::is_none")] line: Option<u64> },
    Quote { text: String },
}

/// `@path` or `@path:line`: the form the mention menu, viewer, and search use.
pub fn file_reference(path: &str, line: Option<u64>) -> String { line.map_or_else(|| format!("@{path}"), |line| format!("@{path}:{line}")) }

/// A passage as a Markdown block quote, one `>` a line.
pub fn quote_block(text: &str) -> String {
    text.split('\n').map(|line| if trim_js(line).is_empty() { ">".to_string() } else { format!("> {line}") }).collect::<Vec<_>>().join("\n")
}

/// Serialize a draft in place, separating references from neighbouring words and quotes into their own paragraphs.
pub fn serialize_draft(segments: &[DraftSegment]) -> String {
    let mut out = String::new();
    for segment in segments {
        match segment {
            DraftSegment::Text { text } => out.push_str(text),
            DraftSegment::File { path, line } => {
                if !out.is_empty() && !out.ends_with(is_js_whitespace) { out.push(' '); }
                out.push_str(&file_reference(path, *line));
            }
            DraftSegment::Quote { text } => {
                if !out.is_empty() && !out.ends_with("\n\n") { out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" }); }
                out.push_str(&quote_block(text));
                out.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(text: &str) -> DraftSegment { DraftSegment::Text { text: text.into() } }
    fn file(path: &str, line: Option<u64>) -> DraftSegment { DraftSegment::File { path: path.into(), line } }
    fn quote(text: &str) -> DraftSegment { DraftSegment::Quote { text: text.into() } }

    #[test]
    fn writes_references_without_fusing_them() {
        assert_eq!(file_reference("src/app.ts", None), "@src/app.ts");
        assert_eq!(file_reference("src/app.ts", Some(12)), "@src/app.ts:12");
        assert_eq!(serialize_draft(&[text("look at"), file("a.ts", None)]), "look at @a.ts");
        assert_eq!(serialize_draft(&[file("a.ts", None), file("b.ts", None)]), "@a.ts @b.ts");
        assert_eq!(serialize_draft(&[text("see "), file("a.ts", Some(3))]), "see @a.ts:3");
        assert_eq!(serialize_draft(&[text("see\u{a0}"), file("a.ts", None)]), "see\u{a0}@a.ts");
    }

    #[test]
    fn writes_quotes_on_their_own_paragraph() {
        assert_eq!(quote_block("one\ntwo"), "> one\n> two");
        assert_eq!(quote_block("one\n\ntwo"), "> one\n>\n> two");
        assert_eq!(serialize_draft(&[quote("hi")]), "> hi\n");
        assert_eq!(serialize_draft(&[text("reply:"), quote("hi")]), "reply:\n\n> hi\n");
        assert_eq!(serialize_draft(&[text("a\n\n"), quote("b")]), "a\n\n> b\n");
        assert_eq!(serialize_draft(&[text("a\n"), quote("b")]), "a\n\n> b\n");
    }

    #[test]
    fn text_only_is_exactly_what_was_typed() {
        assert_eq!(serialize_draft(&[text("plain words\nand a line")]), "plain words\nand a line");
        assert_eq!(serialize_draft(&[]), "");
    }
}
