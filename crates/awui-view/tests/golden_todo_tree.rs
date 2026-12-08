//! `src/web/todo-tree.ts` against `awui_view::todo_tree`.
mod common;
use awui_view::todo_tree::{is_active, is_done, job_ids_in, roman, todo_tree, TodoItem};
use common::{arg, check, str};
use serde_json::json;
use std::collections::HashSet;

#[test]
fn todo_tree_answers_as_the_web_does() {
    check("todo-tree", |fun, args| {
        Some(match fun {
            "todoTree" => json!(todo_tree(&arg::<Vec<TodoItem>>(args, 0))),
            "roman" => json!(roman(args[0].as_u64().unwrap_or(0) as u32)),
            "isDone" => json!(is_done(str(args, 0))),
            "isActive" => json!(is_active(str(args, 0))),
            "jobIdsIn" => json!(job_ids_in(str(args, 0), &arg::<Vec<String>>(args, 1).into_iter().collect::<HashSet<_>>())),
            _ => return None,
        })
    });
}
