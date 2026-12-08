//! `src/web/handoff.ts` and its shared contract against `awui_view::handoff`.
mod common;
use awui_view::handoff::{self};
use common::{arg, check, num, str};
use serde_json::{Map, Value, json};

fn available_from_callback(args: &[serde_json::Value]) -> Vec<String> {
    args[0].get("available").and_then(Value::as_array).map(|ids| ids.iter().filter_map(|id| id.as_str().map(Into::into)).collect()).unwrap_or_default()
}

#[test]
fn handoff_answers_as_the_web_does() {
    check("handoff", |fun, args| {
        Some(match fun {
            "constants" => json!({
                "HANDOFF_LABELS": Map::from_iter(handoff::HANDOFF_LABELS.into_iter().map(|(key, value)| (key.to_string(), Value::String(value.to_string())))),
                "HANDOFF_HINTS": Map::from_iter(handoff::HANDOFF_HINTS.into_iter().map(|(key, value)| (key.to_string(), Value::String(value.to_string())))),
                "HANDOFF_NOTES": Map::from_iter(handoff::HANDOFF_NOTES.into_iter().map(|(key, value)| (key.to_string(), Value::String(value.to_string())))),
                "HANDOFF_SHORT_HINTS": Map::from_iter(handoff::HANDOFF_SHORT_HINTS.into_iter().map(|(key, value)| (key.to_string(), Value::String(value.to_string())))),
                "HANDOFF_BUSY": handoff::HANDOFF_BUSY,
                "HANDOFF_STOP": handoff::HANDOFF_STOP,
                "HANDOFF_STOPPING": handoff::HANDOFF_STOPPING,
                "HANDOFF_TOO_LATE": handoff::HANDOFF_TOO_LATE,
                "HANDOFF_WRITTEN_ROW": handoff::HANDOFF_WRITTEN_ROW,
                "HANDOFF_WRITTEN_CHOOSE": handoff::HANDOFF_WRITTEN_CHOOSE,
                "BRIEFING_MAX_CHARS": handoff::BRIEFING_MAX_CHARS,
                "BRIEFING_MIN_CHARS": handoff::BRIEFING_MIN_CHARS,
                "BRIEFING_HEADINGS": handoff::BRIEFING_HEADINGS,
            }),
            "canCopy" => json!(handoff::can_copy(&args[0])),
            "howFor" => json!(handoff::how_for(&args[0])),
            "howAllowed" => json!(handoff::how_allowed(str(args, 0), &args[1])),
            "handoffChoice" => json!(handoff::handoff_choice(&args[0])),
            "cannotCopyReason" => json!(handoff::cannot_copy_reason(str(args, 0))),
            "handoffRequestBody" => handoff::handoff_request_body(str(args, 0), &args[1], args.get(2).and_then(Value::as_str)),
            "handoffNotice" => json!(handoff::handoff_notice(&args[0])),
            "handoffWhere" => json!(handoff::handoff_where(str(args, 0))),
            "handoffModelName" => json!(handoff::handoff_model_name(args[0]["model"].as_str(), args[0]["models"].as_array().map(Vec::as_slice).unwrap_or_default())),
            "handoffFailureText" => json!(handoff::handoff_failure_text(str(args, 0), &args[1], args.get(2).and_then(Value::as_bool).unwrap_or(false))),
            "handoffAnswered" => json!(handoff::handoff_answered(args[0]["status"].as_i64().unwrap_or_default(), args[0]["code"].as_str().unwrap_or_default())),
            "limitedHarnessNames" => json!(handoff::limited_harness_names(&args[0])),
            "writerHarnesses" => json!(handoff::writer_harnesses(&arg::<Vec<Value>>(args, 0), args[1]["includeWebOnly"].as_bool().unwrap_or(false))),
            "defaultWriter" => json!(handoff::default_writer(args[0]["source"].as_str().unwrap_or_default(), args[0]["sourceModel"].as_str(), args[0]["sourceLimited"].as_bool().unwrap_or(false), args[0]["target"].as_str().unwrap_or_default(), args[0]["targetModel"].as_str(), args[0]["targetLimited"].as_bool().unwrap_or(false), &available_from_callback(args))),
            "handoffSource" => json!(handoff::handoff_source(&args[0], &arg::<Vec<Value>>(args, 1))),
            "handoffLimited" => json!(handoff::handoff_limited(&arg(args, 0), &args[1])),
            "planWriter" => json!(handoff::plan_writer(&serde_json::from_value::<handoff::HandoffSource>(args[0]["source"].clone()).unwrap(), &args[0]["limits"], args[0]["target"]["id"].as_str().unwrap_or_default(), args[0]["target"]["displayName"].as_str().unwrap_or_default(), args[0]["target"]["model"].as_str(), args[0]["target"]["limited"].as_bool().unwrap_or(false), &serde_json::from_value::<Vec<Value>>(args[0]["harnesses"].clone()).unwrap_or_default(), args[0]["includeWebOnly"].as_bool().unwrap_or(false))),
            "elapsedClock" => json!(handoff::elapsed_clock(num(args, 0))),
            "handoffWriting" => json!(handoff::handoff_writing(num(args, 0))),
            "handoffWritingTo" => json!(handoff::handoff_writing_to(str(args, 0), num(args, 1))),
            "handoffBusyFor" => json!(handoff::handoff_busy_for(str(args, 0))),
            "handoffWrittenRow" => json!(handoff::handoff_written_row(str(args, 0), args.get(1).and_then(Value::as_str))),
            "handoffStopPath" => json!(handoff::handoff_stop_path(str(args, 0))),
            "handoffBlocked" => json!(handoff::handoff_blocked(args[0]["hasSession"].as_bool().unwrap_or(false), args[0]["turns"].as_u64().unwrap_or_default() as usize, args[0]["hasDraft"].as_bool().unwrap_or(false))),
            _ => return None,
        })
    });
}
