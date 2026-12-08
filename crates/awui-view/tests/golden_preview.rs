//! `src/web/preview.ts` against `awui_view::preview`.
mod common;
use awui_view::preview::preview_kind;
use common::{check, str};
use serde_json::json;

#[test]
fn preview_answers_as_the_web_does() {
    check("preview", |fun, args| {
        Some(match fun {
            "previewKind" => json!(preview_kind(str(args, 0))),
            _ => return None,
        })
    });
}
