//! `src/shared/interaction-form.ts` against `awui_view::interaction_form`.
mod common;
use awui_view::interaction_form;
use common::{check, num, str};
use serde_json::json;

#[test]
fn interaction_form_answers_as_the_web_does() {
    check("interaction-form", |fun, args| {
        Some(match fun {
            "clampInteractionFormHeight" => json!(interaction_form::clamp_interaction_form_height(num(args, 0))),
            "interactionFormDocument" => json!(interaction_form::interaction_form_document(str(args, 0), str(args, 1))),
            "readInteractionFormSubmit" => json!(interaction_form::read_interaction_form_submit(&args[0])),
            "readInteractionFormCancel" => json!(interaction_form::read_interaction_form_cancel(&args[0])),
            "readInteractionFormHeight" => json!(interaction_form::read_interaction_form_height(&args[0])),
            _ => return None,
        })
    });
}
