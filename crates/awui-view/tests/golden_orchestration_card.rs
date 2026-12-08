//! `src/shared/orchestration-card.ts` against `awui_view::orchestration_card`.
mod common;
use awui_view::orchestration_card::{self, ToolResult};
use common::{arg, check, str};
use serde_json::json;

#[test]
fn orchestration_card_answers_as_the_web_does() {
    check("orchestration-card", |fun, args| {
        Some(match fun {
            "orchestrationCardTool" => json!(orchestration_card::orchestration_card_tool(str(args, 0))),
            "orchestrationCardOf" => json!(orchestration_card::orchestration_card_of(str(args, 0), &args[1], str(args, 2))),
            "orchestrationCardText" => json!(orchestration_card::orchestration_card_text(str(args, 0), &args[1])),
            "orchestrationCard" => json!(orchestration_card::orchestration_card(&arg::<ToolResult>(args, 0), str(args, 1))),
            "prReadSummary" => json!(orchestration_card::pr_read_summary(str(args, 0))),
            _ => return None,
        })
    });
}
