//! `src/shared/model-prefs.ts` against `awui_view::model_prefs`.
mod common;
use awui_client::ModelInfo;
use awui_view::model_prefs as prefs;
use common::{arg, check, str};
use serde_json::json;
/// `ModelInfo` carries explicit optional fields for wire transport; the browser's `undefined` fields are absent.
fn models_json(model: &ModelInfo) -> serde_json::Value {
    let value = json!(model);
    let Some(fields) = value.as_object() else { return value };
    let mut fields = fields.clone();
    fields.retain(|_, value| !value.is_null());

    serde_json::Value::Object(fields)
}

#[test]
fn model_prefs_answers_as_the_web_does() {
    check("model-prefs", |fun, args| {
        Some(match fun {
            "isModelKey" => json!(prefs::is_model_key(str(args, 0))),
            "customModelInfo" => { let mut value = models_json(&prefs::custom_model_info(&arg(args, 0))); value.as_object_mut().unwrap().remove("levels"); value },
            "applyModelPrefs" => {
                let result = prefs::apply_model_prefs(&arg::<Vec<ModelInfo>>(args, 0), if args[1].is_null() { None } else { Some(arg::<prefs::ModelPrefs>(args, 1)) }.as_ref(), &arg::<Vec<Option<String>>>(args, 2));
                let input = arg::<Vec<ModelInfo>>(args, 0);
                let models = |model: &ModelInfo| {
                    let mut value = models_json(model);
                    // A synthesized custom row has no optional levels; an input row's explicit empty list spreads through unchanged.
                    if !input.iter().any(|input| input.key == model.key) { value.as_object_mut().unwrap().remove("levels"); }
                    value
                };
                json!({"shown": result.shown.iter().map(models).collect::<Vec<_>>(), "hidden": result.hidden.iter().map(models).collect::<Vec<_>>()})
            },
            "toggleFavoriteModel" => json!(prefs::toggle_favorite_model(&arg(args, 0), str(args, 1))),
            "toggleHiddenModel" => json!(prefs::toggle_hidden_model(&arg(args, 0), str(args, 1))),
            "addCustomModel" => json!(prefs::add_custom_model(&arg(args, 0), &arg(args, 1))),
            "removeCustomModel" => json!(prefs::remove_custom_model(&arg(args, 0), str(args, 1))),
            _ => return None,
        })
    });
}
