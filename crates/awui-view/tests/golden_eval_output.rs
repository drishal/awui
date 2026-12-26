//! `src/shared/eval-output.ts` against `awui_view::eval_output`.
mod common;
use awui_view::eval_output::eval_output;
use common::{check, str};
use serde_json::{Value, json};

#[test]
fn eval_output_answers_as_the_web_does() {
    check("eval-output", |fun, args| {
        Some(match fun {
            "evalOutput" => json!(eval_output(str(args, 0), args[1].as_array().map_or(&[], Vec::as_slice), args[2] == Value::Bool(true))),
            _ => return None,
        })
    });
}
