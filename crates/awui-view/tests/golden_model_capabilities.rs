//! `src/web/model-capabilities.ts` against `awui_view::model_capabilities`.
mod common;
use awui_client::ModelInfo;
use awui_view::model_capabilities::capability_lines;
use common::{arg, check};
use serde_json::json;

#[test]
fn model_capabilities_answer_as_the_web_does() {
    check("model-capabilities", |fun, args| match fun {
        "capabilityLines" => Some(json!(capability_lines(&arg::<ModelInfo>(args, 0)))),
        _ => None,
    });
}
