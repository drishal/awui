//! `src/web/dashboard.ts` against `awui_view::dashboard`.
mod common;
use awui_view::dashboard::{self, BoardColumns};
use awui_view::session_groups::ProjectSession;
use common::{arg, check};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[test]
fn dashboard_answers_as_the_web_does() {
    check("dashboard", |fun, args| {
        Some(match fun {
            "prStateOf" => json!(dashboard::pr_state_of(arg::<Option<dashboard::PullRequestShape>>(args, 0).as_ref())),
            "columnOf" => json!(dashboard::column_of_with(&arg(args, 0), |_session| args.get(1).and_then(Value::as_bool).unwrap_or_else(|| awui_view::session_groups::is_working(_session.status.as_ref())))),
            "roomColumnOf" => json!(dashboard::room_column_of(&arg(args, 0))),
            "boardCards" => {
                let working = args.get(1).and_then(|opts| opts.get("forcedWorking")).and_then(Value::as_bool);
                json!(dashboard::board_cards_with(&arg(args, 0), &args.get(1).map(|_| arg(args, 1)).unwrap_or_default(), |session: &ProjectSession| working.unwrap_or_else(|| awui_view::session_groups::is_working(session.status.as_ref()))))
            }
            "boardCounts" => json!(dashboard::board_counts(&arg::<BoardColumns<Value>>(args, 0))),
            "boardRooms" => json!(dashboard::board_rooms(&arg::<Vec<dashboard::RoomSummary>>(args, 0), &args.get(1).map(|_| arg(args, 1)).unwrap_or_default())),
            "boardBots" => json!(dashboard::board_bots(&arg(args, 0), if args.get(1).is_none_or(Value::is_null) { None } else { Some(arg::<Vec<awui_view::session_groups::BotProfile>>(args, 1)) }.as_deref())),
            "cardTitle" => json!(dashboard::card_title(&arg(args, 0))),
            "prBadge" => json!(dashboard::pr_badge(&arg(args, 0), if args.get(1).is_none_or(Value::is_null) { None } else { Some(arg::<BTreeMap<String, Option<dashboard::PullRequestShape>>>(args, 1)) }.as_ref())),
            "boardProjects" => json!(dashboard::board_projects(&arg(args, 0))),
            "childHost" => json!(dashboard::child_host(&arg(args, 0))),
            "cardStatusLine" => json!(dashboard::card_status_line(&arg(args, 0))),
            "constants" => json!({
                "columns": dashboard::BOARD_COLUMNS,
                "titles": dashboard::BOARD_TITLES.into_iter().collect::<BTreeMap<_, _>>(),
                "empty": dashboard::BOARD_EMPTY.into_iter().collect::<BTreeMap<_, _>>(),
                "filters": dashboard::PR_FILTERS,
                "filterLabels": dashboard::PR_FILTER_LABELS.into_iter().collect::<BTreeMap<_, _>>(),
            }),
            _ => return None,
        })
    });
}
