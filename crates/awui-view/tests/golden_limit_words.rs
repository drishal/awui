//! `src/web/limit-words.ts` against `awui_view::limit_words`.
mod common;
use common::{arg, check, num};
use serde_json::json;

#[test]
fn limit_words_answers_as_the_web_does() {
    use awui_view::limit_words;
    check("limit-words", |fun, args| {
        Some(match fun {
            "accountName" => json!(limit_words::account_name(&arg(args, 0))),
            "level" => json!(limit_words::level(if args[0].is_null() { None } else { Some(num(args, 0)) }, args[1].as_bool().unwrap_or(false))),
            "resetsIn" => json!(limit_words::resets_in(if args[0].is_null() { None } else { Some(num(args, 0)) }, num(args, 1))),
            "percent" => json!(limit_words::percent(if args[0].is_null() { None } else { Some(num(args, 0)) })),
            _ => return None,
        })
    });
}
