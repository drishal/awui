//! `src/web/chat-link.ts` against `awui_view::chat_link`.
mod common;
use awui_view::chat_link as link;
use common::{arg, check, str};
use serde_json::json;

#[test]
fn chat_link_answers_as_the_web_does() {
    check("chat-link", |fun, args| match fun {
        "chatLinkKey" => Some(json!(link::chat_link_key(&arg(args, 0)))),
        "chatLink" => Some(json!(link::chat_link(str(args, 0), str(args, 1)))),
        _ => None,
    });
}
