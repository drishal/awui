//! `src/shared/todo-entries.ts` against `awui_view::todo_entries`.
mod common;
use common::{arg, check};
use serde_json::{Map, Value};

#[test]
fn todo_entries_answers_as_the_web_does() {
    check("todo-entries", |fun, args| Some(match fun {
        "todoEntries" => json!(awui_view::todo_entries::todo_entries(args.get(0).filter(|value| value.is_object()).and_then(|_| arg::<Option<Map<String, Value>>>(args, 0)).as_ref())),
        _ => return None,
    }))
}
use serde_json::json;
