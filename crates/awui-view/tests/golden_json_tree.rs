//! `src/web/json-tree.ts` against `awui_view::json_tree`.
mod common;
use awui_view::json_tree::{flatten_json, parse_json_container};
use common::{arg, check, str};
use serde_json::json;
use std::collections::HashSet;

#[test]
fn json_tree_answers_as_the_web_does() {
    check("json-tree", |fun, args| {
        Some(match fun {
            "parseJsonContainer" => json!(parse_json_container(str(args, 0))),
            "flattenJson" => {
                let value = arg(args, 0);
                let set = |index| args.get(index).and_then(serde_json::Value::as_array).map(|values| values.iter().filter_map(|value| value.as_str().map(Into::into)).collect::<HashSet<String>>()).unwrap_or_default();
                json!(flatten_json(&value, &set(1), &set(2)))
            }
            _ => return None,
        })
    });
}
