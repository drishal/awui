//! A harness's todo list, normalized (`toTodos` in `claude.ts` and `hermes.ts`).
//!
//! Three harnesses state the same list in different words: Claude Code's `TodoWrite` entries carry
//! `content` and a status, Hermes's carry `text`, `content` or `task`, and either may arrive
//! wrapped in `{ todos: [...] }` or under `todo_state.todos`. The chat keeps one list, so the
//! shapes are folded here and nowhere else.
//!
//! The status is normalized to the three words the protocol's `TodoItem` documents — `completed`,
//! `in_progress`, `pending` — because the status stack colours and counts exactly those. A status
//! this build does not know reads as `pending`: calling an unknown state "done" would hide work
//! that is still owed.

use serde_json::{Value,json};

use crate::types::TodoItem;

/// The list a payload states, or an empty one when it states none.
pub fn normalize(raw: &Value) -> Vec<TodoItem> {
    normalize_entries(raw).into_iter().filter(|item| item.status != "deleted").take(100).collect()
}

fn normalize_entries(raw: &Value) -> Vec<TodoItem> {
    let entries = match raw {
        Value::Array(entries) => entries.as_slice(),
        Value::Object(map) if map.get("phases").is_some() => return map.get("phases").and_then(Value::as_array).map(|phases| phases.iter().flat_map(phase_tasks).collect()).unwrap_or_default(),
        Value::Object(map) => match map.get("todos").or_else(|| map.get("items")).or_else(|| map.get("tasks")) {
            Some(Value::Array(entries)) => entries.as_slice(),
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for entry in entries {
        let Some(object) = entry.as_object() else { continue };
        let text = ["text", "content", "task", "subject"]
            .iter()
            .find_map(|key| object.get(*key).and_then(Value::as_str))
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let Some(text) = text else { continue };
        let status = object.get("status").and_then(Value::as_str).unwrap_or("");
        let phase = object.get("phase").and_then(Value::as_str).map(str::to_string);
        out.push(TodoItem { text: text.to_string(), status: status_word(status).to_string(), phase });
    }
    out
}

/// The latest `rpiv-todo-state` on Pi's active branch is the authority. Unlike a
/// standalone tool result it includes codemode's inner writes and an explicit clear.
pub fn pi_entries(entries: &[Value]) -> Option<Vec<TodoItem>> {
    for entry in entries.iter().rev() {
        let custom = entry.get("type").and_then(Value::as_str) == Some("custom") || entry.get("message").and_then(|message| message.get("role")).and_then(Value::as_str) == Some("custom");
        let custom = custom && entry.get("customType").and_then(Value::as_str) == Some("rpiv-todo-state");
        if custom {
            let data = entry.get("data").or_else(|| entry.get("details")).or_else(|| entry.get("message").and_then(|message| message.get("data")))?;
            return Some(normalize(data));
        }
        if let Some(message) = entry.get("message") {
            if message.get("role").and_then(Value::as_str) == Some("toolResult") && message.get("toolName").and_then(Value::as_str) == Some("todo") && message.get("isError").and_then(Value::as_bool) != Some(true) {
                return Some(normalize(message.get("details").unwrap_or(&Value::Null)));
            }
        }
    }
    None
}

/// Pi's persisted phases/tasks projection uses `subject`. The alternative key only
/// applies to this shape, leaving the other harnesses' status machine unchanged.
fn phase_tasks(phase: &Value) -> Vec<TodoItem> {
    let name = phase.get("name").or_else(|| phase.get("phase")).and_then(Value::as_str).map(str::to_string);
    let tasks = phase.get("tasks").cloned().unwrap_or_else(|| json!([]));
    let tasks: Vec<Value> = tasks.as_array().into_iter().flatten().map(|task| {
        let mut task = task.clone();
        if task.get("text").or_else(|| task.get("content")).or_else(|| task.get("task")).is_none() {
            if let Some(subject) = task.get("subject").cloned() { task["text"] = subject; }
        }
        task
    }).collect();
    let mut out = normalize_entries(&Value::Array(tasks));
    for item in &mut out { item.phase = item.phase.clone().or_else(|| name.clone()); }
    out
}

/// The three words the protocol documents; anything else is work still owed.
fn status_word(status: &str) -> &'static str {
    match status.to_ascii_lowercase().as_str() {
        "completed" | "complete" | "done" => "completed",
        "in_progress" | "in-progress" | "running" | "active" | "started" => "in_progress",
        "deleted" => "deleted",
        _ => "pending",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_codes_entries_read_as_the_same_list() {
        // `TodoWrite`'s own shape: content and status.
        let raw = serde_json::json!([
            { "content": "Normalize each harness's diff", "status": "completed" },
            { "content": "Ship the diff view", "status": "in_progress" },
            { "content": "Write the failing test", "status": "pending" }
        ]);
        let todos = normalize(&raw);
        assert_eq!(todos.len(), 3);
        assert_eq!(todos[1].text, "Ship the diff view");
        assert_eq!(todos[0].status, "completed");
        assert_eq!(todos[1].status, "in_progress");
        assert_eq!(todos[2].status, "pending");
    }

    #[test]
    fn hermes_entries_may_name_their_text_task_and_a_wrapper_may_hold_them() {
        // Hermes's `todo_state.todos`, whose entries carry `task` and `running`.
        let raw = serde_json::json!({ "todos": [
            { "task": "Read the log", "status": "running" },
            { "text": "Fix the cause", "status": "done" },
            { "task": "   ", "status": "pending" }
        ]});
        let todos = normalize(&raw);
        assert_eq!(todos.len(), 2, "an entry with no words is not a row");
        assert_eq!(todos[0].text, "Read the log");
        assert_eq!(todos[0].status, "in_progress");
        assert_eq!(todos[1].status, "completed", "done and completed are one word here");
    }

    #[test]
    fn an_unknown_status_is_work_still_owed_and_a_phase_is_kept() {
        let raw = serde_json::json!([
            { "content": "Blocked on review", "status": "blocked" },
            { "content": "Second phase", "status": "pending", "phase": "Polish" }
        ]);
        let todos = normalize(&raw);
        assert_eq!(todos[0].status, "pending", "an unknown word never reads as done");
        assert_eq!(todos[1].phase.as_deref(), Some("Polish"));
    }

    #[test]
    fn pi_nested_persistence_and_clear_are_different_from_a_plain_transcript() {
        let entries = vec![
            json!({"message":{"role":"toolResult","toolName":"todo","details":{"tasks":[{"subject":"old","status":"completed"}]}}}),
            json!({"type":"custom","customType":"rpiv-todo-state","data":{"phases":[{"name":"Plan","tasks":[{"subject":"native","status":"in_progress"}]}]}}),
        ];
        let todo = pi_entries(&entries).unwrap();
        assert_eq!(todo[0].text,"native");
        assert_eq!(todo[0].phase.as_deref(),Some("Plan"));
        assert_eq!(todo[0].status,"in_progress");
        let clear = vec![entries[1].clone(),json!({"type":"custom","customType":"rpiv-todo-state","data":{"tasks":[]}})];
        assert_eq!(pi_entries(&clear).unwrap(),Vec::new());
    }

    #[test]
    fn no_list_reads_as_none() {
        assert!(normalize(&serde_json::json!(null)).is_empty());
        assert!(normalize(&serde_json::json!("todos")).is_empty());
        assert!(normalize(&serde_json::json!({ "other": [] })).is_empty());
    }
}
