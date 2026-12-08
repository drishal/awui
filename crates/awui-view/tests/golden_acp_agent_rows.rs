//! `src/web/acp-agent-rows.ts` against `awui_view::acp_agent_rows`.
mod common;
use awui_view::acp_agent_rows::{self, AcpAgentRow};
use common::{arg, check};
use serde_json::{json, Value};

#[test]
fn acp_agent_rows_answer_as_the_web_does() {
    check("acp-agent-rows", |fun, args| {
        Some(match fun {
            "settingsToAcpRow" => json!(acp_agent_rows::settings_to_acp_row(&arg(args, 0))),
            "patchToAcpRow" => json!(acp_agent_rows::patch_to_acp_row(&arg(args, 0))),
            "acpRowToPatch" => json!(acp_agent_rows::acp_row_to_patch(&arg::<AcpAgentRow>(args, 0))),
            _ => return None,
        })
    });
}

#[test]
fn json_helper_reads_objects() {
    assert_eq!(json!({"a": 1}), serde_json::json!({"a": 1}));
}
