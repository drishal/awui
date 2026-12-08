//! `src/web/launch-draft.ts` against `awui_view::launch_draft`.
mod common;
use awui_view::launch_draft::{self as l, LaunchDraft};
use common::{arg, check, str};
use serde_json::json;

#[test]
fn launch_draft_answers_as_the_web_does() {
    check("launch-draft", |fun, args| match fun {
        "launchDraftOf" => Some(json!(l::launch_draft_of(&arg(args, 0)))),
        "launchChanged" => Some(json!(l::launch_changed(&arg::<LaunchDraft>(args, 0), &arg(args, 1)))),
        "launchPatchOf" => Some(l::launch_patch_of(str(args, 0), &arg(args, 1))),
        "launchIssue" => Some(json!(l::launch_issue(&arg(args, 0)))),
        _ => None,
    });
}
