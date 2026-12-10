//! Settings → Agents' delegation roles (`src/web/role-draft.ts`, ported). Execution holds one concrete model and
//! calls the description `route`; the form edits qualified model chips but never turns a glob into a stored target.
//! Unedited execution fields survive, so this draft is not an alternate role configuration of its own.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use crate::model_policy::{ModelPolicy, model_allowed, model_rule_matches};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleDraft {
    pub name: String,
    pub description: String,
    pub prompt: String,
    pub harness: String,
    pub models: Vec<String>,
    pub thinking_level: String,
    pub read_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleRule {
    pub max_per_task: Option<String>,
    pub max_concurrent: Option<String>,
    pub max_per_session: Option<String>,
    pub max_depth: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleBounds {
    pub max_live_tasks: u32,
    pub max_tasks_per_chat: u32,
    pub max_depth: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RolePolicyContext {
    pub policy: ModelPolicy,
    pub bounds: RoleBounds,
}

/// The exact settings fields are decoded here rather than depending on the executor crate (native clients need no executor).
/// A JSON map keeps optional fields out of a patch, exactly like TypeScript's optional properties.
pub fn role_draft_of(role: &Value) -> RoleDraft {
    let harness = role.get("harness").and_then(Value::as_str).unwrap_or("");
    let model = role.get("model").and_then(Value::as_str).filter(|model| !model.is_empty());
    RoleDraft {
        name: string(role, "id"), description: string(role, "route"), prompt: string(role, "prompt"), harness: harness.into(),
        models: model.map(|model| vec![format!("{}/{model}", if harness.is_empty() { "*" } else { harness })]).unwrap_or_default(), thinking_level: string(role, "thinkingLevel"),
        read_only: role.get("access").and_then(Value::as_str) != Some("write"),
    }
}
fn string(value: &Value, key: &str) -> String { value.get(key).and_then(Value::as_str).unwrap_or("").into() }

pub fn new_role_draft(harness: &str) -> RoleDraft {
    RoleDraft { name: String::new(), description: String::new(), prompt: String::new(), harness: harness.into(), models: Vec::new(), thinking_level: String::new(), read_only: true }
}

pub fn roles_changed(drafts: &[RoleDraft], saved: &[Value]) -> bool {
    if drafts.len() != saved.len() { return true; }
    drafts.iter().zip(saved).any(|(draft, saved)| {
        let before = role_draft_of(saved);
        draft.name != before.name || draft.description != before.description || draft.prompt != before.prompt || draft.harness != before.harness || draft.models != before.models || draft.thinking_level != before.thinking_level || draft.read_only != before.read_only
    })
}

pub fn role_model_glob(harness: &str, model: &str) -> String { format!("{}/{}", harness.trim(), model.trim()) }

/// `(ok, next models, refusal)`, the object's three fields in TypeScript's golden calls.
pub fn add_role_model(models: &[String], rule: &str) -> (bool, Vec<String>, Option<String>) {
    let glob = rule.trim();
    if !qualified(glob) { return (false, models.to_vec(), Some("A model pattern must be a harness/model glob.".into())); }
    if glob.chars().count() > 512 { return (false, models.to_vec(), Some("A model pattern must be at most 512 characters.".into())); }
    if models.iter().any(|model| model == glob) { return (false, models.to_vec(), Some(format!("{glob} is already in this role."))); }
    if !models.is_empty() { return (false, models.to_vec(), Some("Remove the current model before choosing another.".into())); }
    (true, vec![glob.into()], None)
}
fn qualified(rule: &str) -> bool {
    !rule.is_empty() && !rule.chars().any(char::is_whitespace) && rule.split_once('/').is_some_and(|(_, model)| !model.is_empty())
}
pub fn remove_role_model(models: &[String], rule: &str) -> Vec<String> { models.iter().filter(|model| model.as_str() != rule).cloned().collect() }

pub fn concrete_role_model(draft: &RoleDraft) -> Option<String> {
    let [rule] = draft.models.as_slice() else { return None; };
    let rule = rule.trim();
    if rule.is_empty() { return None; }
    let model = rule.split_once('/').map(|(_, model)| model).unwrap_or("");
    if model.is_empty() || model.contains(['*', '?']) { None } else { Some(model.into()) }
}

fn id_shape(name: &str) -> bool {
    name.len() <= 64 && name.bytes().next().is_some_and(|first| first.is_ascii_lowercase()) && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}
fn harness_shape(harness: &str) -> bool {
    harness.len() <= 64 && harness.bytes().next().is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit()) && harness.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// `at` locates the row when an API or golden replay deserialized structurally equal drafts; the web keeps object identity.
pub fn role_issue_at(draft: &RoleDraft, all: &[RoleDraft], at: usize, context: Option<&RolePolicyContext>) -> Option<String> {
    role_issue_inner(draft, all, at, context)
}

pub fn role_issue(draft: &RoleDraft, all: &[RoleDraft], context: Option<&RolePolicyContext>) -> Option<String> {
    let at = all.iter().position(|other| std::ptr::eq(draft, other)).unwrap_or(0);
    role_issue_inner(draft, all, at, context)
}

fn role_issue_inner(draft: &RoleDraft, all: &[RoleDraft], at: usize, context: Option<&RolePolicyContext>) -> Option<String> {
    let name = draft.name.trim();
    if !id_shape(name) { return Some("A role name starts with a lowercase letter and uses only lowercase letters, digits, and dashes (at most 64 characters).".into()); }
    if all.iter().enumerate().any(|(i, other)| i > at && other.name.trim() == name) { return Some(format!("The role {name} is already defined.")); }
    let route = draft.description.trim();
    if route.is_empty() { return Some("A role needs a description a delegating agent can use.".into()); }
    if route.chars().count() > 2_000 { return Some("A role description must be at most 2000 characters.".into()); }
    if draft.prompt.chars().count() > 16_000 { return Some("Role instructions must be at most 16000 characters.".into()); }
    let harness = draft.harness.trim();
    if !harness.is_empty() && !harness_shape(harness) { return Some("A role harness must be a lowercase harness id.".into()); }
    if draft.models.len() > 1 { return Some("Choose one concrete model; remove an extra pattern first.".into()); }
    if draft.models.iter().any(|rule| !qualified(rule.trim()) || rule.trim().chars().count() > 512) { return Some("Every model pattern must be a harness/model glob of at most 512 characters.".into()); }
    if harness.is_empty() && !draft.models.is_empty() { return Some("Choose a harness before adding model patterns.".into()); }
    if draft.models.iter().any(|rule| rule.split_once('/').map(|(prefix, _)| prefix) != Some(harness)) { return Some("A role's model pattern must select its own harness.".into()); }
    if !draft.models.is_empty() && concrete_role_model(draft).is_none() { return Some("Choose a concrete provider/model, or remove the pattern to use the harness default.".into()); }
    if draft.thinking_level.trim().chars().count() > 64 { return Some("A thinking level must be 1–64 characters.".into()); }
    if let Some(context) = context && !harness.is_empty() && !model_allowed(&context.policy, harness, concrete_role_model(draft).as_deref()) { return Some("This role's model is outside the allowed delegation models.".into()); }
    if let Some(context) = context && !harness.is_empty() && context.policy.allowed_models.as_ref().is_some_and(|rules| !rules.is_empty()) && draft.models.is_empty() && !context.policy.allowed_models.as_ref().is_some_and(|rules| rules.iter().any(|rule| model_rule_matches(rule, harness, None))) { return Some("The overall model rules need a delegation default for this harness.".into()); }
    None
}

pub fn role_rules_issue(rules: &RoleRule, bounds: &RoleBounds) -> Option<String> {
    let at = |key: &str| {
        let text = match key { "maxPerTask" => &rules.max_per_task, "maxConcurrent" => &rules.max_concurrent, "maxPerSession" => &rules.max_per_session, _ => &rules.max_depth };
        text.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
    };
    let number = |key: &str| at(key).and_then(|text| text.parse::<i64>().ok());
    for key in ["maxPerTask", "maxConcurrent", "maxPerSession", "maxDepth"] {
        let Some(text) = at(key) else { continue; };
        if number(key).is_none() || (text.parse::<f64>().ok().is_some_and(|fraction| fraction == number(key).unwrap_or(0) as f64) == false) { return Some(format!("{key} must be a whole number.")); }
        let value = number(key).unwrap_or_default();
        if key != "maxDepth" && value < 1 { return Some(format!("{key} must be at least 1.")); }
        if key == "maxDepth" && value < 0 { return Some("maxDepth must be 0 or more.".into()); }
        if key == "maxDepth" && value > i64::from(bounds.max_depth) { return Some(format!("{key} must not exceed the overall bound {}.", bounds.max_depth)); }
        if ["maxPerTask", "maxConcurrent"].contains(&key) && value > i64::from(bounds.max_live_tasks) { return Some(format!("{key} must not exceed the overall bound {}.", bounds.max_live_tasks)); }
        if key == "maxPerSession" && value > i64::from(bounds.max_tasks_per_chat) { return Some(format!("{key} must not exceed the overall bound {}.", bounds.max_tasks_per_chat)); }
    }
    if let (Some(per_task), Some(session)) = (number("maxPerTask"), number("maxPerSession")) && per_task > session { return Some("maxPerTask must not exceed maxPerSession.".into()); }
    if let (Some(per_task), Some(concurrent)) = (number("maxPerTask"), number("maxConcurrent")) && concurrent > per_task { return Some("maxConcurrent must not exceed maxPerTask.".into()); }
    None
}

pub fn roles_issue(drafts: &[RoleDraft], context: Option<&RolePolicyContext>) -> Option<String> {
    for (at, draft) in drafts.iter().enumerate() {
        if let Some(issue) = role_issue_at(draft, drafts, at, context) {
            let name = draft.name.trim();
            return Some(if name.is_empty() { issue } else { format!("{name}: {issue}") });
        }
    }
    None
}

pub fn role_patch_of(draft: &RoleDraft, saved: Option<&Value>) -> Value {
    let mut role = saved.and_then(Value::as_object).cloned().unwrap_or_default();
    role.insert("id".into(), Value::String(draft.name.trim().into()));
    role.insert("route".into(), Value::String(draft.description.trim().into()));
    role.insert("prompt".into(), Value::String(draft.prompt.trim().into()));
    role.insert("access".into(), Value::String(if draft.read_only { "read-only" } else { "write" }.into()));
    role.insert("isolation".into(), Value::String(saved.and_then(|saved| saved.get("isolation")).and_then(Value::as_str).unwrap_or("none").into()));
    role.insert("harness".into(), if draft.harness.trim().is_empty() { Value::Null } else { Value::String(draft.harness.trim().into()) });
    role.insert("model".into(), concrete_role_model(draft).map(Value::String).unwrap_or(Value::Null));
    role.insert("thinkingLevel".into(), if draft.thinking_level.trim().is_empty() { Value::Null } else { Value::String(draft.thinking_level.trim().into()) });
    Value::Object(Map::from_iter(role))
}

pub fn roles_patch_of(drafts: &[RoleDraft], saved: &[Value]) -> Vec<Value> {
    drafts.iter().enumerate().map(|(i, draft)| role_patch_of(draft, saved.get(i))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_saved_advanced_role_round_trips_unchanged() {
        let role = json!({"id": "explorer", "route": "Find evidence.", "prompt": "Read only.", "access": "read-only", "isolation": "none", "harness": "fake", "model": "acme/good", "thinkingLevel": "low", "fallbackHarness": "fake-b", "maxPerTask": 3, "maxConcurrent": 1, "maxPerSession": 8, "maxDepth": 0});
        let draft = role_draft_of(&role);
        assert!(!roles_changed(std::slice::from_ref(&draft), std::slice::from_ref(&role)));
        assert_eq!(role_patch_of(&draft, Some(&role)), role);
    }
}
