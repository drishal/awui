//! `src/web/context-swatch.ts` against `awui_view::context_swatch`.
mod common;
use awui_view::context_swatch;
use common::{check, num, str};
use serde_json::json;

#[test]
fn context_swatch_answers_as_the_web_does() {
    check("context-swatch", |fun, args| match fun {
        "contextSwatch" => Some(json!(context_swatch::context_swatch(args[0]["id"].as_str().unwrap_or(""), num(args, 1)))),
        _ => None,
    });
}
