//! `src/shared/time-words.ts` against `awui_view::words`.
mod common;
use common::{check, num};
use serde_json::json;

#[test]
fn time_words_answer_as_the_web_does() {
    use awui_view::words;
    check("time-words", |fun, args| {
        Some(match fun {
            "formatDuration" => json!(words::format_duration(num(args, 0))),
            "formatSpan" => json!(words::format_span(num(args, 0))),
            "ago" => json!(words::ago(num(args, 0), num(args, 1))),
            _ => return None,
        })
    });
}
