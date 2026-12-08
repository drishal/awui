//! `src/web/model-search.ts` against `awui_view::model_search`.
mod common;
use awui_client::ModelInfo;
use awui_view::model_search as m;
use common::{arg, check, str};
use serde_json::{json, Value};

/// Optional capabilities are absent in browser data, not explicit nulls on its wire.
fn model_json(model: &ModelInfo, input: &Value) -> Value {
    let value = json!(model);
    let Some(fields) = value.as_object() else { return value };
    let mut fields = fields.clone();
    fields.retain(|_, value| !value.is_null());
    if input.get("levels").is_none() { fields.remove("levels"); }
    Value::Object(fields)
}
fn models_json(models: &[ModelInfo], input: &Value) -> Value {
    models.iter().map(|model| model_json(model, input.as_array().and_then(|list| list.iter().find(|row| row["key"] == model.key)).unwrap_or(&Value::Null))).collect()
}
fn groups_json(groups: &[m::ModelGroup], input: &Value) -> Value { groups.iter().map(|group| json!({"provider": group.provider, "models": models_json(&group.models, input)})).collect() }

#[test]
fn model_search_answers_as_the_web_does() {
    check("model-search", |fun, args| Some(match fun {
        "normalize" => json!(m::normalize(str(args, 0))),
        "matchRank" => json!(m::match_rank(str(args, 0), &arg::<ModelInfo>(args, 1))),
        "compareModels" => models_json(&m::compare_models(&arg::<Vec<ModelInfo>>(args, 0), str(args, 1), &arg::<Vec<String>>(args, 2)), &args[0]),
        "groupModels" => groups_json(&m::group_models(&arg::<Vec<ModelInfo>>(args, 0), str(args, 1), args.get(2).and_then(Value::as_str)), &args[0]),
        _ => return None,
    }));
}
