//! `src/web/work-recap.ts` and the shared `toolFacts` output parsers against `awui_view::work_recap`.
mod common;
use awui_view::turns::{ChatItem, ChatStatus, build_turns};
use awui_view::work_recap;
use awui_view::turns::ToolItem;
use common::{arg, check, str};
use serde_json::{Map, Value, json};

fn tool(over: &Value) -> ToolItem {
    let mut fields = Map::new();
    fields.insert("kind".into(), "tool".into()); fields.insert("id".into(), "t".into()); fields.insert("name".into(), "command".into());
    fields.insert("args".into(), json!({"command":"npm test"})); fields.insert("status".into(), "done".into()); fields.insert("output".into(), "".into());
    fields.insert("truncated".into(), false.into()); fields.insert("category".into(), "command".into()); fields.insert("summary".into(), "".into()); fields.insert("paths".into(), json!([]));
    fields.extend(over.as_object().unwrap().clone());
    if let Some(args) = fields.get_mut("args") {
        if !args.is_string() { *args = Value::String(args.to_string()); }
    }
    serde_json::from_value(Value::Object(fields)).unwrap()
}

#[test]
fn work_recap_answers_as_the_web_does() {
    check("work-recap", |fun, args| {
        let folded = || build_turns(arg::<Vec<ChatItem>>(args, 0), ChatStatus::Idle, None);
        Some(match fun {
            "recapOf" => {
                let turns = folded();
                json!(turns.first().and_then(|turn| work_recap::recap_of(turn, str(args, 1), &mut Default::default())))
            }
            "buildComposerRecap" => json!(work_recap::build_composer_recap(&folded(), str(args, 1), &mut Default::default())),
            "recapCounts" => json!(work_recap::recap_counts(&arg(args, 0))),
            "toolFacts" => json!(work_recap::tool_facts(&tool(&args[0]))),
            _ => return None,
        })
    });
}
