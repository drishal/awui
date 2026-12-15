//! The words a tool body's head and output section need, ported from
//! `src/web/components/ToolBody.tsx`: a read's line range, a command's argument
//! chips, whether a path is one the file viewer can open, and which categories
//! draw their JSON output as a tree. Drawing stays in the clients.

use serde_json::{Map, Value};

/// One small argument chip (`ArgChips` in `ToolBody.tsx`): the short label on the
/// chip, and the full `key: value` a hover title carries.
#[derive(Debug, Clone, PartialEq)]
pub struct ArgChip {
    pub label: String,
    pub title: String,
}

fn display(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ => serde_json::to_string_pretty(value).unwrap_or_default(),
    }
}

/// A call's remaining arguments as quiet chips: at most four, skipping null,
/// empty and false values. A true value reads as its bare key; any other value
/// reads as `key value`, cut to 24 characters on the chip.
pub fn arg_chips(args: &Map<String, Value>, skip: &[&str]) -> Vec<ArgChip> {
    args.iter()
        .filter(|(key, value)| !skip.contains(&key.as_str()) && !value.is_null() && value.as_str() != Some("") && **value != Value::Bool(false))
        .take(4)
        .map(|(key, value)| {
            let shown = display(value);
            let label = if *value == Value::Bool(true) { key.clone() } else { format!("{key} {}", shown.chars().take(24).collect::<String>()) };
            ArgChip { label, title: format!("{key}: {shown}") }
        })
        .collect()
}

fn number(args: &Map<String, Value>, key: &str) -> Option<f64> {
    args.get(key).and_then(Value::as_f64)
}

/// Lines `offset`/`limit` (or start/end) name in a read, as "lines 10–60"
/// (`lineRange` in `ToolBody.tsx`). Only JSON numbers count.
pub fn line_range(args: &Map<String, Value>) -> Option<String> {
    let start = number(args, "offset").or_else(|| number(args, "start_line")).or_else(|| number(args, "line")).or_else(|| number(args, "start"));
    let limit = number(args, "limit");
    let end = number(args, "end_line").or_else(|| number(args, "end")).or_else(|| match (start, limit) {
        (Some(start), Some(limit)) => Some(start + limit - 1.0),
        _ => None,
    });
    let word = |n: f64| crate::words::js_number_to_string(n);
    match (start, end) {
        (Some(start), Some(end)) => Some(format!("lines {}–{}", word(start), word(end))),
        (Some(start), None) => Some(format!("from line {}", word(start))),
        (None, _) => limit.map(|limit| format!("first {} lines", word(limit))),
    }
}

/// Whether a project-relative path is one the viewer can show (`fileLinkable`
/// in `src/web/file-bus.ts`): inside the project, never an absolute or parent path.
pub fn file_linkable(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('/') && path != ".." && !path.starts_with("../")
}

/// Whether a call's output may be drawn as a JSON tree (`Output`'s `json` in
/// `ToolBody.tsx`): search, web and every other call pass `json`; a read's file
/// text, a command's terminal and an edit's diff never do.
pub fn json_output_tree(category: &str) -> bool {
    !matches!(category, "read" | "command" | "edit" | "write")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn ranges_match_the_web_wording() {
        // The recorded showcase read: offset 1, limit 20.
        assert_eq!(line_range(&args(json!({"offset": 1, "limit": 20}))).as_deref(), Some("lines 1–20"));
        assert_eq!(line_range(&args(json!({"limit": 20}))).as_deref(), Some("first 20 lines"));
        assert_eq!(line_range(&args(json!({"offset": 5}))).as_deref(), Some("from line 5"));
        assert_eq!(line_range(&args(json!({"start_line": 10, "end_line": 60}))).as_deref(), Some("lines 10–60"));
        assert_eq!(line_range(&args(json!({"path": "src/a.ts"}))), None);
        assert_eq!(line_range(&args(json!({"offset": "1", "limit": 20}))).as_deref(), Some("first 20 lines"), "a string offset is not a number");
    }

    #[test]
    fn chips_cut_values_and_skip_empty_ones() {
        let chips = arg_chips(&args(json!({"command": "npm test", "timeout": 120, "cwd": "/home/someone/a/very/long/project/path", "verbose": true, "note": "", "off": false, "none": null})), &["command"]);
        let labels: Vec<&str> = chips.iter().map(|chip| chip.label.as_str()).collect();
        assert_eq!(labels, ["timeout 120", "cwd /home/someone/a/very/lon", "verbose"]);
        assert_eq!(chips[1].title, "cwd: /home/someone/a/very/long/project/path");
        // The web caps the row at four chips.
        let many = arg_chips(&args(json!({"a": 1, "b": 2, "c": 3, "d": 4, "e": 5})), &[]);
        assert_eq!(many.len(), 4);
    }

    #[test]
    fn linkable_paths_stay_inside_the_project() {
        assert!(file_linkable("src/a.ts"));
        assert!(file_linkable("a/../b.ts"));
        assert!(!file_linkable(""));
        assert!(!file_linkable("/etc/passwd"));
        assert!(!file_linkable(".."));
        assert!(!file_linkable("../outside.ts"));
    }

    #[test]
    fn json_trees_belong_to_search_web_and_the_rest() {
        for category in ["search", "web", "fetch", "other", "mcp", "agent"] {
            assert!(json_output_tree(category), "{category}");
        }
        for category in ["read", "command", "edit", "write"] {
            assert!(!json_output_tree(category), "{category}");
        }
    }
}
