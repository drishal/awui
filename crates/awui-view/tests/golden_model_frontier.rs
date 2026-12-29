//! `src/shared/model-frontier.ts` against `awui_view::model_frontier`.
mod common;
use awui_view::model_frontier::{self, ChartBox, ChartDot, FrontierPoint};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn model_frontier_answers_as_the_web_does() {
    check("model-frontier", |fun, args| {
        Some(match fun {
            "modelScoreKey" => json!(model_frontier::model_score_key(str(args, 0))),
            "catalogueScores" => json!(model_frontier::catalogue_scores(&args[0])),
            "modelFrontier" => {
                let models = args[0].as_array().unwrap().iter().map(|m| (m["key"].as_str().unwrap(), m["id"].as_str().unwrap()));
                json!(model_frontier::model_frontier(models, &arg::<Vec<_>>(args, 1)))
            }
            "priceWords" => json!(model_frontier::price_words(num(args, 0))),
            "scoreWords" => json!(model_frontier::score_words(&arg(args, 0))),
            "frontierChart" => json!(model_frontier::frontier_chart(&arg::<Vec<FrontierPoint>>(args, 0), arg::<ChartBox>(args, 1))),
            "nearestDot" => json!(model_frontier::nearest_dot(&arg::<Vec<ChartDot>>(args, 0), num(args, 1), num(args, 2), num(args, 3))),
            _ => return None,
        })
    });
}
