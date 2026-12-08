//! `src/web/team.ts` against `awui_view::team`.
mod common;
use awui_view::session_groups::{BotProfile, ProjectSession};
use awui_view::team::{self, DelegatedSpend};
use common::{arg, check, str};
use serde_json::{Value, json};

#[test]
fn team_answers_as_the_web_does() {
    check("team", |fun, args| {
        Some(match fun {
            "TEAM_EMPTY_WORDS" => json!(team::TEAM_EMPTY_WORDS),
            "botOf" => json!(team::bot_of(&arg(args, 0), args.get(1).filter(|v| !v.is_null()).map(|_| arg::<Vec<BotProfile>>(args, 1)).as_deref())),
            "memoryChipWords" => {
                let profile = args.get(0).filter(|v| !v.is_null());
                json!(team::memory_chip_words(profile.and_then(|v| v.get("memoryEnabled")).and_then(Value::as_bool), profile.and_then(|v| v.get("memoryBytes")).and_then(Value::as_f64)))
            }
            "modeWords" => json!(team::mode_words(str(args, 0))),
            "capabilityWords" => json!(team::capability_words(args.get(0).filter(|v| !v.is_null()).map(|_| arg(args, 0)).as_ref(), args.get(1).and_then(Value::as_str))),
            "newestFirstList" => {
                let mut threads = arg::<Vec<team::TeamThread>>(args, 0);
                threads.sort_by(team::newest_first);
                json!(threads.into_iter().map(|thread| thread.session.id).collect::<Vec<_>>())
            }
            "spendWords" => {
                let values = arg::<Vec<Option<awui_client::SessionUsage>>>(args, 0);
                json!(team::spend_words(&values.iter().map(|usage| usage.as_ref()).collect::<Vec<_>>()))
            }
            "threadSpend" => {
                let usage = args.get(0).filter(|v| !v.is_null()).map(|_| arg::<awui_client::SessionUsage>(args, 0));
                let count = args.get(1).and_then(|value| value.get("count")).and_then(Value::as_u64).unwrap_or(0) as usize;
                let child_usage: Option<awui_client::SessionUsage> = args.get(1).and_then(|value| value.get("usage")).filter(|v| !v.is_null()).map(|v| serde_json::from_value(v.clone()).unwrap());
                json!(team::thread_spend(usage.as_ref(), args.get(1).filter(|v| !v.is_null()).map(|_| DelegatedSpend { count, usage: child_usage.as_ref() })))
            }
            "orderBots" => json!(team::order_bots(&arg::<Vec<BotProfile>>(args, 0))),
            "shortModel" => json!(team::short_model(str(args, 0))),
            "threadTitle" => json!(awui_view::plain_title::thread_title(str(args, 0))),
            "buildTeam" => json!(keep_input_harness_shapes(team::build_team(&arg(args, 0)), &args[0])),
            _ => return None,
        })
    });
}

fn keep_input_harness_shapes(model: team::TeamModel, input: &Value) -> Value {
    let mut out = json!(model);
    let input_harnesses = input.get("harnesses").and_then(Value::as_array).cloned().unwrap_or_default();
    let harness_ids = model.bots.iter().map(|bot| bot.harness.as_ref().map(|harness| harness.id.clone())).collect::<Vec<_>>();
    for (bot, id) in out.get_mut("bots").and_then(Value::as_array_mut).into_iter().flatten().zip(harness_ids) {
        if let Some(input) = id.and_then(|id| input_harnesses.iter().find(|harness| harness.get("id").and_then(Value::as_str) == Some(id.as_str()))) {
            bot["harness"] = input.clone();
        }
    }
    out
}
#[allow(dead_code)]
fn session_type_is_reused(_: &ProjectSession) {}
