//! `src/web/list-continue.ts` against `awui_view::list_continue`.
mod common;
use awui_view::list_continue;
use common::{check, num, str};
use serde_json::json;

#[test]
fn list_continue_answers_as_the_web_does() {
    check("list-continue", |fun, args| {
        Some(match fun {
            "continueList" => json!(list_continue::continue_list(str(args, 0), num(args, 1) as usize)),
            "indentList" => json!(list_continue::indent_list(str(args, 0), num(args, 1) as usize, num(args, 2) as usize, args[3].as_bool().unwrap_or(false))),
            _ => return None,
        })
    });
}
