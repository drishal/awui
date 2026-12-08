//! `src/web/turn-markdown.ts` against `awui_view::turn_markdown`.
mod common;
use awui_view::turn_markdown;
use awui_view::turns::{build_turns, ChatStatus};
use common::{arg, check, str};
use serde_json::{Value, json};

#[test]
fn turn_markdown_answers_as_the_web_does() {
    check("turn-markdown", |fun, args| {
        Some(match fun {
            "toolLine" => json!(turn_markdown::tool_line(&arg(args, 0), str(args, 1))),
            "turnMarkdown" => {
                let turns = build_turns(arg(args, 0), ChatStatus::Idle, None);
                if turns.is_empty() { Value::Null } else { json!(turn_markdown::turn_markdown(&turns[0], str(args, 1))) }
            }
            "constants" => json!({"max": turn_markdown::TURN_MARKDOWN_MAX}),
            _ => return None,
        })
    });
}
