//! Pi-family session trees: a retry appends beside an older entry, never over its old answer.
//! The final file entry is the active leaf. These pure functions list the alternative paths and
//! choose the ancestor chain a new fork may copy; no session file is changed by reading one.
use std::collections::{HashMap, HashSet};
use serde_json::{Value, json};

pub const MAX_BRANCHES: usize = 24;
const PROMPT_CHARS: usize = 120;

pub fn tree_entries(entries: &[Value]) -> Vec<&Value> {
    entries.iter().filter(|entry| !matches!(entry.get("type").and_then(Value::as_str), Some("title" | "session")) && entry.get("id").and_then(Value::as_str).is_some()).collect()
}

fn one_line(value: Option<&Value>, assistant: bool) -> Option<String> {
    let text = match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts.iter().filter(|part| !assistant || part.get("type").and_then(Value::as_str) == Some("text")).filter_map(|part| part.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    };
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if assistant && line.is_empty() { return None }
    let mut cut: String = line.chars().take(PROMPT_CHARS).collect();
    if line.chars().count() > PROMPT_CHARS { cut = format!("{}…", line.chars().take(PROMPT_CHARS - 1).collect::<String>().trim_end()); }
    Some(cut)
}

fn message(entry: &Value, role: &str) -> Option<String> {
    (entry.get("type").and_then(Value::as_str) == Some("message") && entry.get("message").and_then(|message| message.get("role")).and_then(Value::as_str) == Some(role))
        .then(|| one_line(entry.get("message").and_then(|message| message.get("content")), role == "assistant")).flatten()
}

pub fn chain_to(entries: &[Value], leaf_id: &str) -> Vec<Value> {
    let by_id: HashMap<&str, &Value> = tree_entries(entries).into_iter().filter_map(|entry| Some((entry.get("id")?.as_str()?, entry))).collect();
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut current = by_id.get(leaf_id).copied();
    while let Some(entry) = current {
        let id = entry.get("id").and_then(Value::as_str).unwrap_or("");
        if !seen.insert(id) { break }
        chain.push(entry.clone());
        current = entry.get("parentId").and_then(Value::as_str).and_then(|parent| by_id.get(parent).copied());
    }
    chain.reverse();
    chain
}

/// One row per leaf, active path first then alternate branches in reverse append order.
pub fn session_branches(all: &[Value]) -> Vec<Value> {
    let raw = tree_entries(all);
    let entries: Vec<Value> = raw.into_iter().cloned().collect();
    let entries = &entries;
    let Some(last) = entries.last() else { return Vec::new() };
    let active_leaf = last.get("id").and_then(Value::as_str).unwrap_or("");
    let active = chain_to(entries, active_leaf);
    let active_prompts: Vec<&str> = active.iter().filter(|entry| message(entry, "user").is_some()).filter_map(|entry| entry.get("id").and_then(Value::as_str)).collect();
    let parents: HashSet<&str> = entries.iter().filter_map(|entry| entry.get("parentId").and_then(Value::as_str)).collect();
    let mut out = Vec::new();
    for leaf in entries.iter().rev() {
        let id = leaf.get("id").and_then(Value::as_str).unwrap_or("");
        if parents.contains(id) { continue }
        let chain = chain_to(entries, id);
        let prompts: Vec<&Value> = chain.iter().filter(|entry| message(entry, "user").is_some()).collect();
        if prompts.is_empty() { continue }
        let mut shared = 0;
        while shared < prompts.len() && shared < active_prompts.len() && prompts[shared].get("id").and_then(Value::as_str) == Some(active_prompts[shared]) { shared += 1 }
        let active_path = id == active_leaf;
        let telling = if active_path || shared >= prompts.len() { prompts[prompts.len() - 1] } else { prompts[shared] };
        let tell_id = telling.get("id").and_then(Value::as_str).unwrap_or("");
        let after = chain.iter().position(|entry| entry.get("id").and_then(Value::as_str) == Some(tell_id)).map_or(0, |at| at + 1);
        let answer = chain[after..].iter().find_map(|entry| message(entry, "assistant"));
        let mut row = json!({"leafId":id,"active":active_path,"turns":prompts.len(),"shared":shared,"prompt":message(telling,"user").unwrap_or_default()});
        if let Some(answer) = answer { row["answer"] = json!(answer); }
        if let Some(at) = leaf.get("timestamp").and_then(crate::pi_sessions::timestamp) { row["at"] = json!(at); }
        out.push(row);
    }
    out.sort_by_key(|row| if row.get("active").and_then(Value::as_bool) == Some(true) { 0 } else { 1 });
    out.truncate(MAX_BRANCHES);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leaves_are_alternative_paths_and_the_last_one_is_active() {
        let entries = vec![
            json!({"type":"message","id":"u","parentId":null,"message":{"role":"user","content":"first"}}),
            json!({"type":"message","id":"a","parentId":"u","message":{"role":"assistant","content":[{"type":"text","text":"old answer"}]},"timestamp":"2026-01-01T00:00:00.000Z"}),
            json!({"type":"message","id":"b","parentId":"u","message":{"role":"assistant","content":[{"type":"text","text":"new answer"}]},"timestamp":"2026-01-01T00:01:00.000Z"}),
            json!({"type":"message","id":"v","parentId":"b","message":{"role":"user","content":"second"}}),
        ];
        let branches = session_branches(&entries);
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[0]["active"], true);
        assert_eq!(branches[0]["leafId"], "v");
        assert_eq!(branches[0]["turns"], 2);
        assert_eq!(branches[1]["leafId"], "a");
        assert_eq!(branches[1]["shared"], 1);
        assert_eq!(branches[1]["answer"], "old answer");
        assert_eq!(chain_to(&entries, "a").iter().map(|entry| entry["id"].as_str().unwrap()).collect::<Vec<_>>(), vec!["u", "a"]);
    }
}
