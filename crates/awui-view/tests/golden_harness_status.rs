//! `src/web/harness-status.ts` against `awui_view::harness_status`.
mod common;
use awui_client::{Bootstrap, HarnessStatus};
use awui_view::harness_status;
use common::{arg, check};
use serde_json::{Map, Value, json, to_value};

#[test]
fn harness_status_answers_as_the_web_does() {
    check("harness-status", |fun, args| {
        Some(match fun {
            "mergeHarnesses" => {
                let before: Bootstrap = arg(args, 0);
                let merged = harness_status::merge_harnesses(&before, &arg::<Vec<HarnessStatus>>(args, 1));
                let value = to_value(&merged).unwrap();
                let projected = value["harnesses"].as_array().unwrap().iter().map(|row| {
                    let mut object = Map::new();
                    for field in ["id", "displayName", "available", "enabled", "version", "versionDetail", "reason", "accent", "setupCommand", "warnings", "capabilities", "overrides"] {
                        if let Some(value) = row.get(field) { object.insert(field.into(), value.clone()); }
                    }
                    Value::Object(object)
                }).collect::<Vec<_>>();
                // The case reports identity separately, while rendering only the merge's inspected fields.
                json!({"same": matches!(merged, std::borrow::Cow::Borrowed(_)), "harnesses": projected, "home": merged.home})
            }
            _ => return None,
        })
    });
}
