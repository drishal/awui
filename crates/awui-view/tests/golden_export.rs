//! `src/web/export.ts` against `awui_view::export`.
mod common;
use awui_view::export;
use common::{check, str};
use serde_json::json;

#[test]
fn export_answers_as_the_web_does() {
    check("export", |fun, args| {
        Some(match fun {
            "chatMarkdown" => json!(export::chat_markdown(&args[0], str(args, 1), str(args, 2))),
            "exportFileName" => json!(export::export_file_name(str(args, 0))),
            _ => return None,
        })
    });
}
