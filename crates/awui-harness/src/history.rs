//! Pi-family history reconstruction, shared by Pi and omp.
//!
//! A session's last entry is the leaf of its active branch. Walking its parents back to the root
//! discards abandoned attempts; the latest compaction keeps only its own tail and the entry it names.
use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

/// Messages on one file's active branch, as `branchMessagesOfEntries` returns them.
pub(crate) fn branch_messages(text: &str) -> Vec<Value> {
    let mut entries = Vec::new();
    let mut header_seen = false;
    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let Some(kind) = entry.get("type").and_then(Value::as_str) else { continue };
        if !header_seen && (kind == "title" || kind == "session") {
            header_seen |= kind == "session";
            continue;
        }
        entries.push(entry);
    }
    branch_messages_of_entries(entries)
}

pub(crate) fn branch_messages_of_entries(entries: Vec<Value>) -> Vec<Value> {
    let mut by_id = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if let Some(id) = entry.get("id").and_then(Value::as_str) { by_id.insert(id, index); }
    }
    let mut branch = Vec::new();
    let mut seen = HashSet::new();
    let mut current = entries.last();
    while let Some(entry) = current {
        let Some(id) = entry.get("id").and_then(Value::as_str) else { break };
        if !seen.insert(id.to_string()) { break; }
        branch.push(entry);
        current = entry.get("parentId").and_then(Value::as_str).and_then(|parent| by_id.get(parent)).map(|index| &entries[*index]);
    }
    branch.reverse();
    let compaction = branch.iter().rposition(|entry| entry.get("type").and_then(Value::as_str) == Some("compaction"));
    let mut out = Vec::new();
    let mut range = branch.as_slice();
    // Owned entries let the compaction range join two slices without cloning an entire transcript.
    let mut compacted = Vec::new();
    if let Some(at) = compaction {
        let entry = branch[at];
        let mut stamp = json!({ "role": "compactionSummary" });
        if let Some(at) = entry.get("timestamp").and_then(timestamp) {
            stamp["timestamp"] = json!(at);
        }
        out.push(stamp);
        let kept = entry.get("firstKeptEntryId").and_then(Value::as_str).and_then(|id| branch.iter().position(|entry| entry.get("id").and_then(Value::as_str) == Some(id)));
        if let Some(kept) = kept.filter(|kept| *kept < at) { compacted.extend_from_slice(&branch[kept..at]); }
        compacted.extend_from_slice(&branch[at + 1..]);
        range = &compacted;
    }
    for entry in range {
        match entry.get("type").and_then(Value::as_str).unwrap_or("") {
            "message" => {
                if let Some(message) = entry.get("message").filter(|message| message.is_object()) {
                    // The file's own message carries the model's clock, as get_messages reports it.
                    // A fixture or older record without one falls back to the entry's timestamp.
                    let mut message = message.clone();
                    if message.get("timestamp").and_then(Value::as_i64).is_none()
                        && let Some(at) = entry.get("timestamp").and_then(timestamp)
                    { message["timestamp"] = json!(at); }
                    out.push(message);
                }
            }
            "branch_summary" => out.push(json!({ "role": "branchSummary", "summary": entry.get("summary").cloned().unwrap_or(Value::Null) })),
            "custom_message" => out.push(json!({
                "role": "custom",
                "customType": entry.get("customType").cloned().unwrap_or(Value::Null),
                "content": entry.get("content").cloned().unwrap_or(Value::Null),
                "display": entry.get("display").and_then(Value::as_bool) == Some(true),
                "details": entry.get("details").cloned().unwrap_or(Value::Null),
            })),
            _ => {}
        }
    }
    out
}

fn timestamp(value: &Value) -> Option<i64> {
    crate::pi_sessions::timestamp(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_leaf_selects_ancestors_not_append_order() {
        let file = [
            r#"{"type":"session","version":3,"id":"s1"}"#,
            r#"{"type":"message","id":"a","parentId":null,"message":{"role":"user","content":"root"}}"#,
            r#"{"type":"message","id":"b","parentId":"a","message":{"role":"assistant","content":"old attempt"}}"#,
            r#"{"type":"message","id":"d","parentId":"b","message":{"role":"user","content":"abandoned"}}"#,
            r#"{"type":"message","id":"c","parentId":"a","message":{"role":"assistant","content":"current attempt"}}"#,
        ].join("\n");
        let messages = branch_messages(&file);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1]["content"], "current attempt");
    }

    #[test]
    fn a_cycle_stops_instead_of_hanging() {
        let entries = vec![
            json!({"type":"message","id":"a","parentId":"b","message":{"role":"user","content":"a"}}),
            json!({"type":"message","id":"b","parentId":"a","message":{"role":"user","content":"b"}}),
        ];
        assert_eq!(branch_messages_of_entries(entries).len(), 2);
    }
}
