//! `src/shared/terminal-limits.ts` against `awui_view::terminal_limits`.
mod common;
use awui_view::terminal_limits;
use common::check;
use serde_json::json;

#[test]
fn terminal_limits_answers_as_the_web_does() {
    check("terminal-limits", |fun, _| Some(match fun {
        "terminalWriteMax" => json!(terminal_limits::TERMINAL_WRITE_MAX),
        _ => return None,
    }));
}
