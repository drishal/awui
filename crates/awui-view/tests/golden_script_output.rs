//! `src/web/script-output.ts` against `awui_view::script_output`.
mod common;
use awui_view::script_output::script_output_parts;
use common::{check, str};
use serde_json::json;

#[test]
fn script_output_answers_as_the_web_does() {
    check("script-output", |fun, args| {
        Some(match fun {
            "scriptOutputParts" => json!(script_output_parts(str(args, 0))),
            _ => return None,
        })
    });
}
