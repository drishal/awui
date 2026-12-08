//! `src/shared/approval.ts` against `awui_view::approval`.
mod common;
use awui_client::{InteractionAnswer, InteractionRequest};
use awui_view::approval;
use common::{arg, check};
use serde_json::json;

#[test]
fn approval_answers_as_the_web_does() {
    check("approval", |fun, args| {
        let request = || arg::<InteractionRequest>(args, 0);
        Some(match fun {
            "isApproval" => json!(approval::is_approval(&request())),
            "approvalAnswers" => json!(approval::approval_answers(&request())),
            "approvalTimeoutReason" => json!(approval::approval_timeout_reason(&request())),
            "isDenial" => json!(approval::is_denial(&request(), &arg::<InteractionAnswer>(args, 1))),
            _ => return None,
        })
    });
}
