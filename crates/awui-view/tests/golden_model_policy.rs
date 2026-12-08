//! `src/shared/model-policy.ts` against `awui_view::model_policy`.
mod common;
use awui_view::model_policy::{self, ModelPolicy};
use common::{arg, check, str};
use serde_json::json;

#[test]
fn model_policy_answers_as_the_web_does() {
    check("model-policy", |fun, args| {
        Some(match fun {
            "modelRuleMatches" => json!(model_policy::model_rule_matches(str(args, 0), str(args, 1), args[2].as_str())),
            "modelAllowed" => json!(model_policy::model_allowed(&arg::<ModelPolicy>(args, 0), str(args, 1), args[2].as_str())),
            "allowedModelAlternatives" => json!(model_policy::allowed_model_alternatives(&arg::<ModelPolicy>(args, 0), str(args, 1))),
            "modelRefusal" => json!(model_policy::model_refusal(&arg::<ModelPolicy>(args, 0), str(args, 1), args[2].as_str(), args.get(3).and_then(serde_json::Value::as_str))),
            _ => return None,
        })
    });
}
