//! `src/web/code-blocks.ts` against `awui_view::code_blocks`.
mod common;
use awui_view::code_blocks::{gutter_digits, highlight_language, language_label, rich_block, runnable, NUMBERED_FROM};
use common::{check, str};
use serde_json::json;

#[test]
fn code_blocks_answers_as_the_web_does() {
    check("code-blocks", |fun, args| {
        Some(match fun {
            "runnable" => json!(runnable(args.get(0).and_then(serde_json::Value::as_str), str(args, 1))),
            "languageLabel" => json!(language_label(args.get(0).and_then(serde_json::Value::as_str))),
            "highlightLanguage" => json!(highlight_language(args.get(0).and_then(serde_json::Value::as_str))),
            "richBlock" => json!(rich_block(str(args, 0))),
            "gutterDigits" => json!(gutter_digits(args[0].as_u64().unwrap_or(0) as usize)),
            "NUMBERED_FROM" => json!(NUMBERED_FROM),
            _ => return None,
        })
    });
}
