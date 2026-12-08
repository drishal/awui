//! `src/web/acp-add-flow.ts` against `awui_view::acp_add_flow`.
mod common;
use awui_view::acp_add_flow::{self, AcpDraft, AcpEnvRow};
use common::{arg, check, num, str};
use serde_json::{json, Map, Value};

fn env_rows(value: &Value) -> Vec<AcpEnvRow> { serde_json::from_value(value.clone()).unwrap() }

fn draft(args: &[Value]) -> AcpDraft { arg(args, 0) }

fn taken(args: &[Value], at: usize) -> std::collections::BTreeMap<String, bool> {
    args.get(at)
        .and_then(Value::as_object)
        .map(|object| object.iter().map(|(key, value)| (key.clone(), value.as_bool().unwrap_or(false))).collect())
        .unwrap_or_default()
}

#[test]
fn acp_add_flow_answers_as_the_web_does() {
    check("acp-add-flow", |fun, args| {
        Some(match fun {
            "emptyDraft" => json!(acp_add_flow::empty_draft()),
            "envRowsOf" => json!(acp_add_flow::env_rows_of(str(args, 0))),
            "envTextOf" => json!(acp_add_flow::env_text_of(arg::<Vec<AcpEnvRow>>(args, 0).as_slice())),
            "draftFromPreset" => json!(acp_add_flow::draft_from_preset(&arg(args, 0), &taken(args, 1))),
            "draftFromRegistry" => json!(acp_add_flow::draft_from_registry(&arg(args, 0), &taken(args, 1))),
            "draftToRow" => json!(acp_add_flow::draft_to_row(&draft(args))),
            "idProblem" => json!(acp_add_flow::id_problem(str(args, 0), &taken(args, 1))),
            "presetFound" => json!(acp_add_flow::preset_found(&arg(args, 0), &taken(args, 1))),
            "presetMissing" => json!(acp_add_flow::preset_missing(&arg(args, 0), &taken(args, 1))),
            "presetBuiltInMark" => json!(acp_add_flow::preset_built_in_mark(&arg(args, 0))),
            "monogramOf" => json!(acp_add_flow::monogram_of(str(args, 0))),
            "rowHasLaunch" => {
                let command = str(args, 1);
                let row_args: Vec<String> = arg::<Vec<String>>(args, 2);
                json!(acp_add_flow::row_has_launch(&arg(args, 0), command, row_args.as_slice()))
            }
            "presetAdded" => json!(acp_add_flow::preset_added(&arg(args, 0), arg::<Vec<awui_view::acp_agent_rows::AcpAgentRow>>(args, 1).as_slice())),
            _ => return None,
        })
    });
}

#[test]
fn str_and_num_helpers_read_arguments() {
    assert_eq!(str(&[json!("x")], 0), "x");
    assert_eq!(num(&[json!(1)], 0), 1.0);
    assert_eq!(Map::new().len(), 0);
}
