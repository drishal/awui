//! `src/web/cold-resume.ts` against `awui_view::cold_resume`.
mod common;
use awui_view::cold_resume::{cold_resume_hint, cold_resume_text, last_activity, span, ColdResumeHint, ColdResumeInput};
use awui_view::turns::ChatItem;
use common::{arg, check, num};
use serde_json::json;

#[test]
fn cold_resume_answers_as_the_web_does() {
    check("cold-resume", |fun, args| {
        Some(match fun {
            "coldResumeHint" => {
                let input = arg::<ColdResumeInput>(args, 0);
                json!(cold_resume_hint(&input, input.now.unwrap_or(0.0)))
            }
            "coldResumeText" => json!(cold_resume_text(&arg::<ColdResumeHint>(args, 0))),
            "lastActivity" => json!(last_activity(&arg::<Vec<ChatItem>>(args, 0))),
            "span" => json!(span(num(args, 0))),
            _ => return None,
        })
    });
}
