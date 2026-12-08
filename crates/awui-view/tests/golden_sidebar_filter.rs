//! `src/web/sidebar-filter.ts` against `awui_view::sidebar_filter`.
mod common;
use awui_view::sidebar_filter;
use common::{arg, check, num, str};
use serde_json::{Value, json};

#[test]
fn sidebar_filter_answers_as_the_web_does() {
    check("sidebar-filter", |fun, args| {
        Some(match fun {
            "matchesQuick" => json!(sidebar_filter::matches_quick_with(&arg(args, 0), arg(args, 1), num(args, 2), num(args, 3), |session: &awui_view::session_groups::ProjectSession| {
                if let Some(value) = args.get(4) { value.as_bool().unwrap_or_else(|| awui_view::session_groups::is_working(session.status.as_ref())) } else { awui_view::session_groups::is_working(session.status.as_ref()) }
            })),
            "quickCounts" => json!(sidebar_filter::quick_counts(&arg(args, 0), &arg(args, 1))),
            "chipsShown" => json!(sidebar_filter::chips_shown(arg(args, 0), arg(args, 1))),
            "applyQuick" => json!(sidebar_filter::apply_quick_with(&arg(args, 0), arg(args, 1), num(args, 2), num(args, 3), |session: &awui_view::session_groups::ProjectSession| {
                if let Some(value) = args.get(4) { value.as_bool().unwrap_or_else(|| awui_view::session_groups::is_working(session.status.as_ref())) } else { awui_view::session_groups::is_working(session.status.as_ref()) }
            })),
            "matchSpan" => json!(sidebar_filter::match_span(str(args, 0), str(args, 1))),
            "escapeClears" => json!(sidebar_filter::escape_clears(str(args, 0), arg(args, 1))),
            "asQuickFilter" => json!(sidebar_filter::as_quick_filter(&args[0])),
            "asHideGroups" => json!(sidebar_filter::as_hide_groups(&args[0])),
            "isSleeping" => json!(sidebar_filter::is_sleeping(&arg(args, 0), num(args, 1))),
            "isOnDefaultBranch" => json!(sidebar_filter::is_on_default_branch(&arg(args, 0), &arg(args, 1))),
            "hiddenBy" => json!(sidebar_filter::hidden_by_with(&arg(args, 0), &arg::<Vec<sidebar_filter::HideGroup>>(args, 1), &arg(args, 2), |session: &awui_view::session_groups::ProjectSession| args.get(3).and_then(Value::as_array).is_some_and(|ids| ids.contains(&json!(session.id))))),
            "applyHidden" => json!(sidebar_filter::apply_hidden(&arg(args, 0), &arg::<Vec<sidebar_filter::HideGroup>>(args, 1), &arg(args, 2))),
            "provenanceOf" => json!(sidebar_filter::provenance_of(&arg(args, 0), &arg(args, 1))),
            "hideCounts" => json!(sidebar_filter::hide_counts(&arg(args, 0), &arg(args, 1))),
            "botOf" => json!(sidebar_filter::bot_of(&arg(args, 0), if args[1].is_null() { None } else { Some(arg::<Vec<awui_view::session_groups::BotProfile>>(args, 1)) }.as_deref())),
            "quickLabels" => json!(sidebar_filter::QUICK_FILTERS.iter().map(|f| sidebar_filter::quick_label(*f)).collect::<Vec<_>>()),
            "hideLabels" => json!(sidebar_filter::HIDE_GROUPS.iter().map(|g| sidebar_filter::hide_label(*g)).collect::<Vec<_>>()),
            "hideHints" => json!(sidebar_filter::HIDE_GROUPS.iter().map(|g| sidebar_filter::hide_hint(*g)).collect::<Vec<_>>()),
            "constants" => json!({"sleepingAfterMs": sidebar_filter::SLEEPING_AFTER_MS}),
            _ => return None,
        })
    });
}
