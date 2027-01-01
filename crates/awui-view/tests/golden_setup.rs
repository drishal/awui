//! `src/web/setup.ts` against `awui_view::setup`.
mod common;
use awui_api::{HarnessStatus, SetupInfo};
use awui_view::setup::{self, SetupAction, SetupRow};
use common::{arg, check, str};
use serde_json::{Value, json};

fn told(rows: &[SetupRow]) -> Vec<Value> {
    rows.iter().map(|row| json!({
        "id": row.harness.id, "line": row.line, "caution": row.caution, "ready": row.ready, "page": row.page,
        "action": row.action.map(|action| match action { SetupAction::SignIn => "sign-in", SetupAction::Cancel => "cancel", SetupAction::Check => "check", SetupAction::Install => "install" }),
    })).collect()
}

#[test]
fn setup_answers_as_the_web_does() {
    check("setup", |fun, args| {
        let harnesses = || arg::<Vec<HarnessStatus>>(args, 0);
        Some(match fun {
            "rows" => {
                let rows = setup::setup_rows(&harnesses(), arg::<Option<SetupInfo>>(args, 1).as_ref());
                json!({ "found": told(&rows.found), "others": told(&rows.others) })
            }
            "toggle" => {
                let rows = setup::setup_rows(&harnesses(), arg::<Option<SetupInfo>>(args, 1).as_ref());
                json!(setup::setup_toggle(&rows.found, &arg::<Vec<String>>(args, 2), str(args, 3), args[4].as_bool().unwrap()))
            }
            "patch" => setup::setup_patch(&arg::<Vec<String>>(args, 1), str(args, 2), str(args, 3), &harnesses()),
            "waiting" => json!(setup::setup_waiting(arg::<Option<SetupInfo>>(args, 0).as_ref())),
            _ => return None,
        })
    });
}
