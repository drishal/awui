//! The pure parts of `src/web/sessions.ts` against `awui_view::sessions`.
mod common;
use awui_client::SessionsOverview;
use awui_view::sessions;
use common::{arg, check, str};
use serde_json::json;

#[test]
fn sessions_answers_as_the_web_does() {
    check("sessions", |fun, args| {
        Some(match fun {
            "markSession" => json!(sessions::mark_session(&args[0], str(args, 1), args[2].as_object().unwrap())),
            "orderSessions" => json!(sessions::order_sessions(&args[0], str(args, 1), &arg::<Vec<String>>(args, 2))),
            "herdrBusy" => json!(sessions::herdr_busy(&arg::<SessionsOverview>(args, 0))),
            _ => return None,
        })
    });
}
