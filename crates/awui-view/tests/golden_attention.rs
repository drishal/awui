//! `src/web/attention.ts` against `awui_view::attention`.
mod common;
use awui_view::attention;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn attention_answers_as_the_web_does() {
    check("attention", |fun, args| {
        Some(match fun {
            "attentionCount" => json!(attention::attention_count(&arg::<Vec<String>>(args, 0), &arg::<Vec<String>>(args, 1))),
            "titleWith" => json!(attention::title_with(num(args, 0) as u64, str(args, 1))),
            _ => return None,
        })
    });
}
