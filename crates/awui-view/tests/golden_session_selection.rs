//! `src/web/session-selection.ts` against `awui_view::session_selection`.
mod common;
use awui_view::session_selection;
use common::{arg, check, str};
use serde_json::json;
#[test]
fn session_selection_answers_as_the_web_does() {
    check("session-selection", |fun, args| {
        Some(match fun {
            "toggled" => json!(session_selection::toggled(&arg::<Vec<String>>(args, 0), str(args, 1))),
            "ranged" => json!(session_selection::ranged(&arg::<Vec<String>>(args, 0), args.get(1).and_then(serde_json::Value::as_str), str(args, 2))),
            "retained" => json!(session_selection::retained(&arg::<Vec<String>>(args, 0), &arg::<Vec<String>>(args, 1))),
            _ => return None,
        })
    });
}
