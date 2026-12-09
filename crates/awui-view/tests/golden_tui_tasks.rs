//! The delegated and Team row selectors against their TypeScript originals.
mod common;
use awui_view::tui_tasks::*;
use common::{arg, check, num, str};
use serde_json::{Value, json};

// The golden protocol DTO omits scalar fields that the full transport types require.
fn harness(input: &Value) -> awui_client::HarnessStatus {
    awui_client::HarnessStatus { id: input["id"].as_str().unwrap_or_default().into(), display_name: input["displayName"].as_str().unwrap_or_default().into(), base_id: None, available: input["available"].as_bool().unwrap_or(false), version: None, version_detail: None, reason: input.get("reason").cloned().filter(|v| !v.is_null()).and_then(|v| v.as_str().map(Into::into)), warnings: vec![], capabilities: awui_client::HarnessCapabilities { supports_permission_mode: input["capabilities"]["supportsPermissionMode"].as_bool().unwrap_or(false), read_only_harness: input["capabilities"]["readOnlyHarness"].as_bool().unwrap_or(false), web_only: input["capabilities"]["webOnly"].as_bool().unwrap_or(false), ..Default::default() }, overrides: Default::default(), accent: "link".into(), enabled: None, setup_command: None, icon: None }
}

fn bot(input: &Value) -> awui_view::team::TeamBot {
    let mut out: awui_view::team::TeamBot = serde_json::from_value({ let mut value = input.clone(); value["harness"] = Value::Null; value }).unwrap();
    if !input["harness"].is_null() { out.harness = Some(harness(&input["harness"])); }
    out.threads.iter_mut().for_each(|thread| thread.session.updated_at = None);
    out
}

fn model(input: &Value) -> awui_view::team::TeamModel {
    awui_view::team::TeamModel { bots: input["bots"].as_array().unwrap_or(&vec![]).iter().map(bot).collect(), rooms: vector_from(input["rooms"].clone()) }
}

fn vector_from<T: serde::de::DeserializeOwned>(value: Value) -> Vec<T> { serde_json::from_value(value).unwrap_or_default() }

fn thread(input: &Value) -> awui_view::team::TeamThread {
    let mut thread: awui_view::team::TeamThread = serde_json::from_value(input.clone()).unwrap();
    thread.session.updated_at = None;
    thread
}

fn rows(input: &Value) -> Vec<TeamRow> {
    input.as_array().unwrap_or(&vec![]).iter().map(|row| match row["kind"].as_str() {
        Some("bot") => TeamRow::Bot { key: row["key"].as_str().unwrap_or_default().into(), bot: bot(&row["bot"]) },
        Some("thread") => TeamRow::Thread { key: row["key"].as_str().unwrap_or_default().into(), bot: bot(&row["bot"]), thread: thread(&row["thread"]) },
        _ => panic!("a terminal TeamRow kind is expected"),
    }).collect()
}

// A JS-defined optional field stays absent, exactly as the earlier web-shaped goldens do.
fn rows_shape(rows: Vec<TeamRow>, source: &Value) -> Value {
    json!(rows.into_iter().map(|row| { let source = &source["bots"][0]; row_shape(row, source) }).collect::<Vec<_>>())
}

fn row_shape(row: TeamRow, source: &Value) -> Value {
    let mut bot = json!({});
    for key in ["id", "name", "role", "harnessId", "harness", "model", "thinkingLevel", "permissionMode", "deleted", "capability", "spend", "threads", "routines"] {
        if source.get(key).is_some() { bot[key] = source[key].clone(); }
    }
    for (thread, source) in bot["threads"].as_array_mut().into_iter().flatten().zip(source["threads"].as_array().unwrap_or(&vec![])) { thread["session"] = source["session"].clone(); }
    match row {
        TeamRow::Bot { key, .. } => json!({"kind":"bot", "key":key, "bot":bot}),
        TeamRow::Thread { key, thread, .. } => json!({"kind":"thread", "key":key, "bot":bot, "thread":{ "harnessName":thread.harness_name, "model":thread.model, "session":source["threads"][0]["session"] }}),
    }
}

#[test]
fn tui_tasks_answer_as_typescript_does() {
    check("tui-tasks", |fun, args| {
        Some(match fun {
            "taskRows" => json!(task_rows(&arg::<Vec<awui_view::delegated_tasks::DelegatedTaskView>>(args, 0), num(args, 1), |id| if str(args, 2) == "upper" { id.to_ascii_uppercase() } else { id.into() })),
            "moveRow" => json!(move_row(num(args, 0) as usize, num(args, 1) as usize, num(args, 2) as i32)),
            "rowWindow" => json!(row_window(num(args, 0) as usize, num(args, 1) as usize, num(args, 2) as usize)),
            "workerCount" => json!(worker_count(num(args, 0) as usize)),
            "clockNote" => json!(clock_note(&arg(args, 0))),
            "teamRows" => rows_shape(team_rows(&model(&args[0]), &arg::<Vec<String>>(args, 1).into_iter().collect()), &args[0]),
            "botFacts" => json!(bot_facts(&bot(&args[0]))),
            "threadName" => json!(thread_name(&thread(&args[0]))),
            "threadFacts" => json!(thread_facts(&thread(&args[0]))),
            "teamBotKey" => json!(team_bot_key(&bot(&args[0]))),
            "teamCounts" => json!(team_counts(&model(&args[0]))),
            "moveTeam" => json!(move_team(&rows(&args[0]), num(args, 1) as usize, num(args, 2) as i32)),
            "teamFold" => json!(team_fold(&arg::<Vec<String>>(args, 0).into_iter().collect(), str(args, 1), args[2].as_bool().unwrap_or(false)).into_iter().collect::<Vec<_>>()),
            "toggleTeamFold" => json!(toggle_team_fold(&arg::<Vec<String>>(args, 0).into_iter().collect(), str(args, 1)).into_iter().collect::<Vec<_>>()),
            "openThreadReason" => json!(open_thread_reason(&args[0].as_array().unwrap_or(&vec![]).iter().map(harness).collect::<Vec<_>>(), &thread(&args[1]))),
            "taggedSessions" => {
                let sessions = tagged_sessions(&arg::<Vec<_>>(args, 0));
                json!(sessions.iter().map(|session| args[0].as_array().unwrap_or(&vec![]).iter().find(|candidate| candidate["id"] == session.id).unwrap_or(&Value::Null).clone()).collect::<Vec<_>>())
            }
            _ => return None,
        })
    });
}
