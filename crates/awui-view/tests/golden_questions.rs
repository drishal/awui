//! `src/web/questions.ts` against `awui_view::questions`.
mod common;
use awui_view::questions::{choices_of, split_step};
use awui_view::turns::InteractionRequest;
use common::{arg, check, str};
use serde_json::json;

#[test]
fn questions_answers_as_the_web_does() {
    check("questions", |fun, args| {
        Some(match fun {
            "splitStep" => json!(split_step(str(args, 0))),
            "choicesOf" => json!(choices_of(&arg::<InteractionRequest>(args, 0))),
            _ => return None,
        })
    });
}
