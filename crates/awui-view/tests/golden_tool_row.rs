//! `src/shared/tool-row.ts` and `src/shared/output-facts.ts` against `awui_view::tool_row`.
mod common;
use awui_view::tool_row;
use awui_view::turns::ToolItem;
use common::{arg, check, num, str};
use serde_json::Map;
use serde_json::json;

#[test]
fn tool_row_answers_as_the_web_does() {
    check("tool-row", |fun, args| Some(match fun {
        "toolSentence" => json!(tool_row::tool_sentence(&arg::<ToolItem>(args, 0), str(args, 1))),
        "toolFacts" => json!(awui_view::output_facts::tool_facts(&arg::<ToolItem>(args, 0))),
        "toolArgs" => json!(awui_view::output_facts::tool_args(str(args, 0))),
        "testProgress" => json!(awui_view::output_facts::test_progress(str(args, 0))),
        "progressRest" => json!(awui_view::output_facts::test_progress(str(args, 0)).map(|p| p.rest())),
        "toolWords" => json!(tool_row::tool_words(str(args, 0))),
        "orchestrationTool" => json!(tool_row::orchestration_tool(str(args, 0))),
        "awuiDelegation" => json!(tool_row::awui_delegation(args.get(0).and_then(serde_json::Value::as_object).unwrap_or(&Map::new()))),
        "errorLine" => json!(tool_row::error_line(str(args, 0))),
        "commandLine" => json!(tool_row::command_line(str(args, 0), args.get(1).and_then(serde_json::Value::as_f64))),
        "scriptPurpose" => json!(tool_row::script_purpose(str(args, 0), args.get(1).and_then(serde_json::Value::as_f64), args.get(2).and_then(serde_json::Value::as_str))),
        "scriptCallSentence" => json!(tool_row::script_call_sentence(&args[0], str(args, 1))),
        "scriptFacts" => json!(tool_row::script_facts(&arg::<ToolItem>(args, 0))),
        "scriptSource" => json!(tool_row::script_source(&arg::<ToolItem>(args, 0))),
        "isScriptCall" => json!(tool_row::is_script_call(&arg::<ToolItem>(args, 0))),
        "scriptCallKinds" => json!(tool_row::script_call_kinds(&arg::<ToolItem>(args, 0))),
        "scriptSummary" => json!(tool_row::script_summary(&arg::<ToolItem>(args, 0), str(args, 1))),
        "changeFact" => json!(tool_row::change_fact(num(args, 0), num(args, 1))),
        "echoesDiff" => json!(tool_row::echoes_diff(args.get(0).and_then(serde_json::Value::as_str), args.get(1).and_then(|v| v.get("added")).and_then(serde_json::Value::as_f64).unwrap_or(0.0), args.get(1).and_then(|v| v.get("removed")).and_then(serde_json::Value::as_f64).unwrap_or(0.0))),
        "isPlanCall" => json!(tool_row::is_plan_call(str(args, 0), false)),
        "callTime" => json!(tool_row::call_time(num(args, 0))),
        "callDuration" => json!(tool_row::call_duration(&arg::<ToolItem>(args, 0), num(args, 1))),
        _ => return None,
    }))
}
