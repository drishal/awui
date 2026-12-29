//! `src/shared/lineups.ts` against `awui_view::lineups`.
mod common;
use awui_view::{lineups::*, session_groups::BotProfile};
use common::{arg, check};
use serde_json::json;

#[test]
fn lineups_answer_as_the_web_does() {
    check("lineups", |fun, args| {
        Some(match fun {
            "lineupOf" => json!(lineup_of(&arg::<String>(args, 0), &arg::<Vec<BotProfile>>(args, 1))),
            "lineupLine" => json!(lineup_line(&arg::<Lineup>(args, 0), &arg::<Vec<BotProfile>>(args, 1))),
            "seatWords" => { let seat = arg::<serde_json::Value>(args, 0); json!(seat_words(seat["model"].as_str(), seat["thinkingLevel"].as_str())) }
            "recipeLine" => json!(recipe_line(&arg::<Recipe>(args, 0))),
            _ => return None,
        })
    });
}
