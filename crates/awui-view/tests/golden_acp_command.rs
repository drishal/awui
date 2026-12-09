//! `src/shared/acp-command.ts` against `awui_view::acp_command`.
mod common;
use awui_view::acp_command;
use common::{arg, check, str};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn taken(value: &Value) -> BTreeMap<String, bool> {
    value.as_object().map(|taken| taken.iter().map(|(id, value)| (id.clone(), value.as_bool().unwrap_or(false))).collect()).unwrap_or_default()
}

#[test]
fn acp_command_answers_as_the_web_does() {
    check("acp-command", |fun, args| Some(match fun {
        "splitCommandLine" => json!(acp_command::split_command_line(str(args, 0))),
        "joinCommandLine" => json!(acp_command::join_command_line(str(args, 0), &arg::<Vec<String>>(args, 1))),
        "slugFor" => match acp_command::slug_for(str(args, 0), str(args, 1), &taken(&args[2])) {
            Some(id) => json!({"value": id}),
            None => json!({"error": "No available id for this agent"}),
        },
        _ => return None,
    }));
}
