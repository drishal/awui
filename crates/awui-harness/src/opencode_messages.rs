//! OpenCode's model/agent catalogs and stored messages as awui's shapes
//! (`opencode-messages.ts`). Wire-only provider credentials are not read.
use serde_json::{Value, json};

/// `provider/model`, as the protocol's model key names it.
pub fn model_key(reference: &Value) -> Option<String> {
    let provider = reference.get("providerID")?.as_str()?;
    let id = reference.get("id")?.as_str()?;
    (!provider.is_empty() && !id.is_empty()).then(|| format!("{provider}/{id}"))
}

/// The variant override; `default` is OpenCode's own choice, not a level.
pub fn level_of(reference: &Value) -> Option<String> {
    match reference.get("variant").and_then(Value::as_str) {
        Some(level) if !level.is_empty() && level != "default" => Some(level.to_string()),
        _ => None,
    }
}

/// Selectable conversation roles: subagents and hidden title generators stay out.
pub fn primary_agents(raw: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for agent in raw.as_array().into_iter().flatten().take(64) {
        if agent.get("mode").and_then(Value::as_str) != Some("primary") || agent.get("hidden").and_then(Value::as_bool) == Some(true) { continue; }
        let Some(id) = agent.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) else { continue };
        if out.iter().any(|existing: &Value| existing.get("id").and_then(Value::as_str) == Some(id)) { continue; }
        out.push(json!({
            "id": id.chars().take(128).collect::<String>(),
            "label": agent.get("name").and_then(Value::as_str).unwrap_or(id).chars().take(80).collect::<String>(),
            "description": agent.get("description").and_then(Value::as_str).unwrap_or("").chars().take(400).collect::<String>(),
        }));
    }
    out
}

/// Stored steps and calls as display items. Creates exactly one user or assistant item
/// per source item, then its tool calls; idle and config-change rows are not transcript turns.
pub fn transcript_of(messages: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for message in messages {
        let timestamp = message.get("time").and_then(|time| time.get("created")).cloned().unwrap_or(Value::Null);
        let mut add = |mut item: Value| { let next = out.len(); item["id"] = json!(format!("h{next}")); out.push(item); };
        match message.get("type").and_then(Value::as_str) {
            Some("user") => add(json!({"kind":"user","text":message.get("text").and_then(Value::as_str).unwrap_or(""),"at":timestamp})),
            Some("assistant") => {
                for part in message.get("content").and_then(Value::as_array).into_iter().flatten() {
                    match part.get("type").and_then(Value::as_str) {
                        Some("text") => add(json!({"kind":"assistant","text":part.get("text").and_then(Value::as_str).unwrap_or(""),"thinking":"","model":message.get("model").and_then(model_key),"at":timestamp,"endedAt":timestamp})),
                        Some("tool") => {
                            let state = part.get("state").cloned().unwrap_or_else(|| json!({}));
                            let output = state.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|content| content.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
                            let error = state.get("status").and_then(Value::as_str) == Some("error");
                            let summary = if output.is_empty() { "Tool failed".to_string() } else { output };
                            add(json!({"kind":"tool","toolCallId":part.get("id"),"name":part.get("name").and_then(Value::as_str).unwrap_or("tool"),"args":state.get("input"),"output":summary,"summary":summary,"status":if error {json!("error")} else {json!("done")},"details":state.get("metadata")}));
                        }
                        _ => {}
                    }
                }
                if message.get("error").and_then(|err| err.get("message")).and_then(Value::as_str).is_some() {
                    add(json!({"kind":"assistant","text":"","thinking":"", "error":message.get("error").and_then(|err| err.get("message")),"at":timestamp,"endedAt":timestamp}));
                }
            }
            Some("compaction") if message.get("status").and_then(Value::as_str) != Some("failed") => add(json!({"kind":"compaction","at":timestamp})),
            _ => {}
        }
    }
    out
}

/// Result patches fold into the one unified diff the unchanged viewer parses.
pub fn tool_details(metadata: &Value) -> Option<Value> {
    let patches: Vec<&str> = metadata.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(|file| file.get("patch").and_then(Value::as_str)).filter(|patch| !patch.is_empty()).collect();
    let mut details = metadata.clone();
    if !patches.is_empty() { details["diff"] = json!(patches.join("\n")); }
    (!details.is_null()).then_some(details)
}

/// The most recent todo call's list.
pub fn latest_todos(messages: &[Value]) -> Vec<crate::types::TodoItem> {
    for message in messages.iter().rev() {
        for part in message.get("content").and_then(Value::as_array).into_iter().flatten().rev() {
            if part.get("type").and_then(Value::as_str) != Some("tool") { continue; }
            let todos = part.get("state").and_then(|state| state.get("input")).and_then(|input| input.get("todos"));
            if let Some(todos) = todos { return crate::opencode_updates::todos_of(todos); }
        }
    }
    Vec::new()
}

/// The session's whole usage, computed from its own steps.
pub fn usage_totals(messages: &[Value]) -> crate::types::StepUsage {
    let mut total = crate::types::StepUsage::default();
    for message in messages {
        let usage = step_usage(message);
        total.input += usage.input;
        total.output += usage.output;
        total.cache_read += usage.cache_read;
        total.cache_write += usage.cache_write;
        if let Some(cost) = usage.cost { total.cost = Some(total.cost.unwrap_or(0.0) + cost); }
    }
    total
}
/// Models, context windows, and default thinking levels, without the provider's settings.
pub fn models(raw: &Value) -> (Vec<Value>, std::collections::BTreeMap<String, u64>) {
    let mut out = Vec::new();
    let mut windows = std::collections::BTreeMap::new();
    for model in raw.as_array().into_iter().flatten() {
        if model.get("enabled").and_then(Value::as_bool) == Some(false) { continue; }
        let Some(key) = model_key(model) else { continue };
        let levels: Vec<String> = model.get("variants").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|level| level.get("id").and_then(Value::as_str))
            .filter(|level| !["", "none", "default"].contains(level))
            .map(str::to_string).collect();
        let provider = model.get("providerID").and_then(Value::as_str).unwrap_or("");
        let id = model.get("id").and_then(Value::as_str).unwrap_or("");
        let name = model.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or(id);
        let vision = model.get("capabilities").and_then(|caps| caps.get("input")).and_then(Value::as_array)
            .is_some_and(|input| input.iter().any(|value| value.as_str() == Some("image")));
        windows.insert(key.clone(), model.get("limit").and_then(|limit| limit.get("context")).and_then(Value::as_u64).unwrap_or(0));
        out.push(json!({"key": key, "provider": provider, "id": id, "name": name,
            "levels": levels, "reasoning": !levels.is_empty(), "vision": vision }));
    }
    (out, windows)
}

/// A session's model and primary role, for the config an open chat reads.

pub fn config_of(session: &Value, raw_models: &Value, raw_agents: &Value, default_model: &Value) -> Value {
    let model = session.get("model").unwrap_or(default_model);
    let key = model_key(model);
    let (models, _) = models(raw_models);
    let levels = key.as_ref().and_then(|key| models.iter().find(|model| model.get("key").and_then(Value::as_str) == Some(key)))
        .and_then(|model| model.get("levels").cloned()).unwrap_or_else(|| json!([]));
    let primary = primary_agents(raw_agents);
    let agent = session.get("agent").and_then(Value::as_str);
    json!({"model": key, "thinkingLevel": level_of(model), "models": models,
        "thinkingLevels": levels, "agent": agent, "agents": primary})
}

/// Compare structural floats, not bare integer coercion (step costs are fractional).
fn number(value: Option<&Value>) -> f64 { value.and_then(Value::as_f64).unwrap_or(0.0) }

/// A completed message's measured tokens, independent of the live step fold.
pub fn step_usage(data: &Value) -> crate::types::StepUsage {
    let tokens = data.get("tokens").unwrap_or(&Value::Null);
    crate::types::StepUsage {
        input: number(tokens.get("input")) as u64,
        output: number(tokens.get("output")) as u64 + number(tokens.get("reasoning")) as u64,
        cache_read: number(tokens.get("cache").and_then(|cache| cache.get("read"))) as u64,
        cache_write: number(tokens.get("cache").and_then(|cache| cache.get("write"))) as u64,
        cost: data.get("cost").and_then(Value::as_f64),
    }
}
/// One settled model call, as the aggregate report reads it.
pub fn usage_of(messages: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for message in messages {
        if message.get("type").and_then(Value::as_str) != Some("assistant") { continue; }
        let Some(tokens) = message.get("tokens") else { continue };
        let model = model_key(message.get("model").unwrap_or(&Value::Null));
        let at = message.get("time").map(|time| number(time.get("completed")).max(number(time.get("created")))).unwrap_or(0.0);
        out.push(json!({
            "at": at as i64, "model": model,
            "input": number(tokens.get("input")) as u64,
            "cachedInput": number(tokens.get("cache").and_then(|cache| cache.get("read"))) as u64,
            "cacheWrite": number(tokens.get("cache").and_then(|cache| cache.get("write"))) as u64,
            "output": number(tokens.get("output")) as u64 + number(tokens.get("reasoning")) as u64,
            "cost": message.get("cost").filter(|cost| cost.is_number()).cloned().unwrap_or(Value::Null),
        }));
    }
    out
}

/// Completed steps' newest usage: the sparkline records one new sample per step.
pub fn usage_event(data: &Value) -> crate::types::StepUsage {
    let tokens = data.get("tokens").unwrap_or(&Value::Null);
    crate::types::StepUsage {
        input: number(tokens.get("input")) as u64,
        output: number(tokens.get("output")) as u64 + number(tokens.get("reasoning")) as u64,
        cache_read: number(tokens.get("cache").and_then(|cache| cache.get("read"))) as u64,
        cache_write: number(tokens.get("cache").and_then(|cache| cache.get("write"))) as u64,
        cost: data.get("cost").and_then(Value::as_f64),
    }
}

/// A model reference as OpenCode accepts it on `/model` or creation.
pub fn reference_of(key: &str, level: Option<&str>) -> Option<Value> {
    let (provider, id) = key.split_once('/')?;
    if provider.is_empty() || id.is_empty() { return None; }
    Some(match level.filter(|level| !level.is_empty()) {
        Some(level) => json!({"providerID": provider, "id": id, "variant": level}),
        None => json!({"providerID": provider, "id": id}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_keeps_roles_and_hides_workers_and_provider_settings() {
        let raw = json!([{"providerID": "opencode", "id": "fast-free", "name": "Fast Free", "capabilities": {"input": ["text", "image"]}, "variants": [{"id": "low"},{"id":"high"},{"id":"none"}], "limit": {"context": 100000}, "settings": {"apiKey": "secret"}}]);
        let (models, _) = models(&raw);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0]["levels"], json!(["low", "high"]));
        assert_eq!(models[0]["vision"], true);
        assert_eq!(models[0]["reasoning"], true);
        assert!(models[0].get("settings").is_none());
        let agents = primary_agents(&json!([
            {"id":"orchestrator", "name":"orchestrator", "mode":"primary"},
            {"id":"explorer", "mode":"subagent"}, {"id":"title", "mode":"primary", "hidden":true}
        ]));
        assert_eq!(agents[0]["id"], json!("orchestrator"));
    }
    #[test]
    fn a_stored_step_keeps_fractional_cost_and_cache() {
        let rows = usage_of(&[json!({"type":"assistant", "time":{"completed":2}, "model":{"providerID":"opencode","id":"fast"}, "tokens":{"input":12,"output":3,"reasoning":1,"cache":{"read":4,"write":5}}, "cost":0.002})]);
        assert_eq!(rows[0]["cost"], json!(0.002));
        assert_eq!(rows[0]["output"], json!(4));
        assert_eq!(rows[0]["cachedInput"], json!(4));
        assert!(rows[0]["model"].as_str().unwrap().starts_with("opencode/"));
    }
    #[test]
    fn default_kind_only_filters_default_variants() {
        assert_eq!(level_of(&json!({"variant":"default"})), None);
        assert_eq!(level_of(&json!({"variant":"low"})), Some("low".to_string()));
        assert_eq!(reference_of("opencode/fast-free", Some("low")), Some(json!({"providerID":"opencode","id":"fast-free","variant":"low"})));
        assert_eq!(reference_of("opencode/fast-free", None), Some(json!({"providerID":"opencode","id":"fast-free"})));
    }
}
