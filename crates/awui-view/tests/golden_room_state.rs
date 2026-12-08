//! `src/web/room-state.ts` against `awui_view::room_state`.
mod common;
use awui_view::room_state;
use common::{arg, check, str};
use serde_json::{Value, json};

#[test]
fn room_state_answers_as_the_web_does() {
    check("room-state", |fun, args| {
        Some(match fun {
            "DEFAULT_BUDGETS" => room_state::default_budgets(),
            "budgetsOf" => room_state::budgets_of(&args[0]),
            "isLiveTurn" => json!(room_state::is_live_turn(args.get(0).filter(|v| !v.is_null()))),
            "roomStateFromSnapshot" => json!(room_state::room_state_from_snapshot(&args[0], str(args, 1))),
            "applyEvents" => {
                let state = args.get(0).filter(|v| !v.is_null()).map(|_| arg::<room_state::RoomState>(args, 0));
                json!(room_state::apply_events(state.as_ref(), &arg::<Vec<Value>>(args, 1)))
            }
            "prependRecords" => json!(room_state::prepend_records(&arg(args, 0), &arg::<Vec<Value>>(args, 1))),
            "oldestSeq" => json!(room_state::oldest_seq(&arg(args, 0))),
            "liveInvocations" => json!(room_state::live_invocations(&arg(args, 0))),
            "findMember" => json!(room_state::find_member(args.get(0).filter(|v| !v.is_null()), str(args, 1))),
            _ => return None,
        })
    });
}
