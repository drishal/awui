//! `src/web/token-estimate.ts` against `awui_view::token_estimate`.
mod common;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn token_estimate_answers_as_the_web_does() {
    use awui_view::token_estimate;
    check("token-estimate", |fun, args| {
        Some(match fun {
            "estimateTokens" => json!(token_estimate::estimate_tokens(str(args, 0))),
            "draftTokens" => json!(token_estimate::draft_tokens(str(args, 0), num(args, 1))),
            "formatDraftTokens" => json!(token_estimate::format_draft_tokens(num(args, 0))),
            "draftSize" => {
                let context: Option<awui_view::usage::ContextUsage> = if args[2].is_null() { None } else { Some(arg(args, 2)) };
                json!(token_estimate::draft_size(str(args, 0), num(args, 1), context.as_ref()))
            }
            "draftRow" => json!(token_estimate::draft_row(&arg(args, 0))),
            "draftWarning" => json!(token_estimate::draft_warning(&arg(args, 0), args[1].as_bool().unwrap_or(false))),
            _ => return None,
        })
    });
}
