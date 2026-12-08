//! `src/web/notice-name.ts` against `awui_view::notice_name`.
mod common;
use awui_client::Workspace;
use awui_view::notice_name::notice_text;
use awui_view::session_groups::ProjectSession;
use common::{arg, check};
use serde_json::json;

#[test]
fn notice_name_answers_as_the_web_does() {
    check("notice-name", |fun, args| {
        Some(match fun {
            // The golden clock and old-date label are the locale/environment inputs the pure port needs.
            "noticeText" => json!(notice_text(&arg::<ProjectSession>(args, 0), &arg::<String>(args, 1), &arg::<Vec<ProjectSession>>(args, 2), &arg::<Vec<Workspace>>(args, 3), 1_767_268_800_000.0, "12/1/2025")),
            _ => return None,
        })
    });
}
