//! Wire validation for an editable lead/worker proposal, from `src/shared/worker-plan.ts`.
//! Ports the Zod bounds, trimming, strict keys, defaults and typed output. Error messages are Rust's;
//! their field paths follow Zod. Dependency, scope-collision and execution policy stays with the server.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MAX_PLAN_TASKS: usize = 16;
pub const MAX_PLAN_WORKERS: usize = 4;
pub const MAX_PLAN_WRITE_SCOPES: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidationIssue { pub path: Vec<Value>, pub message: String }
type Result<T> = std::result::Result<T, Vec<ValidationIssue>>;
fn required<T>(value: Option<T>) -> Result<T> { value.ok_or_else(|| vec![issue(vec![], "Missing required field")]) }
fn issue(path: Vec<Value>, message: &str) -> ValidationIssue { ValidationIssue { path, message: message.into() } }
fn field(name: &str) -> Vec<Value> { vec![name.into()] }
fn trim(text: &str) -> &str { text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}') }
fn len(text: &str) -> usize { text.encode_utf16().count() }
fn string(object: &Map<String, Value>, name: &str, max: usize, trim_value: bool, optional: bool, issues: &mut Vec<ValidationIssue>) -> Option<String> {
    let Some(value) = object.get(name) else { if !optional { issues.push(issue(field(name), "Required string")); } return None; };
    let text = value.as_str().map(|text| if trim_value { trim(text) } else { text });
    if text.is_none_or(|text| text.is_empty() || len(text) > max) { issues.push(issue(field(name), "Invalid string length")); return None; }
    text.map(str::to_string)
}
fn integer(object: &Map<String, Value>, name: &str, low: f64, high: f64, issues: &mut Vec<ValidationIssue>) -> Option<f64> {
    let number = object.get(name).and_then(Value::as_f64).filter(|n| n.is_finite() && n.fract() == 0.0 && *n >= low && *n <= high);
    if number.is_none() { issues.push(issue(field(name), "Invalid integer")); }
    number
}
fn unknown(object: &Map<String, Value>, names: &[&str], issues: &mut Vec<ValidationIssue>) {
    for _key in object.keys().filter(|key| !names.contains(&key.as_str())) { issues.push(issue(vec![], "Unrecognized key")); }
}

/// A task id: `^[a-z][a-z0-9-]{0,47}$` case-insensitively.
pub fn valid_task_id(id: &str) -> bool { (1..=48).contains(&id.len()) && id.as_bytes()[0].is_ascii_alphabetic() && id.as_bytes()[1..].iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-') }
fn hex(text: &str, low: usize, high: usize) -> bool { (low..=high).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerTask {
    pub id: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub title: Option<String>,
    pub depends_on: Vec<String>,
    pub write_scope: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub isolation: Option<String>,
}

/// Validate one worker task and apply missing-array defaults.
pub fn worker_task(value: &Value) -> Result<WorkerTask> {
    let Some(object) = value.as_object() else { return Err(vec![issue(vec![], "Expected object")]); };
    let mut errors = Vec::new();
    unknown(object, &["id", "prompt", "harness", "model", "title", "dependsOn", "writeScope", "isolation"], &mut errors);
    let id = string(object, "id", 48, false, false, &mut errors);
    if id.as_deref().is_some_and(|id| !valid_task_id(id)) { errors.push(issue(field("id"), "Invalid task id")); }
    let prompt = string(object, "prompt", 32_000, true, false, &mut errors);
    let harness = string(object, "harness", 64, false, true, &mut errors);
    let model = string(object, "model", 512, false, true, &mut errors);
    let title = string(object, "title", 120, true, true, &mut errors);
    let mut depends_on = Vec::new();
    let mut write_scope = Vec::new();
    if let Some(value) = object.get("dependsOn") {
        let array = value.as_array().filter(|values| values.len() <= MAX_PLAN_TASKS);
        if let Some(values) = array {
            for (at, value) in values.iter().enumerate() {
                if let Some(id) = value.as_str().filter(|id| valid_task_id(id)) { depends_on.push(id.into()); } else { errors.push(issue(vec!["dependsOn".into(), at.into()], "Invalid task id")); }
            }
        } else { errors.push(issue(field("dependsOn"), "Invalid dependency array")); }
    }
    if let Some(value) = object.get("writeScope") {
        let array = value.as_array().filter(|values| values.len() <= MAX_PLAN_WRITE_SCOPES);
        if let Some(values) = array {
            for (at, value) in values.iter().enumerate() {
                if let Some(scope) = value.as_str().map(trim).filter(|scope| !scope.is_empty() && len(scope) <= 256 && !scope.contains('\0')) { write_scope.push(scope.into()); } else { errors.push(issue(vec!["writeScope".into(), at.into()], "Invalid write scope")); }
            }
        } else { errors.push(issue(field("writeScope"), "Invalid write-scope array")); }
    }
    let isolation = match object.get("isolation") { None => None, Some(Value::String(value)) if value == "worktree" => Some(value.clone()), _ => { errors.push(issue(field("isolation"), "Expected worktree isolation")); None } };
    if !errors.is_empty() { return Err(errors); }
    Ok(WorkerTask { id: id.unwrap_or_default(), prompt: prompt.unwrap_or_default(), harness, model, title, depends_on, write_scope, isolation })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerProposal { pub title: String, pub tasks: Vec<WorkerTask>, pub max_parallel: f64 }

/// Validate an editable worker proposal.
pub fn worker_proposal(value: &Value) -> Result<WorkerProposal> {
    let Some(object) = value.as_object() else { return Err(vec![issue(vec![], "Expected object")]); };
    let mut errors = Vec::new();
    unknown(object, &["title", "tasks", "maxParallel", "id", "status", "createdAt", "updatedAt", "note", "taskIds"], &mut errors);
    let title = string(object, "title", 160, true, false, &mut errors);
    let mut tasks = Vec::new();
    match object.get("tasks").and_then(Value::as_array).filter(|values| !values.is_empty() && values.len() <= MAX_PLAN_TASKS) {
        Some(values) => for (at, value) in values.iter().enumerate() {
            match worker_task(value) { Ok(task) => tasks.push(task), Err(mut issues) => { for issue in &mut issues { let mut path = vec!["tasks".into(), at.into()]; path.append(&mut issue.path); issue.path = path; } errors.append(&mut issues); } }
        },
        None => errors.push(issue(field("tasks"), "Expected 1..16 tasks")),
    }
    let max_parallel = integer(object, "maxParallel", 1.0, MAX_PLAN_WORKERS as f64, &mut errors);
    if !errors.is_empty() { return Err(errors); }
    Ok(WorkerProposal { title: title.unwrap_or_default(), tasks, max_parallel: max_parallel.unwrap_or_default() })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerPlan {
    #[serde(flatten)] pub proposal: WorkerProposal,
    pub id: String,
    pub status: String,
    pub created_at: f64,
    pub updated_at: f64,
    pub note: Option<String>,
    pub task_ids: Map<String, Value>,
}

/// Validate a complete worker plan at its wire boundary.
pub fn worker_plan(value: &Value) -> Result<WorkerPlan> {
    let mut errors = Vec::new();
    let proposal = match worker_proposal(value) { Ok(proposal) => Some(proposal), Err(issues) => { errors.extend(issues); None } };
    let mut id = None;
    let mut status = None;
    let mut created_at = None;
    let mut updated_at = None;
    let mut note = None;
    let mut task_ids = None;
    if let Some(object) = value.as_object() {
        id = object.get("id").and_then(Value::as_str).filter(|id| hex(id, 8, 32)).map(str::to_string);
        if id.is_none() { errors.push(issue(field("id"), "Invalid plan id")); }
        status = object.get("status").and_then(Value::as_str).filter(|status| ["draft", "running", "review", "done", "failed", "cancelled"].contains(status)).map(str::to_string);
        if status.is_none() { errors.push(issue(field("status"), "Invalid plan status")); }
        created_at = integer(object, "createdAt", 0.0, f64::INFINITY, &mut errors);
        updated_at = integer(object, "updatedAt", 0.0, f64::INFINITY, &mut errors);
        note = match object.get("note") { Some(Value::Null) => Some(None), Some(Value::String(text)) if len(text) <= 1000 => Some(Some(text.clone())), _ => { errors.push(issue(field("note"), "Invalid note")); None } };
        if let Some(ids) = object.get("taskIds").and_then(Value::as_object) {
            for (key, value) in ids { if !value.as_str().is_some_and(|id| hex(id, 4, 16)) { errors.push(issue(vec!["taskIds".into(), key.clone().into()], "Invalid native task id")); } }
            task_ids = Some(ids.clone());
        } else { errors.push(issue(field("taskIds"), "Expected task-id record")); }
    }
    if !errors.is_empty() { return Err(errors); }
    Ok(WorkerPlan { proposal: required(proposal)?, id: required(id)?, status: required(status)?, created_at: required(created_at)?, updated_at: required(updated_at)?, note: required(note)?, task_ids: required(task_ids)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Map};
    fn plan() -> Map<String, Value> {
        let mut value = json!({"title":" Plan ","tasks":[{"id":"a","prompt":"go","dependsOn":[],"writeScope":[]}],"maxParallel":1,"id":"abcdef12","status":"draft","createdAt":0,"updatedAt":0,"note":null,"taskIds":{"a":"beef"}});
        value.as_object_mut().unwrap().clone()
    }
    #[test]
    fn accepts_valid_shapes_and_applies_defaults() {
        assert_eq!(worker_task(&json!({"id":"a","prompt":" go ","title":" First "})).unwrap().prompt, "go");
        assert_eq!(worker_proposal(&json!({"title":"Plan","tasks":[{"id":"a","prompt":"go","isolation":"worktree"}],"maxParallel":4})).unwrap().tasks[0].isolation.as_deref(), Some("worktree"));
        assert_eq!(worker_plan(&Value::Object(plan())).unwrap().task_ids["a"], "beef");
    }
    #[test]
    fn rejects_bad_ids_bounds_nulls_and_unknown_keys_at_their_paths() {
        let errors = worker_task(&json!({"id":"1bad","prompt":" ","writeScope":[null,"a\0b"],"extra":1})).unwrap_err();
        assert!(errors.iter().any(|issue| issue.path == field("id")));
        assert!(errors.iter().any(|issue| issue.path == field("prompt")));
        assert!(errors[0].path.is_empty());
        for tasks in [json!([]), json!(null), Value::Array(vec![])] { assert!(worker_proposal(&json!({"title":"Plan","tasks":tasks,"maxParallel":1})).is_err()); }
        for parallel in [0.0, 5.0, 1.5] { assert!(worker_proposal(&json!({"title":"Plan","tasks":[{"id":"a","prompt":"go"}],"maxParallel":parallel})).is_err()); }
        assert!(worker_plan(&json!({"title":"Plan","tasks":[{"id":"a","prompt":"go"}],"maxParallel":1})).is_err());
    }
}
