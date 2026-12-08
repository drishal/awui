//! `src/web/model-label.ts` against `awui_view::model_label`.
mod common;
use awui_client::ModelInfo;
use awui_view::model_label as m;
use common::{arg, check};
use serde_json::{json, Value};

fn model_json(model: Option<&ModelInfo>, input: &Value) -> Value {
    let Some(model) = model else { return Value::Null };
    let value = json!(model);
    let Some(fields) = value.as_object() else { return value };
    let mut fields = fields.clone();
    fields.retain(|_, value| !value.is_null());
    let original = input["models"].as_array().and_then(|models| models.iter().find(|row| row["key"] == model.key));
    if original.and_then(|row| row.get("levels")).is_none() { fields.remove("levels"); }
    Value::Object(fields)
}

#[test]
fn model_label_answers_as_the_web_does() {
    check("model-label", |fun, args| match fun {
        "chipWords" => {
            let words = m::chip_words(&arg::<m::ChipInput>(args, 0));
            Some(json!({"model": model_json(words.model.as_ref(), &args[0]), "name": words.name, "level": words.level, "label": words.label}))
        }
        _ => None,
    });
}
