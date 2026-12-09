//! `src/shared/overview-events.ts` against `awui_view::overview_events`.
mod common;
use awui_view::{dashboard::RoomSummary, overview_events, session_groups::SessionsOverview};
use common::{arg, check};
use serde_json::json;

#[test]
fn overview_events_answer_as_the_web_does() {
    check("overview-events", |fun, args| {
        Some(match fun {
            "mergeSessionOverview" => json!(overview_events::merge_session_overview(&arg::<SessionsOverview>(args, 0), args.get(1).unwrap())),
            "mergeRoomOverview" => json!(overview_events::merge_room_overview(&arg::<Vec<RoomSummary>>(args, 0), args.get(1).unwrap())),
            _ => return None,
        })
    });
}
