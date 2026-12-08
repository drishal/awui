//! `src/web/starter-team.ts` against `awui_view::starter_team`.
mod common;
use awui_client::{HarnessCapabilities, HarnessStatus};
use awui_view::starter_team::{self, StarterCreated, ValueMember};
use common::{arg, check, str};
use serde_json::{Value, json};
use std::cell::RefCell;

fn harness(input: &Value) -> HarnessStatus {
    HarnessStatus { id: input["id"].as_str().unwrap_or_default().into(), display_name: input["displayName"].as_str().unwrap_or_default().into(), base_id: None, available: input["available"].as_bool().unwrap_or(false), version: None, version_detail: None, reason: input.get("reason").cloned().filter(|v| !v.is_null()).and_then(|v| v.as_str().map(Into::into)), warnings: vec![], capabilities: HarnessCapabilities { supports_permission_mode: input["capabilities"]["supportsPermissionMode"].as_bool().unwrap_or(false), read_only_harness: input["capabilities"]["readOnlyHarness"].as_bool().unwrap_or(false), ..Default::default() }, overrides: Default::default(), accent: "link".into(), enabled: None, setup_command: None, icon: None }
}

#[test]
fn starter_team_answers_as_the_web_does() {
    check("starter-team", |fun, args| {
        Some(match fun {
            "editingHarnesses" => {
                let input = arg::<Vec<Value>>(args, 0);
                let selected = starter_team::editing_harnesses(&input.iter().map(harness).collect::<Vec<_>>()).iter().map(|harness| harness.id.clone()).collect::<Vec<_>>();
                json!(input.iter().filter(|input| selected.iter().any(|harness| harness == input["id"].as_str().unwrap_or_default())).collect::<Vec<_>>())
            }
            "defaultSeats" => json!(starter_team::default_seats(&arg::<Vec<Value>>(args, 0).iter().map(harness).collect::<Vec<_>>())),
            "nextRole" => json!(starter_team::next_role(&arg::<Vec<starter_team::SpecialistSeat>>(args, 0))),
            "seatWords" => json!(starter_team::seat_words(&arg(args, 0), &arg::<Vec<Value>>(args, 1).iter().map(harness).collect::<Vec<_>>())),
            "starterPlan" => {
                let seats: Vec<starter_team::SpecialistSeat> = serde_json::from_value(args[0]["seats"].clone()).unwrap();
                json!(starter_team::starter_plan(args[0]["chiefModel"].as_str(), &seats))
            }
            "removeStarterTeam" => {
                let created = arg::<StarterCreated>(args, 0);
                let opts = args.get(1).cloned().unwrap_or_else(|| json!({}));
                let members: Vec<ValueMember> = serde_json::from_value(opts.get("members").cloned().unwrap_or_else(|| json!([]))).unwrap();
                let failed = opts["failMembers"].as_bool().unwrap_or(false);
                let calls = RefCell::new(vec!["members".to_string()]);
                let remove = |id: &str| { calls.borrow_mut().push(format!("remove:{id}")); if opts["failRemove"].as_array().into_iter().flatten().any(|failed| failed.as_str() == Some(id)) { Err("refused".into()) } else { Ok(true) } };
                let delete = |id: &str| { calls.borrow_mut().push(format!("delete:{id}")); if opts["failDelete"].as_array().into_iter().flatten().any(|failed| failed.as_str() == Some(id)) { Err("refused".into()) } else { Ok(true) } };
                let archive = |_: &str| { calls.borrow_mut().push("archive".into()); if opts["failArchive"].as_bool().unwrap_or(false) { Err("refused".into()) } else { Ok(true) } };
                let result = starter_team::remove_starter_team(&created, &members, failed, &remove, &delete, &archive);
                json!({"result":result,"calls":calls.into_inner()})
            }
            "recordStarterTeam" => starter_team::record_starter_team(&args[0], &arg(args, 1)),
            "starterTeamOf" => json!(starter_team::starter_team_of(&args[0], str(args, 1))),
            "forgetStarterTeam" => starter_team::forget_starter_team(&args[0], str(args, 1)),
            "constants" => json!({"STARTER_ROOM_NAME":starter_team::STARTER_ROOM_NAME,"STARTER_CHIEF_NAME":starter_team::STARTER_CHIEF_NAME,"STARTER_CHIEF_HARNESS":starter_team::STARTER_CHIEF_HARNESS,"MAX_SPECIALISTS":starter_team::MAX_SPECIALISTS,"SPECIALIST_ROLES":starter_team::SPECIALIST_ROLES,"ROLE_NAMES":{"researcher":"Researcher","implementer":"Implementer","critic":"Reviewer"}}),
            _ => return None,
        })
    });
}
