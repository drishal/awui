//! `src/web/model-rows.ts` against `awui_view::model_rows`.
mod common;
use awui_client::ModelInfo;
use awui_view::model_rows as m;
use common::{arg, check, str};
use serde_json::{json, Value};

#[test]
fn model_rows_answer_as_the_web_does() {
    check("model-rows", |fun, args| Some(match fun {
        "modelFamily" => json!(m::model_family(str(args, 0))),
        "modelMark" => json!(m::model_mark(str(args, 0))),
        "modelFilters" => json!(m::model_filters(&arg::<Vec<ModelInfo>>(args, 0), arg(args, 1), arg(args, 2), args.get(3).and_then(Value::as_str))),
        "levelWord" => json!(m::level_word(&arg::<ModelInfo>(args, 0))),
        "sameNames" => json!(m::same_names(&arg::<Vec<ModelInfo>>(args, 0))),
        "nameParts" => json!(m::name_parts(str(args, 0), str(args, 1))),
        _ => return None,
    }));
}
