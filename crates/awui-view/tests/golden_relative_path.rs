//! `src/shared/relative-path.ts` against `awui_view::words::relative_path`.
mod common;
use common::{check, str};
use serde_json::json;

#[test]
fn relative_path_answers_as_the_web_does() {
    check("relative-path", |fun, args| match fun {
        "relativePath" => Some(json!(awui_view::words::relative_path(str(args, 0), str(args, 1)))),
        _ => None,
    });
}
