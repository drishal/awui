//! `src/web/role-draft.ts` against `awui_view::role_draft`.
mod common;
use awui_view::role_draft::{self as r, RoleBounds, RoleDraft, RolePolicyContext, RoleRule};
use common::{arg, check, str};
use serde_json::{Value, json};

#[test]
fn role_draft_answers_as_the_web_does() {
    check("role-draft", |fun, args| match fun {
        "roleDraftOf" => Some(json!(r::role_draft_of(&arg(args, 0)))),
        "newRoleDraft" => Some(json!(r::new_role_draft(str(args, 0)))),
        "rolesChanged" => Some(json!(r::roles_changed(&arg::<Vec<RoleDraft>>(args, 0), &arg::<Vec<Value>>(args, 1)))),
        "roleModelGlob" => Some(json!(r::role_model_glob(str(args, 0), str(args, 1)))),
        "addRoleModel" => {
            let (ok, models, issue) = r::add_role_model(&arg::<Vec<String>>(args, 0), str(args, 1));
            Some(json!({"ok": ok, "models": models, "issue": issue}))
        },
        "removeRoleModel" => Some(json!(r::remove_role_model(&arg::<Vec<String>>(args, 0), str(args, 1)))),
        "concreteRoleModel" => Some(json!(r::concrete_role_model(&arg(args, 0)))),
        "roleIssue" => {
            let (drafts, context) = args_and_context(args);
            let draft = drafts[0].clone();
            Some(json!(r::role_issue_at(&draft, &drafts, 0, context.as_ref())))
        },
        "roleRulesIssue" => Some(json!(r::role_rules_issue(&arg::<RoleRule>(args, 0), &arg::<RoleBounds>(args, 1)))),
        "rolesIssue" => {
            let drafts: Vec<RoleDraft> = arg(args, 0);
            let context = args.get(2).map(|value| serde_json::from_value::<RolePolicyContext>(value.clone()).expect("context"));
            Some(json!(r::roles_issue(&drafts, context.as_ref())))
        },
        "rolePatchOf" => Some(r::role_patch_of(&arg(args, 0), args.get(1))),
        "rolesPatchOf" => Some(json!(r::roles_patch_of(&arg::<Vec<RoleDraft>>(args, 0), &arg::<Vec<Value>>(args, 1)))),
        _ => None,
    });
}

fn args_and_context(args: &[Value]) -> (Vec<RoleDraft>, Option<RolePolicyContext>) {
    let drafts = match args.get(1) {
        Some(Value::Array(drafts)) => serde_json::from_value::<Vec<RoleDraft>>(Value::Array(drafts.clone())).expect("drafts"),
        _ => vec![serde_json::from_value::<RoleDraft>(args[0].clone()).expect("draft")],
    };
    let context = args.get(2).map(|value| serde_json::from_value(value.clone()).expect("context"));
    (drafts, context)
}
