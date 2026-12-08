//! `src/web/turns.ts` and its recorded chat cases against the TS-shaped `awui_view::turns` fold.
mod common;
use awui_view::turns::{self, ChatItem, ChatStatus, ChangeStat, ModelChoice, Turn, WorkSegment};
use common::{arg, num, str};
use serde_json::{json, Value};

fn items(value: &Value) -> Vec<ChatItem> { serde_json::from_value(value.clone()).expect("chat items decode by kind") }
fn status(value: &Value) -> ChatStatus { serde_json::from_value(value.clone()).expect("chat status") }
fn stat(args: &[Value]) -> ChangeStat { arg(args, 0) }

#[test]
fn turns_answer_as_the_web_does() {
    common::check("turns", |fun, args| {
        let folded = || {
            let run_started_at = args.get(2).and_then(Value::as_f64);
            turns::build_turns(items(&args[0]), status(&args[1]), run_started_at)
        };
        let turn: Option<Turn> = args.first().and_then(|value| serde_json::from_value(value.clone()).ok());
        Some(match fun {
            "buildTurns" => json!(folded()),
            "workSegments" => json!(turns::work_segments(&turn.unwrap())),
            "workAfterSegment" => json!(turns::work_after_segment(&turn.unwrap())),
            "turnOfTool" => json!(turns::turn_of_tool(&arg::<Vec<Turn>>(args, 0), str(args, 1))),
            "segmentStartsOpen" => json!(turns::segment_starts_open(args[0].as_bool().unwrap(), &arg::<WorkSegment>(args, 1))),
            "workCounts" => json!(turns::work_counts(&items(&args[0]))),
            "countParts" => json!(turns::count_parts(&arg(args, 0))),
            "countSummary" => json!(turns::count_summary(&arg(args, 0))),
            "sameChangeStat" => {
                let a: Option<ChangeStat> = arg(args, 0);
                let b: Option<ChangeStat> = arg(args, 1);
                json!(turns::same_change_stat(a.as_ref(), b.as_ref()))
            },
            "changeStatLabel" => json!(turns::change_stat_label(&stat(args), args.get(1).and_then(Value::as_bool).unwrap_or(true))),
            "shortAgo" => json!(turns::short_ago(num(args, 0), num(args, 1), str(args, 2))),
            "modelSwitches" => json!(turns::model_switches(&arg::<Vec<Turn>>(args, 0))),
            "modelName" => json!(turns::model_name(str(args, 0), &arg::<Vec<ModelChoice>>(args, 1))),
            "saysSomething" => json!(turns::says_something(str(args, 0))),
            "readsAsReply" => json!(turns::reads_as_reply(str(args, 0))),
            "latestThought" => json!(turns::latest_thought(&turn.unwrap())),
            "toolLabel" => json!(turns::tool_label(str(args, 0))),
            "isEmojiOnly" => json!(turns::is_emoji_only(str(args, 0))),
            _ => return None,
        })
    });
}
