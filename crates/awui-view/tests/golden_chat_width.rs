//! `src/shared/chat-width.ts` against `awui_view::chat_width`.
mod common;
use awui_view::chat_width::{self, ChatWidth};
use common::{check, num};
use serde_json::json;

#[test]
fn chat_width_answers_as_the_web_does() {
    check("chat-width", |fun, args| {
        let width = || args.get(0).and_then(|value| if value.is_null() { None } else { serde_json::from_value::<ChatWidth>(value.clone()).ok() });
        Some(match fun {
            "CHAT_WIDTHS" => json!(chat_width::CHAT_WIDTHS),
            "chatWidthLabel" => json!(chat_width::chat_width_label(width())),
            "nextChatWidth" => json!(chat_width::next_chat_width(width())),
            "atuiColumn" => json!(chat_width::atui_column(width(), num(args, 1))),
            "ternColumn" => json!(chat_width::tern_column(width())),
            _ => return None,
        })
    });
}
