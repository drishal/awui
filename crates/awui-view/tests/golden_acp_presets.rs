//! `src/shared/acp-presets.ts` against `awui_view::acp_presets`.
mod common;
use awui_view::acp_presets;
use common::{arg, check, str};
use serde_json::json;

#[test]
fn acp_presets_answers_as_the_web_does() {
    check("acp-presets", |fun, args| Some(match fun {
        "acpPresets" => json!(*acp_presets::ACP_PRESETS),
        "presetForCommand" => json!(acp_presets::preset_for_command(str(args, 0), &arg::<Vec<String>>(args, 1))),
        _ => return None,
    }));
}
