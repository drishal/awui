//! A JSON value as the rows of a collapsible tree, for a tool's arguments and for an output that parses as JSON.
//! Pure: walk once, skip folded children, stop at a node cap, and return text only, never markup.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// No more than this many rows are listed.
pub const MAX_NODES: usize = 2000;
/// A string longer than this is cut until its row asks for the rest.
pub const STRING_CUT: usize = 200;
/// Containers this deep or deeper start folded.
pub const OPEN_DEPTH: usize = 2;

/// A row's JSON value family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JsonKind { Object, Array, String, Number, Boolean, Null }

/// One row of the drawn tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonRow {
    pub depth: usize,
    /// The property name or array index; null for the root.
    pub key: Option<String>,
    pub kind: JsonKind,
    /// A leaf's text or a container's count.
    pub preview: String,
    /// A path for remembering a fold or a whole string; dots in keys are escaped.
    pub path: String,
    pub open: bool,
    pub more: bool,
    pub foldable: bool,
}

/// The rows plus whether the node cap hid later values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonRows { pub rows: Vec<JsonRow>, pub capped: bool }

/// The value when the text is a JSON object or array; null for anything else.
pub fn parse_json_container(text: &str) -> Option<Value> {
    let trimmed = crate::strings::trim_js(text);
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) { return None; }
    serde_json::from_str(trimmed).ok().filter(|value| matches!(value, Value::Object(_) | Value::Array(_)))
}

fn escape_key(key: &str) -> String { key.replace('\\', "\\\\").replace('.', "\\.") }

/// The rows to draw. `toggled` holds paths whose fold differs from the default; `whole` holds uncut string paths.
pub fn flatten_json(value: &Value, toggled: &HashSet<String>, whole: &HashSet<String>) -> JsonRows {
    let mut rows = Vec::new();
    let mut capped = false;
    walk(value, None, "", 0, toggled, whole, &mut rows, &mut capped);
    JsonRows { rows, capped }
}

#[allow(clippy::too_many_arguments)]
fn walk(value: &Value, key: Option<&str>, path: &str, depth: usize, toggled: &HashSet<String>, whole: &HashSet<String>, rows: &mut Vec<JsonRow>, capped: &mut bool) {
    if rows.len() >= MAX_NODES { *capped = true; return; }
    match value {
        Value::Object(object) => {
            let open = (depth < OPEN_DEPTH) != toggled.contains(path);
            rows.push(row(depth, key, JsonKind::Object, format!("{{{}}}", object.len()), path, open, !object.is_empty()));
            if open { for (child_key, child) in object { walk(child, Some(child_key), &child_path(path, child_key), depth + 1, toggled, whole, rows, capped); } }
        }
        Value::Array(array) => {
            let open = (depth < OPEN_DEPTH) != toggled.contains(path);
            rows.push(row(depth, key, JsonKind::Array, format!("[{}]", array.len()), path, open, !array.is_empty()));
            if open { for (index, child) in array.iter().enumerate() { let child_key = index.to_string(); walk(child, Some(&child_key), &child_path(path, &child_key), depth + 1, toggled, whole, rows, capped); } }
        }
        Value::String(text) => {
            let cut = text.encode_utf16().count() > STRING_CUT && !whole.contains(path);
            let shown = if cut { crate::strings::utf16_slice(text, 0, STRING_CUT) } else { text.clone() };
            let mut preview = serde_json::to_string(&shown).unwrap_or_else(|_| "\"\"".into());
            if cut { preview.pop(); }
            rows.push(JsonRow { depth, key: key.map(Into::into), kind: JsonKind::String, preview, path: path.into(), open: false, more: cut, foldable: false });
        }
        _ => {
            let kind = match value { Value::Number(_) => JsonKind::Number, Value::Bool(_) => JsonKind::Boolean, _ => JsonKind::Null };
            let preview = match value { Value::Bool(value) => value.to_string(), Value::Number(value) => value.to_string(), _ => "null".into() };
            rows.push(JsonRow { depth, key: key.map(Into::into), kind, preview, path: path.into(), open: false, more: false, foldable: false });
        }
    }
}

fn row(depth: usize, key: Option<&str>, kind: JsonKind, preview: String, path: &str, open: bool, foldable: bool) -> JsonRow {
    JsonRow { depth, key: key.map(Into::into), kind, preview, path: path.into(), open, more: false, foldable }
}
fn child_path(path: &str, key: &str) -> String { if path.is_empty() { escape_key(key) } else { format!("{path}.{}", escape_key(key)) } }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn takes_objects_and_arrays_only() {
        assert_eq!(parse_json_container("{\"a\":1}"), Some(json!({"a": 1})));
        assert_eq!(parse_json_container(" [1,2] "), Some(json!([1, 2])));
        for text in ["12", "\"x\"", "not json", "{broken"] { assert_eq!(parse_json_container(text), None); }
    }

    #[test]
    fn lists_nested_rows_with_depth_counts_and_fold_paths() {
        let value = json!({"name":"x","n":3,"ok":true,"none":null,"list":[1,{"deep":{"deeper":{"deepest":1}}}]});
        let rows = flatten_json(&value, &HashSet::new(), &HashSet::new()).rows;
        assert!(matches!(&rows[0], JsonRow { depth: 0, key: None, kind: JsonKind::Object, preview, open: true, .. } if preview == "{5}"));
        let name = rows.iter().find(|row| row.key.as_deref() == Some("name")).unwrap();
        assert_eq!((&name.kind, name.preview.as_str(), name.depth), (&JsonKind::String, "\"x\"", 1));
        assert_eq!(rows.iter().find(|row| row.key.as_deref() == Some("n")).unwrap().preview, "3");
        assert_eq!(rows.iter().find(|row| row.key.as_deref() == Some("ok")).unwrap().preview, "true");
        assert_eq!(rows.iter().find(|row| row.kind == JsonKind::Null).unwrap().preview, "null");
        let list = rows.iter().find(|row| row.key.as_deref() == Some("list")).unwrap();
        assert_eq!((&list.kind, list.preview.as_str(), list.path.as_str()), (&JsonKind::Array, "[2]", "list"));
        assert!(!rows.iter().find(|row| row.path == "list.1").unwrap().open);
        assert!(!rows.iter().any(|row| row.key.as_deref() == Some("deep")));
        assert!(flatten_json(&value, &HashSet::from(["list.1".into()]), &HashSet::new()).rows.iter().any(|row| row.key.as_deref() == Some("deep")));
        assert!(!flatten_json(&value, &HashSet::from(["list".into()]), &HashSet::new()).rows.iter().any(|row| row.key.as_deref() == Some("1")));
    }

    #[test]
    fn cuts_strings_and_honours_whole_paths() {
        let value = json!({"s": "a".repeat(STRING_CUT + 50)});
        let cut = flatten_json(&value, &HashSet::new(), &HashSet::new()).rows.remove(1);
        assert!(cut.more);
        assert_eq!(cut.preview, format!("\"{}", "a".repeat(STRING_CUT)));
        let full = flatten_json(&value, &HashSet::new(), &HashSet::from(["s".into()])).rows.remove(1);
        assert!(!full.more);
        assert_eq!(full.preview, serde_json::to_string(&"a".repeat(250)).unwrap());
        let emoji = json!({"s": "😀".repeat(101)});
        assert!(flatten_json(&emoji, &HashSet::new(), &HashSet::new()).rows[1].more);
    }

    #[test]
    fn stops_at_the_node_cap() {
        let rows = flatten_json(&json!((0..MAX_NODES + 50).collect::<Vec<_>>()), &HashSet::new(), &HashSet::new());
        assert_eq!(rows.rows.len(), MAX_NODES);
        assert!(rows.capped);
        assert!(!flatten_json(&json!([1, 2]), &HashSet::new(), &HashSet::new()).capped);
    }

    #[test]
    fn empty_containers_do_not_fold_and_dotted_keys_stay_distinct() {
        assert!(!flatten_json(&json!({"a":[]}), &HashSet::new(), &HashSet::new()).rows[1].foldable);
        let paths = flatten_json(&json!({"a.b":1,"a":{"b":2}}), &HashSet::new(), &HashSet::new()).rows.into_iter().map(|row| row.path).collect::<HashSet<_>>();
        assert_eq!(paths.len(), 4);
    }
}
