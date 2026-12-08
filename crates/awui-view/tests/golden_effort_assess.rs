//! `src/web/effort-assess.ts` against `awui_view::effort_assess`.
mod common;
use awui_view::effort_assess::{assess_of, assess_of_with_names, order_desc_of, order_desc_of_with_names, title_of};
use common::{check, num, str};
use serde_json::json;

#[test]
fn effort_assess_answers_as_the_web_does() {
    check("effort-assess", |fun, args| {
        Some(match fun {
            "assessOf" => { let at = num(args, 1); if at < 0.0 { serde_json::Value::Null } else { json!(assess_of(&levels(args), at as usize)) } },
            "orderDescOf" => json!(order_desc_of(&levels(args))),
            "assessCustom" => json!(assess_of_with_names(&levels(args), num(args, 1) as usize, custom)),
            "orderCustom" => json!(order_desc_of_with_names(&levels(args), custom)),
            "titleOf" => json!(title_of(str(args, 0))),
            _ => return None,
        })
    });
}

fn levels(args: &[serde_json::Value]) -> Vec<String> { args[0].as_array().unwrap_or(&Vec::new()).iter().filter_map(|value| value.as_str().map(Into::into)).collect() }
fn custom(level: &str) -> String { if level.is_empty() { "Default".into() } else { level.to_uppercase() } }
