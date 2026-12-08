//! `src/web/prompt-history.ts` against `awui_view::prompt_history`.
mod common;
use awui_client::ChatItem;
use awui_view::prompt_history;
use common::{arg, check, num, str};
use serde_json::{Value, json};

#[test]
fn prompt_history_answers_as_the_web_does() {
    check("prompt-history", |fun, args| {
        Some(match fun {
            "sentPrompts" => {
                let items: Vec<Value> = arg(args, 0);
                let items: Vec<ChatItem> = items.into_iter().map(ChatItem::from_value).collect();
                json!(prompt_history::sent_prompts(&items))
            }
            "recallStep" => {
                let recall: Option<prompt_history::Recall> = if args[1].is_null() { None } else { Some(arg(args, 1)) };
                json!(prompt_history::recall_step(&arg::<Vec<String>>(args, 0), recall.as_ref(), str(args, 2) == "up", str(args, 3), num(args, 4) as usize))
            }
            _ => return None,
        })
    });
}
