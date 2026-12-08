//! `src/web/plain-title.ts` against `awui_view::plain_title`.
mod common;
use awui_view::plain_title;
use common::{check, str};
use serde_json::json;

#[test]
fn plain_title_answers_as_the_web_does() {
    check("plain-title", |fun, args| {
        Some(match fun {
            "threadTitle" => json!(plain_title::thread_title(str(args, 0))),
            "plainTitle" => json!(plain_title::plain_title(str(args, 0))),
            _ => return None,
        })
    });
}
