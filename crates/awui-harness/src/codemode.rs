//! Pi codemode inner calls: native child tool results merge into the owning script's
//! normalized `ScriptInfo`. Unlike result summaries, live results carry useful native
//! details, output, and errors; those are never mistaken for the outer script's output.
use serde_json::{Value,json};
use crate::types::TodoItem;

const MAX_CALLS: usize = 64;

/// omp's `eval` uses a cell's recorded invocations in `changes`. Every entry names a tool
/// and its own args; it is not a file-diff record, even though the field name says "changes".
pub fn omp_changes(details: Option<&Value>) -> Value {
    let calls = details.and_then(|details| details.get("changes")).and_then(Value::as_array).into_iter().flatten().enumerate().flat_map(|(at, raw)| {
        let name = raw.get("tool")?.as_str()?;
        let arguments = raw.get("args").filter(|args| args.is_object())?.clone();
        // An entry without an exit is a preview of a change, not a call that ran.
        let status = if raw.get("exitCode")?.as_f64()? == 0.0 { "ok" } else { "error" };
        let mut row = json!({"id":format!("change-{at}"),"name":name,"arguments":arguments,"status":status});
        if let Some(error) = raw.get("inner").and_then(|inner| inner.get("error")).and_then(Value::as_str) { row["error"] = json!(error); }
        Some(row)
    }).collect::<Vec<_>>();
    json!({"calls":calls})
}

/// One bounded normalized native inner row. The result paths are shared with direct
/// codemode's recorded call rows and Pi's nested `parentToolCallId` updates.
pub fn call(row: &Value) -> Option<Value> {
    let name = row.get("name")?.as_str()?;
    let id = row.get("id")?.as_str()?;
    let parsed = row.get("arguments").cloned().or_else(|| row.get("args").and_then(|args| match args { Value::String(text) => serde_json::from_str::<Value>(text).ok(), other => Some(other.clone()) })).unwrap_or(Value::Null);
    let args = match row.get("arguments") {
        Some(Value::String(text)) => text.clone(),
        None => match row.get("args") { Some(Value::String(text)) => text.clone(), Some(value) => value.to_string(), None => String::new() },
        Some(Value::Null) => String::new(),
        Some(value) => value.to_string(),
    };
    let paths = crate::chats::tool_paths(&parsed);
    let summary = {
        let summary = crate::chats::tool_summary(&parsed, name);
        // A preview that no longer parses still names its target in its first characters.
        if summary.is_empty() && parsed.is_null() { cut(&args, 120) } else { summary }
    };
    let mut result = json!({"id":id,"name":name,"args":cut(&args, 1000),"category":crate::tool_kind::tool_category(name).as_str(),"summary":summary,"paths":paths,
        "status":match row.get("status").and_then(Value::as_str).unwrap_or("running") { "ok"|"done" => "done", "error" => "error", "running" => "running", _ => "stopped" }});
    for key in ["details","output"] { if let Some(value) = row.get(key) { result[key] = value.clone(); } }
    if let Some(duration) = row.get("durationMs").and_then(Value::as_f64) { result["durationMs"] = json!(duration.round() as i64); }
    if let Some(error) = row.get("error").and_then(Value::as_str).filter(|error| !error.trim().is_empty()) { result["error"] = json!(cut(error.trim(), 500)); }
    Some(result)
}

fn cut(text: &str, max: usize) -> String {
    if text.encode_utf16().count() > max { format!("{}…", crate::history::cut_utf16(text, max - 1)) } else { text.to_string() }
}

/// Merge the later meaning at one id without letting an old start erase a result.
pub fn merge(previous: &Value, details: Option<&Value>) -> Value {
    let incoming = details.map(|details| {
        let mut order = Vec::new();
        let mut rows = std::collections::HashMap::<String,Value>::new();
        // Nested calls carry whole arguments and are the record; the details' preview only fills in timing and errors.
        let nested = details.get("nestedCalls").and_then(|nested| nested.get("calls")).and_then(Value::as_array);
        let recorded = |row: &&Value| nested.is_none_or(|nested| nested.iter().any(|call| call.get("id") == row.get("id")));
        for row in details.get("calls").and_then(Value::as_array).into_iter().flatten().filter(recorded).chain(nested.into_iter().flatten()) {
            let Some(id) = row.get("id").and_then(Value::as_str) else { continue };
            if !rows.contains_key(id) { order.push(id.to_string()); }
            let mut next = rows.remove(id).unwrap_or_else(||json!({}));
            if let (Some(base),Some(fields)) = (next.as_object_mut(),row.as_object()) { for (key,value) in fields { base.insert(key.to_string(),value.clone()); } }
            rows.insert(id.to_string(),next);
        }
        order.into_iter().filter_map(|id|rows.remove(&id)).collect::<Vec<_>>()
    }).unwrap_or_default();
    let mut order = Vec::<String>::new();
    let mut by_id = std::collections::HashMap::<String,Value>::new();
    let previous_rows = previous.get("calls").and_then(Value::as_array).cloned().unwrap_or_default();
    let verbatim = details.is_some_and(|details| details.get("nestedCalls").and_then(|nested| nested.get("calls")).is_some());
    for row in previous_rows.iter().chain(incoming.iter()) {
        let Some(id) = row.get("id").and_then(Value::as_str) else { continue };
        // A running preview has no id yet (`/?`). Its truthful stored row is not a second call.
        // `verbatim` is false for a partial table; then join a preview to its known real id.
        let id = if id.ends_with("/?") {
            if verbatim { continue }
            let prefix = &id[..id.len() - 1];
            match order.iter().find(|other| other.starts_with(prefix) && !other.ends_with("/?")).cloned() {
                Some(real) => real,
                None => id.to_string(),
            }
        } else { id.to_string() };
        let id = id.as_str();
        if !by_id.contains_key(id) { order.push(id.to_string()); }
        let Some(next) = call(row) else { continue };
        let merged = if let Some(prior) = by_id.remove(id) {
            let mut next_map = next.as_object().cloned().unwrap_or_default();
            let Some(prior_map) = prior.as_object() else { continue };
            for key in ["error","details","output","durationMs","summary","paths"] { if let Some(value) = prior_map.get(key) { next_map.entry(key.to_string()).or_insert_with(||value.clone()); } }
            if next["status"] == "running" && prior["status"] != "running" { next_map["status"] = prior["status"].clone(); }
            let keep_args = next["args"].as_str().is_none_or(|args| args.is_empty() || args == "{}" && prior["args"] != "{}" || args.len() < prior["args"].as_str().map_or(0,str::len) && !args.ends_with('}'));
            let keep_summary = keep_args || next["args"] == prior["args"] || next["summary"].as_str().is_none_or(|summary| summary.is_empty() || summary.starts_with('{'));
            if keep_args { next_map["args"] = prior["args"].clone(); }
            if keep_summary {
                // These facts belong to the call's arguments, not to a missing end-event payload.
                for key in ["summary","paths"] { if let Some(value) = prior_map.get(key) { next_map[key] = value.clone(); } }
            }
            json!(next_map)
        } else { next };
        by_id.insert(id.to_string(),merged);
    }
    if verbatim { order.retain(|id| !id.ends_with("/?")); }
    let mut script = previous.as_object().cloned().unwrap_or_default();
    let all: Vec<Value> = order.into_iter().filter_map(|id| by_id.remove(&id)).collect();
    let extra = all.len().saturating_sub(MAX_CALLS);
    let dropped = extra + previous.get("dropped").and_then(Value::as_u64).unwrap_or(0) as usize;
    script.insert("calls".into(),Value::Array(all.into_iter().skip(extra).collect()));
    if dropped > 0 { script.insert("dropped".into(),json!(dropped)); } else { script.remove("dropped"); }
    let complete = details.and_then(|details| details.get("nestedCalls")).and_then(|nested| nested.get("complete")).and_then(Value::as_bool);
    if complete == Some(false) { script.insert("incomplete".into(),json!(true)); }
    Value::Object(script)
}

pub fn settle(script: &mut Value) {
    for row in script.get_mut("calls").and_then(Value::as_array_mut).into_iter().flatten() {
        if row["status"] == "running" { row["status"] = json!("stopped"); }
    }
}

pub fn todos(script: &Value) -> Vec<TodoItem> {
    script.get("calls").and_then(Value::as_array).into_iter().flatten().rev().find_map(|call| {
        if !call["name"].as_str().is_some_and(|name| name.to_ascii_lowercase().contains("todo")) { return None }
        let todos = crate::todos::normalize(call.get("details").unwrap_or(&Value::Null));
        (!todos.is_empty()).then_some(todos)
    }).unwrap_or_default()
}

pub fn jobs(script: &Value) -> Vec<crate::jobs::BackgroundJob> {
    script.get("calls").and_then(Value::as_array).into_iter().flatten().filter_map(|call| {
        let name = call["name"].as_str()?;
        let args = call["args"].as_str().and_then(|text| serde_json::from_str::<Value>(text).ok()).unwrap_or(Value::Null);
        crate::jobs::jobs_from_call(name,&args,call.get("details"),call["output"].as_str().unwrap_or(""))
    }).flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_row_facts_merge_by_id_and_survive_a_stale_start() {
        let prior = json!({"calls":[{"id":"c/1","name":"todo","arguments":{"subject":"one"},"status":"running"}]});
        let next = json!({"nestedCalls":{"calls":[{"id":"c/1","name":"todo","arguments":{"subject":"one"},"status":"done","details":{"tasks":[{"subject":"one","status":"pending"}]},"output":"Created one"}]}});
        let merged = merge(&prior,Some(&next));
        assert_eq!(merged["calls"][0]["output"],"Created one");
        assert_eq!(merged["calls"][0]["status"],"done");
        assert_eq!(todos(&merged)[0].text,"one");
        let stale = json!({"nestedCalls":{"calls":[{"id":"c/1","name":"todo","status":"running"}]}});
        let merged = merge(&merged,Some(&stale));
        assert_eq!(merged["calls"][0]["status"],"done");
        assert_eq!(merged["calls"][0]["output"],"Created one");
    }

    #[test]
    fn an_omitted_end_payload_keeps_the_args_paths_and_words() {
        let prior = json!({"calls":[{"id":"c/1","name":"custom_read","args":"{\"file_path\":\"flake.nix\"}","category":"read","summary":"flake.nix","paths":["flake.nix"],"status":"running"}]});
        let merged = merge(&prior,Some(&json!({"nestedCalls":{"calls":[{"id":"c/1","name":"custom_read","status":"done","output":"{\"n\":1}"}]}})));
        assert_eq!(merged["calls"][0]["summary"],"flake.nix");
        assert_eq!(merged["calls"][0]["paths"][0],"flake.nix");
    }
}
