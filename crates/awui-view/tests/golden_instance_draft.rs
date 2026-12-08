//! `src/web/instance-draft.ts` against `awui_view::instance_draft`.
mod common;
use awui_view::instance_draft;
use common::{arg, check, num, str};
use serde_json::{json, Value};

#[test]
fn instance_draft_answers_as_the_web_does() {
    check("instance-draft", |fun, args| {
        Some(match fun {
            "instanceIdFor" => json!(instance_draft::instance_id_for(str(args, 0), str(args, 1), arg::<Vec<String>>(args, 2).as_slice())),
            "instanceLaunchDraft" => {
                let draft = instance_draft::instance_launch_draft(str(args, 0), str(args, 1));
                json!({
                    "command": draft.command,
                    "args": draft.args,
                    "env": draft.env.iter().map(|row| json!({"name": row.name, "value": row.value, "stored": row.stored})).collect::<Vec<_>>(),
                })
            }
            "instancesIssue" => json!(instance_draft::instances_issue(arg::<Vec<awui_client::HarnessInstanceSettings>>(args, 0).as_slice())),
            _ => return None,
        })
    });
}

#[test]
fn num_helper_reads_numbers() {
    assert_eq!(num(&[json!(1)], 0), 1.0);
}
