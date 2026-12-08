//! `src/web/chapters.ts` against `awui_view::chapters`.
mod common;
use awui_view::turns::Turn;
use common::arg;
use serde_json::json;

#[test]
fn chapters_answer_as_the_web_does() {
    common::check("chapters", |fun, args| Some(match fun {
        "chapters" => json!(awui_view::chapters::chapters(&arg::<Vec<Turn>>(args, 0))),
        _ => return None,
    }));
}
