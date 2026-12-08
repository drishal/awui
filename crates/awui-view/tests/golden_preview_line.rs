//! `src/web/preview-line.ts` against `awui_view::preview_line`.
mod common;
use awui_view::preview_line::{preview_line, SessionPreview};
use common::{arg, check};
use serde_json::json;

#[test]
fn preview_line_answers_as_the_web_does() {
    check("preview-line", |fun, args| {
        Some(match fun {
            "previewLine" => json!(preview_line(arg::<Option<SessionPreview>>(args, 0).as_ref())),
            _ => return None,
        })
    });
}
