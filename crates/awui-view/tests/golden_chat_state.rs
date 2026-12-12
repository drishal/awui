//! `src/web/chat-state.ts` against the shared fold in `awui_api::state` (re-exported by `awui_view`'s session).
mod common;
use awui_api::state;
use common::{arg, check};
use serde_json::{Value, json};
#[test]
fn chat_state_answers_as_the_web_does() {
    check("chat-state", |fun, args| {
        Some(match fun {
            "applyEvents" => json!(state::apply_events(args[0].clone(), &arg::<Vec<Value>>(args, 1))),
            _ => return None,
        })
    });
}
