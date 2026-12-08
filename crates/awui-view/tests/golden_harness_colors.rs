//! `src/web/harness-colors.ts` against `awui_view::harness_colors`.
mod common;
use awui_view::harness_colors::{self, HarnessColorInput};
use common::{arg, check};
use serde_json::{json, Value};

#[test]
fn harness_colors_answers_as_the_web_does() {
    check("harness-colors", |fun, args| Some(match fun {
        "harnessColor" => {
            let property = harness_colors::harness_color(args.get(0).and_then(Value::as_str));
            property.map_or_else(|| json!({}), |p| json!({p.property: p.value}))
        }
        "applyHarnessAccents" => {
            let map = harness_colors::harness_accents(&arg::<Vec<HarnessColorInput>>(args, 0))
                .into_iter().map(|p| (p.property, p.value.into())).collect::<serde_json::Map<String, Value>>();
            Value::Object(map)
        }
        "applyHarnessEffects" => json!(harness_colors::harness_accents(&arg::<Vec<HarnessColorInput>>(args, 0)).into_iter().map(|p| [p.property, p.value]).collect::<Vec<_>>()),
        _ => return None,
    }))
}
