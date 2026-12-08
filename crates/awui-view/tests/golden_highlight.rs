//! `src/web/highlight.ts` against `awui_view::highlight`.
mod common;
use awui_view::highlight::{highlight_lines, language_of};
use common::{check, str};
use serde_json::json;

#[test]
fn highlight_answers_as_the_web_does() {
    check("highlight", |fun, args| {
        Some(match fun {
            "languageOf" => json!(language_of(str(args, 0))),
            "highlightLines" => json!(highlight_lines(str(args, 0), args.get(1).and_then(serde_json::Value::as_str))),
            _ => return None,
        })
    });
}
