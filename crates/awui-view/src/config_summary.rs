//! The composer's one line of settings on a phone (model · role · effort · permission), and the fuller summary
//! elsewhere (`src/web/config-summary.ts`, ported). Only capabilities that declare a picker contribute a setting;
//! the names and order stay the web's, including the harness default for an unset primary role.

use awui_client::{ChatConfig, HarnessCapabilities};
use serde::{Deserialize, Serialize};

/// The chat fields a config summary reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryChat {
    pub harness_id: String,
    pub capabilities: HarnessCapabilities,
    pub config: ChatConfig,
}

/// A harness's id and its display name in the config summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryHarness {
    pub id: String,
    pub display_name: String,
}

/// A thinking level as a person reads it: "xhigh" → "Extra high", "max" → "Max" (`levelTitle`).
pub fn level_title(level: &str) -> String {
    if level == "xhigh" {
        return "Extra high".into();
    }
    let mut chars = level.chars();
    chars.next().map(|first| first.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

fn model_part(chat: &SummaryChat) -> String {
    let config = &chat.config;
    match config.models.iter().find(|model| Some(&model.key) == config.model.as_ref()) {
        Some(model) => model.provider_name.as_ref().map_or_else(|| model.name.clone(), |provider| format!("{provider} · {}", model.name)),
        None => config.model.clone().unwrap_or_else(|| "No model".into()),
    }
}

fn agent_part(chat: &SummaryChat) -> String {
    let config = &chat.config;
    match config.agent.as_deref() {
        Some(id) => config.agents.iter().find(|agent| agent.id == id).map_or_else(|| id.to_string(), |agent| agent.label.clone()),
        None => "Harness default".into(),
    }
}

/// Model, primary role and effort in native order. "Harness default" marks an unset role, distinct from a selected
/// role or a delegated worker. The header already names the harness, so the phone needn't repeat it (`modelSummary`).
pub fn model_summary(chat: &SummaryChat) -> String {
    let mut parts = Vec::new();
    if chat.capabilities.supports_model_selection {
        parts.push(model_part(chat));
    }
    if chat.capabilities.supports_agent_selection {
        parts.push(agent_part(chat));
    }
    if chat.capabilities.supports_thinking_level {
        parts.push(level_title(chat.config.thinking_level.as_deref().unwrap_or("default")));
    }
    parts.join(" · ")
}

/// The harness, model, role, effort, and permission mode as the wider composer shows them (`configSummary`).
pub fn config_summary(chat: &SummaryChat, harnesses: &[SummaryHarness]) -> String {
    let mut parts = vec![harnesses.iter().find(|harness| harness.id == chat.harness_id).map_or_else(|| chat.harness_id.clone(), |harness| harness.display_name.clone())];
    if chat.capabilities.supports_model_selection {
        parts.push(model_part(chat));
    }
    if chat.capabilities.supports_agent_selection {
        parts.push(agent_part(chat));
    }
    if chat.capabilities.supports_thinking_level {
        if let Some(level) = &chat.config.thinking_level {
            parts.push(level_title(level));
        }
    }
    if chat.capabilities.supports_permission_mode {
        if let Some(id) = chat.config.permission_mode.as_deref() {
            parts.push(chat.config.permission_modes.iter().find(|mode| mode.id == id).map_or_else(|| id.to_string(), |mode| mode.label.clone()));
        }
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn chat(value: Value) -> SummaryChat { serde_json::from_value(value).unwrap() }
    fn harnesses() -> Vec<SummaryHarness> { vec![SummaryHarness { id: "fake".into(), display_name: "Pi".into() }] }
    fn config(over: Value) -> ChatConfig {
        let mut value = json!({ "model": "fake/echo", "models": [{ "key": "fake/echo", "provider": "fake", "id": "echo", "name": "Fake Echo", "reasoning": true }, { "key": "zeta/glm", "provider": "zeta", "id": "glm", "name": "GLM-5.3-Flash", "reasoning": false }], "thinkingLevel": "high", "permissionMode": null, "permissionModes": [{ "id": "default", "label": "Ask first", "description": "Asks before edits" }] });
        value.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }
    fn setup(capabilities: Value, config: Value) -> SummaryChat { chat(json!({ "harnessId": "fake", "capabilities": capabilities, "config": config })) }
    fn base_setup(capabilities: Value, config: ChatConfig) -> SummaryChat { setup(capabilities, serde_json::to_value(config).unwrap()) }
    fn caps(model: bool, thinking: bool, permission: bool, agent: bool) -> Value {
        json!({ "supportsModelSelection": model, "supportsThinkingLevel": thinking, "supportsPermissionMode": permission, "supportsAgentSelection": agent })
    }

    #[test]
    fn titles_thinking_levels() {
        for (level, title) in [("xhigh", "Extra high"), ("max", "Max"), ("minimal", "Minimal"), ("", "")] {
            assert_eq!(level_title(level), title);
        }
    }

    #[test]
    fn names_the_harness_model_and_effort() {
        let chat = base_setup(caps(true, true, false, false), config(json!({})));
        assert_eq!(config_summary(&chat, &harnesses()), "Pi · Fake Echo · High");
    }

    #[test]
    fn names_a_virtual_provider_with_its_preset() {
        let models = json!([{ "key": "moa/default", "provider": "moa", "providerName": "Mixture of Agents", "id": "default", "name": "default" }]);
        let chat = base_setup(caps(true, true, false, false), config(json!({ "model": "moa/default", "models": models })));
        assert_eq!(config_summary(&chat, &harnesses()), "Pi · Mixture of Agents · default · High");
    }

    #[test]
    fn adds_the_permission_mode_only_when_the_harness_has_one() {
        for (permission, expected) in [(true, "Pi · Fake Echo · High · Ask first"), (false, "Pi · Fake Echo · High")] {
            let chat = base_setup(caps(true, true, permission, false), config(json!({ "permissionMode": "default" })));
            assert_eq!(config_summary(&chat, &harnesses()), expected);
        }
    }

    #[test]
    fn leaves_out_what_the_harness_has_no_picker_for() {
        let chat = base_setup(caps(false, false, false, false), config(json!({})));
        assert_eq!(config_summary(&chat, &harnesses()), "Pi");
    }

    #[test]
    fn falls_back_to_raw_ids_when_the_lists_do_not_know_them() {
        let chat = chat(json!({ "harnessId": "claude", "capabilities": caps(true, false, false, false), "config": config(json!({ "model": "unknown/key", "thinkingLevel": null })) }));
        assert_eq!(config_summary(&chat, &harnesses()), "claude · unknown/key");
    }

    #[test]
    fn names_a_chosen_primary_agent_not_an_inferred_default() {
        let agents = json!([{ "id": "orchestrator", "label": "orchestrator", "description": "Plugin role" }]);
        let chat = base_setup(caps(true, true, false, true), config(json!({ "agent": "orchestrator", "agents": agents.clone() })));
        assert_eq!(config_summary(&chat, &harnesses()), "Pi · Fake Echo · orchestrator · High");
        assert_eq!(model_summary(&chat), "Fake Echo · orchestrator · High");
        let unset = base_setup(caps(true, true, false, true), config(json!({ "agent": null, "agents": [{ "id": "build", "label": "Build", "description": "Default role" }] })));
        assert_eq!(config_summary(&unset, &harnesses()), "Pi · Fake Echo · Harness default · High");
    }

    #[test]
    fn preserves_agent_order_and_an_unset_effort_default() {
        let base = base_setup(caps(true, true, false, true), config(json!({ "agent": null, "agents": [{ "id": "build", "label": "Build", "description": "The default agent" }], "thinkingLevel": null })));
        assert_eq!(model_summary(&base), "Fake Echo · Harness default · Default");
        let plan = base_setup(caps(true, true, false, true), config(json!({ "agent": "plan", "agents": [{ "id": "plan", "label": "Plan", "description": "Read-only planning" }] })));
        assert_eq!(model_summary(&plan), "Fake Echo · Plan · High");
    }

    #[test]
    fn the_phone_summary_omits_harness_and_permission_mode() {
        let chat = base_setup(caps(true, true, true, false), config(json!({ "permissionMode": "default" })));
        assert_eq!(model_summary(&chat), "Fake Echo · High");
    }

    #[test]
    fn leaves_the_level_out_where_the_harness_has_none() {
        let chat = base_setup(caps(true, false, false, false), config(json!({})));
        assert_eq!(model_summary(&chat), "Fake Echo");
    }

    #[test]
    fn says_when_the_harness_reports_no_model() {
        for thinking in [true, false] {
            let chat = base_setup(caps(true, thinking, false, false), config(json!({ "model": null })));
            assert_eq!(model_summary(&chat), if thinking { "No model · High" } else { "No model" });
        }
    }
}
