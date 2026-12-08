//! `src/web/config-summary.ts` against `awui_view::config_summary`.
mod common;
use awui_view::config_summary::{self, SummaryChat, SummaryHarness};
use common::{arg, check, str};
use serde_json::json;

#[test]
fn config_summary_answers_as_the_web_does() {
    check("config-summary", |fun, args| {
        Some(match fun {
            "levelTitle" => json!(config_summary::level_title(str(args, 0))),
            "modelSummary" => json!(config_summary::model_summary(&arg::<SummaryChat>(args, 0))),
            "configSummary" => json!(config_summary::config_summary(&arg::<SummaryChat>(args, 0), &arg::<Vec<SummaryHarness>>(args, 1))),
            _ => return None,
        })
    });
}
