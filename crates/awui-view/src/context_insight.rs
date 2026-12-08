//! Only a completed delegated child's own reported SessionUsage supports this display
//! (`src/web/context-insight.ts`, ported); context-window category slices never stand in for
//! child-session usage.

use awui_client::{DelegatedState, DelegatedTask, SessionUsage};
use serde::{Deserialize, Serialize};

/// The child-session usage a context panel's insight card words (`DelegatedUsageReport`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatedUsageReport {
    pub children: f64,
    pub tokens: f64,
    pub cached_input: f64,
    pub child_session_ids: Vec<String>,
}

/// The children that actually report usage, added up and kept apart (`delegatedUsage`). `None` while no
/// completed child reports one: unfinished or unreported child activity stays unknown, never zero.
pub fn delegated_usage(tasks: &[DelegatedTask]) -> Option<DelegatedUsageReport> {
    let completed: Vec<&DelegatedTask> = tasks
        .iter()
        .filter(|task| task.state == Some(DelegatedState::ResultAvailable) && task.result.as_ref().and_then(|result| result.usage.as_ref()).is_some())
        .collect();
    if completed.is_empty() {
        return None;
    }
    let usage: Vec<&SessionUsage> = completed
        .iter()
        .filter_map(|task| task.result.as_ref().and_then(|result| result.usage.as_ref()))
        .filter(|item| item.steps > 0.0)
        .collect();
    if usage.is_empty() {
        return None;
    }
    Some(DelegatedUsageReport {
        children: usage.len() as f64,
        tokens: usage.iter().map(|item| item.input + item.cached_input + item.cache_write + item.output).sum(),
        cached_input: usage.iter().map(|item| item.cached_input).sum(),
        child_session_ids: completed.iter().filter_map(|task| task.child_chat_id.as_ref().filter(|id| !id.is_empty()).cloned()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task(value: serde_json::Value) -> DelegatedTask { serde_json::from_value(value).unwrap() }

    fn child(id: &str, state: &str, usage: serde_json::Value) -> DelegatedTask {
        let mut value = json!({
            "id": id, "parentChatId": "p", "childChatId": id, "title": id, "harnessId": "omp", "model": null,
            "role": "worker", "profile": null, "depth": 1, "state": state, "outcome": "done", "createdAt": 1,
            "endedAt": if state == "result_available" { serde_json::json!(2) } else { serde_json::json!(null) }, "activity": null, "reviewable": false,
            "asking": null, "result": serde_json::Value::Null,
        });
        if !usage.is_null() {
            value["result"] = json!({"finalText": "result", "error": null, "usage": usage});
        }
        task(value)
    }

    fn usage(over: serde_json::Value) -> serde_json::Value {
        let mut base = json!({"turns": 1, "steps": 2, "input": 20, "cachedInput": 30, "cacheWrite": 4, "output": 10, "cost": null, "llmMs": null, "ttftMs": null, "tokensPerSecond": null});
        if let (Some(map), Some(over)) = (base.as_object_mut(), over.as_object()) {
            for (key, value) in over { map.insert(key.clone(), value.clone()); }
        }
        base
    }

    #[test]
    fn adds_only_completed_child_sessions_that_actually_report_usage() {
        let metric = delegated_usage(&[
            child("first", "result_available", usage(json!({}))),
            child("second", "result_available", usage(json!({"input": 5, "cachedInput": 7, "output": 3, "cacheWrite": 0, "steps": 1}))),
            child("working", "working", serde_json::Value::Null),
            child("no-stats", "result_available", serde_json::Value::Null),
        ])
        .unwrap();
        assert_eq!(metric.children, 2.0);
        assert_eq!(metric.tokens, 79.0);
        assert_eq!(metric.cached_input, 37.0);
        assert_eq!(metric.child_session_ids, vec!["first", "second"]);
    }

    #[test]
    fn does_not_disguise_unfinished_or_unreported_child_activity_as_zero() {
        assert!(delegated_usage(&[child("working", "working", serde_json::Value::Null), child("zero", "result_available", usage(json!({"steps": 0, "input": 0, "cacheWrite": 0, "cachedInput": 0, "output": 0})))]).is_none());
        assert!(delegated_usage(&[]).is_none());
    }
}
