//! `src/web/approval-consequence.ts` against `awui_view::approval_consequence`.
mod common;
use awui_view::approval_consequence::approval_consequence;
use common::{check, str};
use serde_json::json;

#[test]
fn approval_consequence_answers_as_the_web_does() {
    check("approval-consequence", |fun, args| {
        Some(match fun {
            "approvalConsequence" => json!(approval_consequence(str(args, 0))),
            _ => return None,
        })
    });
}
