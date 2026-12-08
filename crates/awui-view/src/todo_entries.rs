//! A todo call's checklist, read from its own arguments: a whole list (`todos`), operations (`ops`, or
//! an implicit single `op`), or rpiv-todo's one `action`. This is `src/shared/todo-entries.ts`, ported
//! for the web card and the terminal row to share the same entries. No server or model state is read.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A task the checklist exposes: text, its row state, and optional phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoEntry {
    pub text: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
}

fn status(value: Option<&Value>) -> &'static str {
    let text = value.filter(|value| !value.is_null()).map(|value| js_string(Some(value))).unwrap_or_default();
    if text.contains("done") || text.contains("complete") { "done" }
    else if text.contains("progress") || text.contains("active") || text.contains("doing") { "active" }
    else if text.contains("cancel") || text.contains("abandon") || text.contains("skip") { "cancelled" }
    else { "pending" }
}
fn js_string(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::Null) => "null".into(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::Number(value)) => crate::words::js_number_to_string(value.as_f64().unwrap_or(0.0)),
        Some(Value::Array(values)) => values.iter().map(|value| js_string(Some(value))).collect::<Vec<_>>().join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}
fn text(value: Option<&Value>) -> String {
    // `String(task)` keeps an operation string but stringifies a malformed object as JavaScript does.
    js_string(value)
}

/// A todo call as a checklist, or `None` when its arguments are not a todo call's.
pub fn todo_entries(args: Option<&Map<String, Value>>) -> Option<Vec<TodoEntry>> {
    let args = args?;
    if let Some(todos) = args.get("todos").and_then(Value::as_array) {
        return Some(todos.iter().filter_map(Value::as_object).map(|todo| TodoEntry {
            text: text(todo.get("content").filter(|v| !v.is_null()).or_else(|| todo.get("text").filter(|v| !v.is_null())).or_else(|| todo.get("title").filter(|v| !v.is_null()))),
            status: status(todo.get("status")).into(),
            phase: None,
        }).collect());
    }
    let single = matches!(args.get("op"), Some(Value::String(_))) || args.get("list").is_some_and(Value::is_array) || args.get("items").is_some_and(Value::is_array);
    let ops;
    if let Some(raw) = args.get("ops").and_then(Value::as_array) {
        ops = raw.iter().filter_map(Value::as_object).collect::<Vec<_>>();
    } else if single {
        ops = vec![args];
    } else {
        return None;
    }
    let mut out = Vec::new();
    for op in ops {
        let kind = js_string(op.get("op"));
        if let Some(phases) = op.get("list").and_then(Value::as_array) {
            for phase in phases.iter().filter_map(Value::as_object) {
                planned(&mut out, phase.get("items"), phase.get("phase"));
            }
        } else if op.get("items").is_some_and(Value::is_array) {
            planned(&mut out, op.get("items"), op.get("phase"));
        } else if matches!(op.get("task"), Some(Value::String(_))) || matches!(op.get("text"), Some(Value::String(_))) {
            let status = if kind.contains("done") || kind.contains("complete") { "done" }
                else if kind.contains("start") || kind.contains("progress") { "active" }
                else if kind.contains("drop") || kind.contains("remove") || kind.contains("cancel") { "cancelled" }
                else { "pending" };
            out.push(TodoEntry { text: text(op.get("task").filter(|v| !v.is_null()).or_else(|| op.get("text").filter(|v| !v.is_null()))), status: status.into(), phase: None });
        }
    }
    (!out.is_empty()).then_some(out)
}
fn planned(out: &mut Vec<TodoEntry>, items: Option<&Value>, phase: Option<&Value>) {
    let Some(items) = items.and_then(Value::as_array) else { return; };
    for task in items {
        out.push(TodoEntry { text: text(Some(task)), status: "pending".into(), phase: phase.and_then(Value::as_str).map(String::from) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn whole_lists_map_text_and_status() {
        let args = json!({"todos":[{"content":"write tests","status":"in_progress"},{"text":"run them","status":"done"},{"title":"later","status":"cancel"}]});
        let entries = todo_entries(args.as_object()).unwrap();
        assert_eq!(entries.iter().map(|entry| (entry.text.as_str(), entry.status.as_str())).collect::<Vec<_>>(), [("write tests", "active"), ("run them", "done"), ("later", "cancelled")]);
    }
    #[test]
    fn planned_phases_and_omitted_op_read_as_pending_work() {
        let args = json!({"list":[{"phase":"Check","items":["typecheck","tests"]},{"items":["ship"]}]});
        let entries = todo_entries(args.as_object()).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].phase.as_deref(), Some("Check"));
        assert_eq!(entries[1].phase.as_deref(), Some("Check"));
        assert_eq!(entries[2].phase, None);
        assert!(entries.iter().all(|entry| entry.status == "pending"));
    }
    #[test]
    fn operations_track_state_and_unknown_todo_arguments_are_null() {
        let args = json!({"ops":[{"op":"done","task":"port"},{"op":"start","text":"test"},{"op":"skip","task":"old"}]});
        let entries = todo_entries(args.as_object()).unwrap();
        assert_eq!(entries.iter().map(|entry| entry.status.as_str()).collect::<Vec<_>>(), ["done", "active", "pending"]);
        assert!(todo_entries(None).is_none());
        assert!(todo_entries(json!({}).as_object()).is_none());
        assert!(todo_entries(json!({"ops":[]}).as_object()).is_none());
    }
}
