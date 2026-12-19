//! `src/web/context-panel.ts` against `awui_view::context_panel`.
mod common;
use awui_view::context_panel;
use common::{arg, check, str};
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn context_panel_answers_as_the_web_does() {
    check("context-panel", |fun, args| {
        Some(match fun {
            "validatedFolds" => json!(context_panel::validated_folds(&arg(args, 0))),
            "runEntries" => json!(context_panel::run_entries(&arg::<Vec<awui_view::turns::ChatItem>>(args, 0))),
            "jobEntries" => json!(context_panel::job_entries(&arg::<Vec<awui_view::turns::ChatItem>>(args, 0))),
            "jobInLatestTurn" => json!(context_panel::job_in_latest_turn(&arg(args, 0), &context_panel::turns_of_items(&arg::<Vec<awui_view::turns::ChatItem>>(args, 1)))),
            "turnsOfItems" => json!(context_panel::turns_of_items(&arg::<Vec<awui_view::turns::ChatItem>>(args, 0))),
            "taskAttention" => json!(context_panel::task_attention(&arg::<Vec<context_panel::DelegatedTaskView>>(args, 0))),
            "raceCount" => json!(context_panel::race_count(if args[0].is_null() { None } else { Some(arg::<Vec<context_panel::RaceSummary>>(args, 0)) }.as_deref(), str(args, 1))),
            "runReadout" => json!(context_panel::run_readout(str(args, 0))),
            "sideChatReadout" => json!(context_panel::side_chat_readout(str(args, 0))),
            "sideChatWantsAttention" => json!(context_panel::side_chat_wants_attention(&arg(args, 0))),
            "jobReadout" => json!(context_panel::job_readout(str(args, 0))),
            "taskReadout" => json!(context_panel::task_readout(&arg(args, 0))),
            "gitSummary" => json!(context_panel::git_summary(arg::<Option<context_panel::GitStatus>>(args, 0).as_ref())),
            "gitSummaryLine" => json!(context_panel::git_summary_line(arg::<Option<context_panel::GitStatus>>(args, 0).as_ref())),
            "tokenCount" => json!(context_panel::token_count(args[0].as_f64())),
            "contextCards" => json!(context_panel::context_cards(&arg(args, 0))),
            "contextSummary" => json!(context_panel::context_summary(&arg(args, 0), args[1].as_u64().unwrap_or(0) as usize)),
            "summaryBadge" => json!(context_panel::summary_badge(args[0].as_u64().unwrap_or(0) as usize)),
            "usageAction" => json!(context_panel::usage_action(arg::<Option<context_panel::ContextUsage>>(args, 0).as_ref())),
            "constants" => json!({"labels": context_panel::CONTEXT_LABELS.into_iter().collect::<BTreeMap<_, _>>()}),
            _ => return None,
        })
    });
}
