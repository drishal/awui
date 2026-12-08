//! `src/web/prompt-link.ts` against `awui_view::prompt_link`.
mod common;
use awui_view::prompt_link as p;
use common::{check, str};
use serde_json::json;

#[test]
fn prompt_link_answers_as_the_web_does() {
    check("prompt-link", |fun, args| match fun {
        "linkedPrompt" => Some(json!(p::linked_prompt(str(args, 0)))),
        "promptLink" => Some(p::prompt_link(str(args, 0), str(args, 1)).into()),
        _ => None,
    });
}
