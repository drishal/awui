//! `src/web/approval-fold.ts` against `awui_view::approval_fold`.
mod common;
use awui_view::approval_fold::{fold_request, InteractionAnswer};
use awui_view::turns::InteractionRequest;
use common::{arg, check};
use serde_json::json;

#[test]
fn approval_fold_answers_as_the_web_does() {
    check("approval-fold", |fun, args| {
        Some(match fun {
            "foldRequest" => json!(fold_request(&arg::<InteractionRequest>(args, 0), &arg::<InteractionAnswer>(args, 1))),
            _ => return None,
        })
    });
}
