//! The composer's model and thinking chips' words (`src/web/model-label.ts`). A chat's listed model wins; otherwise
//! the harness's default model and its own default level apply. An unlisted or absent model says the fallback instead.
//! Only a reasoning model gets a reasoning word; a different pick never inherits the default model's level.

use awui_client::ModelInfo;
use crate::strings::trim_js;
use serde::{Deserialize, Serialize};

/// What a start screen or chat config knows about its catalogue and harness defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChipInput {
    #[serde(default)] pub models: Vec<ModelInfo>,
    #[serde(default)] pub thinking_levels: Vec<String>,
    #[serde(default)] pub default_model: Option<DefaultModel>,
    /// The picked model, by key or id.
    #[serde(default)] pub model: Option<String>,
    /// Empty, null, or whitespace means no picked level.
    #[serde(default)] pub thinking_level: Option<String>,
    /// The model chip's fallback when the catalogue supplies no model.
    #[serde(default)] pub fallback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultModel { pub model: String, pub thinking_level: Option<String> }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChipWords {
    pub model: Option<ModelInfo>,
    pub name: String,
    pub level: Option<String>,
    pub label: String,
}

/// A thinking level as a person reads it: "xhigh" → "Extra high", otherwise initial uppercase.
pub fn level_title(level: &str) -> String {
    if level == "xhigh" { return "Extra high".into(); }
    let first = level.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    format!("{first}{}", level.chars().skip(1).collect::<String>())
}

fn entry_of<'a>(models: &'a [ModelInfo], pick: Option<&str>) -> Option<&'a ModelInfo> {
    pick.filter(|pick| !pick.is_empty()).and_then(|pick| models.iter().find(|model| model.key == pick || model.id == pick))
}

/// The model and thinking chips' labels from the values actually present in the catalogue.
pub fn chip_words(input: &ChipInput) -> ChipWords {
    let picked = entry_of(&input.models, input.model.as_deref());
    let fallback_model = entry_of(&input.models, input.default_model.as_ref().map(|default| default.model.as_str()));
    let model = picked.or(fallback_model);
    let name = model.map_or_else(|| input.fallback.clone().unwrap_or_else(|| "Default model".into()), |model| model.provider_name.as_deref().map_or_else(|| model.name.clone(), |provider| format!("{provider} · {}", model.name)));
    let is_default = picked.is_none() && model.is_some() && input.default_model.as_ref().is_some_and(|default| model.is_some_and(|model| model.key == default.model));
    let explicit = input.thinking_level.as_deref().map(trim_js).filter(|level| !level.is_empty()).map(str::to_string);
    let level = explicit.or_else(|| if is_default && model.is_some_and(|model| model.reasoning == Some(true)) { input.default_model.as_ref().and_then(|default| default.thinking_level.clone()) } else { None });
    let label = level.as_deref().filter(|_| model.is_some_and(|model| model.reasoning == Some(true))).map_or_else(|| name.clone(), |level| format!("{name} · {}", level_title(level)));
    ChipWords { model: model.cloned(), name, level, label }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(key: &str, name: &str, reasoning: bool) -> ModelInfo {
        let (provider, id) = key.split_once('/').unwrap();
        ModelInfo { key: key.into(), provider: provider.into(), id: id.into(), name: name.into(), provider_name: None, reasoning: Some(reasoning), vision: None, levels: vec![], favorite: None, custom: None }
    }
    #[test]
    fn names_the_default_and_only_its_own_reasoning_level() {
        let models = vec![m("deepseek/flash", "DeepSeek V4.1 Flash", true), m("deepseek/pro", "DeepSeek V4.1 Pro", false), m("acme/reason", "Reason", true)];
        let words = chip_words(&ChipInput { models: models.clone(), thinking_levels: vec!["max".into()], default_model: Some(DefaultModel { model: "deepseek/flash".into(), thinking_level: Some("max".into()) }), ..ChipInput::default() });
        assert_eq!((words.name.as_str(), words.level.as_deref(), words.label.as_str()), ("DeepSeek V4.1 Flash", Some("max"), "DeepSeek V4.1 Flash · Max"));
        let picked = chip_words(&ChipInput { model: Some("deepseek/pro".into()), models: models.clone(), default_model: Some(DefaultModel { model: "deepseek/flash".into(), thinking_level: Some("max".into()) }), ..ChipInput::default() });
        assert_eq!(picked.level, None);
        assert_eq!(picked.label, "DeepSeek V4.1 Pro");
        let reason = chip_words(&ChipInput { model: Some("reason".into()), thinking_level: Some("high".into()), models, ..ChipInput::default() });
        assert_eq!(reason.label, "Reason · High");
    }
    #[test]
    fn names_a_virtual_provider_or_fallback_without_inventing_a_level() {
        let mut moa = m("moa/default", "default", true);
        moa.provider_name = Some("Mixture of Agents".into());
        let words = chip_words(&ChipInput { models: vec![moa], default_model: Some(DefaultModel { model: "moa/default".into(), thinking_level: None }), ..ChipInput::default() });
        assert_eq!(words.name, "Mixture of Agents · default");
        assert_eq!(words.level, None);
        let none = chip_words(&ChipInput { default_model: None, ..ChipInput::default() });
        assert_eq!((none.name.as_str(), none.level, none.label.as_str()), ("Default model", None, "Default model"));
        assert_eq!(chip_words(&ChipInput { fallback: Some("No model".into()), ..ChipInput::default() }).name, "No model");
    }
    #[test]
    fn an_unknown_pick_falls_back_to_the_harness_default() {
        let models = vec![m("deepseek/flash", "Flash", true)];
        assert_eq!(chip_words(&ChipInput { model: Some("gone".into()), models: models.clone(), default_model: Some(DefaultModel { model: "deepseek/flash".into(), thinking_level: Some("max".into()) }), ..ChipInput::default() }).name, "Flash");
        assert_eq!(chip_words(&ChipInput { default_model: Some(DefaultModel { model: "deepseek/flash".into(), thinking_level: Some("max".into()) }), models: vec![m("deepseek/other", "Other", true)], ..ChipInput::default() }).level, None);
    }
}
