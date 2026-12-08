//! The pure copy text of `src/web/resume-command.ts` against its Rust port.
mod common;
use awui_client::ResumeCommand;
use awui_view::resume_command;
use common::{arg, check};
use serde_json::json;

#[test]
fn resume_command_answers_as_the_web_does() {
    check("resume-command", |fun, args| {
        Some(match fun {
            "resumeCopyText" => json!(resume_command::resume_copy_text(&arg::<ResumeCommand>(args, 0), args[1].as_bool().unwrap())),
            _ => return None,
        })
    });
}
