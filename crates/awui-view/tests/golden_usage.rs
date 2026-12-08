//! `src/web/usage.ts` against `awui_view::usage`.
mod common;
use common::{arg, check, num};
use serde_json::json;

#[test]
fn usage_answers_as_the_web_does() {
    use awui_view::usage;
    check("usage", |fun, args| {
        Some(match fun {
            "shortTokens" => json!(usage::short_tokens(num(args, 0))),
            "dollars" => json!(usage::dollars(num(args, 0), args[1].as_bool().unwrap_or(false))),
            "cacheShare" => json!(usage::cache_share(&arg(args, 0))),
            "cacheExpiry" => json!(usage::cache_expiry(&arg(args, 0), num(args, 1))),
            "capacityMix" => json!(usage::capacity_mix(&arg(args, 0))),
            "visibleShare" => json!(usage::visible_share(num(args, 0))),
            "dayLabels" => {
                let days: Vec<String> = args[0].as_array().unwrap().iter().map(|d| d.as_str().unwrap().to_string()).collect();
                json!(usage::day_labels(&days, num(args, 1)))
            }
            "dayBars" => json!(usage::day_bars(&arg(args, 0))),
            "tokensOf" => json!(usage::tokens_of(&arg(args, 0))),
            _ => return None,
        })
    });
}
