//! The delegation role document shared by `/api/settings` and native role editors.
//!
//! The patch schema is deliberately stricter than the saved execution validator:
//! unknown fields and out-of-range limits are refused before config.yml is changed,
//! with the first reason worded like TypeScript's Zod schema.

use serde_json::Value;

/// The four starter specialists Settings and a chat can add (explorer, oracle, designer, fixer). Each leaves
/// harness and model unset, so it runs on the caller's own until the person picks: no paid model is chosen for them.
/// The web's `src/shared/starter-roles.ts` is held to this file by a unit test.
pub fn starter_roles() -> Vec<crate::DelegationRoleSettings> {
    serde_json::from_str(include_str!("starter_roles.json")).expect("checked-in starter roles")
}

/// An agent's role id from its name, as awui-orchestrate's `agent_slug` and the web's `agentSlug` make it: lowercase,
/// every run of other characters one dash ("Rust reviewer" is `rust-reviewer`). Native clients match starters by it.
pub fn agent_slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() { slug.push(c); } else if !slug.is_empty() && !slug.ends_with('-') { slug.push('-'); }
    }
    slug.trim_end_matches('-').chars().take(64).collect()
}

/// The name an agent made from a role id gets: `rust-reviewer` is "Rust reviewer", whose slug is the id again.
pub fn agent_name_of(id: &str) -> String {
    let words = id.replace('-', " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// What restoring an agent's earlier version would change back, as one phrase (shared/agents.ts's `revisionWords`).
pub fn revision_words(changed: &[String]) -> String {
    let mut words: Vec<&str> = Vec::new();
    for key in changed {
        let word = match key.as_str() {
            "thinkingLevel" => "level",
            "permissionMode" => "permission mode",
            "preferredBotIds" => "preferred delegates",
            "maxCost" => "dollar cap",
            "maxInvocations" => "runs cap",
            "memoryEnabled" => "memory",
            "autoAcceptWorklog" => "work log",
            "route" => "when to use",
            "access" => "may change files",
            "isolation" => "own worktree",
            "followCaller" => "caller's harness",
            "fallbackHarness" => "fallback",
            "maxPerTask" | "maxConcurrent" | "maxPerSession" | "maxDepth" => "caps",
            "projects" => "offered in",
            other => other,
        };
        if !words.contains(&word) { words.push(word); }
    }
    if words.is_empty() { "same as now".into() } else { words.join(", ") }
}

/// Parse the strict editor schema. The returned values are normalized like Zod's
/// trim transforms, while explicit null optional targets remain explicit null.
pub fn delegation_roles_patch(value: &Value) -> Result<Vec<Value>, String> {
    let Some(items) = value.as_array() else { return Err(type_error("array", value)) };
    if items.len() > 64 { return Err("Too big: expected array to have <=64 items".into()); }
    items.iter().map(delegation_role_patch).collect()
}

/// One editor entry. Execution defaults are resolved later; they are not materialized here.
pub fn delegation_role_patch(value: &Value) -> Result<Value, String> {
    let Some(entry) = value.as_object() else { return Err(type_error("object", value)) };
    let known = ["id", "route", "prompt", "access", "isolation", "harness", "model", "thinkingLevel", "fallbackHarness", "maxPerTask", "maxConcurrent", "maxPerSession", "maxDepth"];
    let unknown = entry.keys().filter(|key| !known.contains(&key.as_str())).cloned().collect::<Vec<_>>();
    if !unknown.is_empty() {
        let quoted = unknown.iter().map(|key| format!("\"{key}\"")).collect::<Vec<_>>();
        return Err(format!("Unrecognized {}: {}", if quoted.len() == 1 { "key" } else { "keys" }, quoted.join(", ")));
    }
    let id = required_text(entry, "id")?;
    if !valid_slug(&id, true) { return Err("Invalid string: must match pattern /^[a-z][a-z0-9-]{0,63}$/".into()); }
    let route = required_text(entry, "route")?;
    if route.is_empty() { return Err("Too small: expected string to have >=1 characters".into()); }
    if route.chars().count() > 2000 { return Err("Too big: expected string to have <=2000 characters".into()); }

    let mut out = serde_json::Map::new();
    out.insert("id".into(), Value::String(id));
    out.insert("route".into(), Value::String(route));
    if let Some(value) = entry.get("prompt") {
        let prompt = optional_text(value, "prompt")?;
        if prompt.chars().count() > 16000 { return Err("Too big: expected string to have <=16000 characters".into()); }
        out.insert("prompt".into(), Value::String(prompt));
    }
    if let Some(value) = entry.get("access") {
        let Some(access) = value.as_str() else { return Err("Invalid option: expected one of \"read-only\"|\"write\"".into()) };
        if !matches!(access, "read-only" | "write") { return Err("Invalid option: expected one of \"read-only\"|\"write\"".into()); }
        out.insert("access".into(), value.clone());
    }
    if let Some(value) = entry.get("isolation") {
        let Some(isolation) = value.as_str() else { return Err("Invalid option: expected one of \"none\"|\"worktree\"".into()) };
        if !matches!(isolation, "none" | "worktree") { return Err("Invalid option: expected one of \"none\"|\"worktree\"".into()); }
        out.insert("isolation".into(), value.clone());
    }
    for key in ["harness", "fallbackHarness"] {
        if let Some(value) = entry.get(key) {
            if value.is_null() { out.insert(key.into(), Value::Null); continue; }
            let harness = optional_text(value, key)?;
            if !valid_slug(&harness, false) { return Err("Invalid string: must match pattern /^[a-z0-9][a-z0-9-]{0,63}$/".into()); }
            out.insert(key.into(), Value::String(harness));
        }
    }
    if let Some(value) = entry.get("model") {
        if value.is_null() { out.insert("model".into(), Value::Null); } else {
            let model = optional_text(value, "model")?;
            if model.is_empty() { return Err("Too small: expected string to have >=1 characters".into()); }
            if model.chars().count() > 512 { return Err("Too big: expected string to have <=512 characters".into()); }
            // The harness's own key: Pi's `provider/model`, Codex's bare `gpt-6-luna`.
            if model.chars().any(char::is_whitespace) { return Err("must be a model key without spaces".into()); }
            out.insert("model".into(), Value::String(model));
        }
    }
    if let Some(value) = entry.get("thinkingLevel") {
        if value.is_null() { out.insert("thinkingLevel".into(), Value::Null); } else {
            let level = optional_text(value, "thinkingLevel")?;
            if level.is_empty() { return Err("Too small: expected string to have >=1 characters".into()); }
            if level.chars().count() > 64 { return Err("Too big: expected string to have <=64 characters".into()); }
            out.insert("thinkingLevel".into(), Value::String(level));
        }
    }
    for (key, min, max) in [("maxPerTask", 1, 64), ("maxConcurrent", 1, 64), ("maxPerSession", 1, 500), ("maxDepth", 0, 4)] {
        if let Some(value) = entry.get(key) {
            let Some(number) = value.as_i64() else {
                if value.is_number() { return Err("Invalid input: expected int, received number".into()); }
                return Err(type_error("number", value));
            };
            if number < min { return Err(format!("Too small: expected number to be >={min}")); }
            if number > max { return Err(format!("Too big: expected number to be <={max}")); }
            out.insert(key.into(), Value::Number(number.into()));
        }
    }
    Ok(Value::Object(out))
}

fn required_text(entry: &serde_json::Map<String, Value>, key: &str) -> Result<String, String> {
    let Some(value) = entry.get(key) else { return Err("Invalid input: expected string, received undefined".into()) };
    optional_text(value, key)
}

fn optional_text(value: &Value, _key: &str) -> Result<String, String> {
    let Some(text) = value.as_str() else { return Err(type_error("string", value)) };
    Ok(text.trim().to_string())
}

fn type_error(expected: &str, value: &Value) -> String {
    let received = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    format!("Invalid input: expected {expected}, received {received}")
}

fn valid_slug(value: &str, letter_first: bool) -> bool {
    let mut bytes = value.bytes();
    let Some(first) = bytes.next() else { return false };
    let first_ok = if letter_first { first.is_ascii_lowercase() } else { first.is_ascii_lowercase() || first.is_ascii_digit() };
    first_ok && value.len() <= 64 && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_agent_name_and_its_role_id_round_trip() {
        assert_eq!(super::agent_slug("  Rust reviewer!! "), "rust-reviewer");
        assert_eq!(super::agent_name_of("rust-reviewer"), "Rust reviewer");
        assert_eq!(super::agent_slug(&super::agent_name_of("fixer")), "fixer");
    }

    #[test]
    fn the_starter_roles_pass_the_editor_schema() {
        let roles = super::starter_roles();
        assert_eq!(roles.iter().map(|role| role.id.as_str()).collect::<Vec<_>>(), ["explorer", "oracle", "designer", "fixer"]);
        super::delegation_roles_patch(&serde_json::to_value(&roles).unwrap()).expect("valid starters");
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn strict_role_errors_match_the_reference_first_reason() {
        let cases = [
            (json!({"id":"not valid","route":"No."}), "Invalid string: must match pattern /^[a-z][a-z0-9-]{0,63}$/"),
            (json!({"id":"ok","route":"Route","mystery":true}), "Unrecognized key: \"mystery\""),
            (json!({"id":"ok","route":"Route","model":"not model"}), "must be a model key without spaces"),
            (json!({"id":"ok","route":"Route","maxPerTask":0}), "Too small: expected number to be >=1"),
            (json!({"id":"ok","route":"Route","maxPerSession":501}), "Too big: expected number to be <=500"),
            (json!({"id":"ok"}), "Invalid input: expected string, received undefined"),
            (json!({"id":"ok","route":null}), "Invalid input: expected string, received null"),
            (json!({"id":"ok","route":" "}), "Too small: expected string to have >=1 characters"),
            (json!({"id":"ok","route":"R","maxDepth":1.5}), "Invalid input: expected int, received number"),
            (json!({"id":"ok","route":"R","maxDepth":5}), "Too big: expected number to be <=4"),
            (json!({"id":"ok","route":"R","maxConcurrent":65}), "Too big: expected number to be <=64"),
            (json!({"id":"ok","route":"R","access":"admin"}), "Invalid option: expected one of \"read-only\"|\"write\""),
            (json!({"id":"ok","route":"R","isolation":"sandbox"}), "Invalid option: expected one of \"none\"|\"worktree\""),
            (json!({"id":"ok","route":"R","harness":" BAD "}), "Invalid string: must match pattern /^[a-z0-9][a-z0-9-]{0,63}$/"),
            (json!({"id":"ok","route":"R","thinkingLevel":" "}), "Too small: expected string to have >=1 characters"),
            (json!({"id":"ok","route":"R","bad":1,"alsoBad":2}), "Unrecognized keys: \"bad\", \"alsoBad\""),
        ];
        for (value, expected) in cases { assert_eq!(delegation_role_patch(&value).unwrap_err(), expected); }
    }

    #[test]
    fn normalization_does_not_materialize_execution_defaults() {
        let parsed = delegation_roles_patch(&json!([{"id":" explorer ","route":" Review changes. ","model":null,"thinkingLevel":null}])).unwrap();
        assert_eq!(parsed, vec![json!({"id":"explorer","route":"Review changes.","model":null,"thinkingLevel":null})]);
    }

    #[test]
    fn the_list_bound_is_checked_before_an_entry_and_integer_and_size_caps_are_enforced() {
        assert_eq!(delegation_roles_patch(&json!({})).unwrap_err(), "Invalid input: expected array, received object");
        assert_eq!(delegation_roles_patch(&json!(null)).unwrap_err(), "Invalid input: expected array, received null");
        assert_eq!(delegation_roles_patch(&json!(vec![json!({"id":"bad id","route":"Route"});65])).unwrap_err(), "Too big: expected array to have <=64 items");
        assert_eq!(delegation_roles_patch(&json!([1])).unwrap_err(), "Invalid input: expected object, received number");
        assert_eq!(delegation_role_patch(&json!({"id":"ok","route":"x".repeat(2001)})).unwrap_err(), "Too big: expected string to have <=2000 characters");
        assert_eq!(delegation_role_patch(&json!({"id":"ok","route":"Route","prompt":"x".repeat(16001)})).unwrap_err(), "Too big: expected string to have <=16000 characters");
        assert_eq!(delegation_role_patch(&json!({"id":"ok","route":"Route","model":"x/".to_string()+&"m".repeat(512)})).unwrap_err(), "Too big: expected string to have <=512 characters");
    }
}
