//! `src/web/session-state.ts` against `awui_view::session_state`.
mod common;
use awui_view::session_state;
use common::{arg, check, num};
use serde_json::json;

#[test]
fn session_state_answers_as_the_web_does() {
    check("session-state", |fun, args| {
        Some(match fun {
            "rowSubline" => json!(session_state::row_subline(&arg(args, 0), &arg(args, 1))),
            "rowTitle" => json!(session_state::row_title(&arg(args, 0), &arg(args, 1))),
            "originWords" => json!(session_state::origin_words(&arg(args, 0))),
            "drawsMarkColumn" => json!(session_state::draws_mark_column(&arg::<Vec<awui_view::session_groups::ProjectSession>>(args, 0))),
            "rowState" => json!(session_state::row_state(&arg(args, 0), &arg(args, 1))),
            "runElapsed" => json!(session_state::run_elapsed(&arg(args, 0), num(args, 1))),
            _ => return None,
        })
    });
}
