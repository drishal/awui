//! `src/web/find.ts` against `awui_view::find`, with tool-row text recorded alongside the turn.
mod common;
use awui_view::{find, turns::Turn};
use common::{arg, check, num, str};
use serde_json::{Map, Value, json};

fn turns(args: &[Value]) -> Vec<(Turn, Map<String, Value>)> {
    arg::<Vec<Value>>(args, 0).into_iter().map(|mut value| {
        let sentences = value.as_object_mut().unwrap().remove("sentences").unwrap_or_default().as_object().cloned().unwrap_or_default();
        (serde_json::from_value(value).unwrap(), sentences)
    }).collect()
}

#[test]
fn find_answers_as_the_web_does() {
    check("find", |fun, args| {
        Some(match fun {
            "findOffsets" => json!(find::find_offsets(str(args, 0), str(args, 1))),
            "findSnippet" => json!(find::find_snippet(str(args, 0), str(args, 1), args.get(2).and_then(Value::as_u64).unwrap_or(36) as usize)),
            "findTurns" => {
                let turns = turns(args);
                json!(find::find_turns(&turns.iter().map(|(turn, _)| turn.clone()).collect::<Vec<_>>(), str(args, 1), args.get(2).and_then(Value::as_u64).unwrap_or(36) as usize, |tool| find::ToolSentence {
                    text: turns.iter().flat_map(|(_, sentences)| sentences.get(&tool.id)).next().and_then(|s| s.get("text")).and_then(Value::as_str).unwrap_or_default().into(),
                    facts: turns.iter().flat_map(|(_, sentences)| sentences.get(&tool.id)).next().and_then(|s| s.get("facts")).cloned().map(|s| serde_json::from_value(s).unwrap()).unwrap_or_default(),
                    error: turns.iter().flat_map(|(_, sentences)| sentences.get(&tool.id)).next().and_then(|s| s.get("error")).and_then(Value::as_str).map(Into::into),
                }))
            }
            "foldsToOpen" => {
                let turns = turns(args);
                json!(find::folds_to_open(&turns.iter().map(|(turn, _)| turn.clone()).collect::<Vec<_>>(), str(args, 1), |tool| find::ToolSentence {
                    text: turns.iter().flat_map(|(_, sentences)| sentences.get(&tool.id)).next().and_then(|s| s.get("text")).and_then(Value::as_str).unwrap_or_default().into(),
                    facts: turns.iter().flat_map(|(_, sentences)| sentences.get(&tool.id)).next().and_then(|s| s.get("facts")).cloned().map(|s| serde_json::from_value(s).unwrap()).unwrap_or_default(),
                    error: turns.iter().flat_map(|(_, sentences)| sentences.get(&tool.id)).next().and_then(|s| s.get("error")).and_then(Value::as_str).map(Into::into),
                }))
            }
            "stepMatch" => json!(find::step_match(num(args, 0), num(args, 1), num(args, 2) as i64)),
            _ => return None,
        })
    });
}
