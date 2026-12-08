//! `src/web/chat-state.ts` against `awui_view::chat_state`.
mod common;
use awui_view::chat_state;
use common::{arg, check};
use serde_json::{Value, json};
#[test]
fn chat_state_answers_as_the_web_does() {
    check("chat-state", |fun, args| {
        Some(match fun {
            "applyEvents" => json!(chat_state::apply_events(args[0].clone(), &arg::<Vec<Value>>(args, 1))),
            _ => return None,
        })
    });
}
