//! `src/web/harness-policy.ts` against `awui_view::harness_policy`.
mod common;
use awui_view::harness_policy::{self, HarnessScope, PolicyHarness};
use common::{check, str};
use serde::Deserialize;
use serde_json::json;

/// The TS `PolicyHarness` carries only an id and optional capabilities; the shared `HarnessOf` type's
/// other fields are irrelevant to the policy, so the adapter fills them with defaults.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PolicyArg {
    id: String,
    #[serde(default)]
    capabilities: Option<HarnessScope>,
}

fn harnesses(args: &[serde_json::Value]) -> Vec<PolicyHarness> {
    let parsed: Vec<PolicyArg> = serde_json::from_value(args.first().cloned().unwrap_or(serde_json::Value::Null)).unwrap();
    parsed.into_iter().map(|h| PolicyHarness {
        id: h.id,
        display_name: String::new(),
        available: true,
        reason: None,
        capabilities: h.capabilities,
    }).collect()
}

#[test]
fn harness_policy_answers_as_the_web_does() {
    check("harness-policy", |fun, args| {
        Some(match fun {
            "projectScoped" => json!(harness_policy::project_scoped(&harnesses(args), str(args, 1))),
            _ => return None,
        })
    });
}
