//! `src/web/link-text.ts` against `awui_view::link_text`.
mod common;
use awui_view::link_text::linked_url;
use common::{check, str};
use serde_json::json;

#[test]
fn link_text_answers_as_the_web_does() {
    check("link-text", |fun, args| match fun {
        "linkedUrl" => Some(json!(linked_url(str(args, 0)))),
        _ => None,
    });
}
