//! `src/atui/assist.ts`'s composer helpers against `awui_view::assist`.
mod common;
use awui_view::{assist, commands::SlashCommand};
use common::{check, str};
use serde_json::json;

#[test]
fn assist_answers_as_atui_does() {
    check("assist", |fun, args| {
        Some(match fun {
            "mentionAt" => json!(assist::mention_at(str(args, 0))),
            "applyMention" => json!(assist::apply_mention(str(args, 0), str(args, 1))),
            "ghostCompletion" => {
                let best: Option<SlashCommand> = args.get(1).cloned().filter(|value| !value.is_null()).map(serde_json::from_value).transpose().expect("command");
                json!(assist::ghost_completion(str(args, 0), best.as_ref()))
            }
            "matchSpans" => json!(assist::match_spans(str(args, 0), str(args, 1))),
            "quoteText" => json!(assist::quote_text(str(args, 0))),
            _ => return None,
        })
    });
}
