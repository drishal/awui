//! Model search for the picker (`src/web/model-search.ts`). Matching is punctuation- and space-insensitive across
//! provider, name, and id, so "gpt55" finds "GPT-5.5". Name prefixes rank first. Provider groups put the current
//! provider first, then match quality, then the same ASCII alphabetical ordering the fixture's en-US locale uses.

use awui_client::ModelInfo;
use crate::strings::trim_js;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Lowercase letters and numbers with every punctuation/space run folded to one ASCII space.
pub fn normalize(value: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in value.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if space && !out.is_empty() { out.push(' '); }
            out.push(c);
            space = false;
        } else { space = true; }
    }
    trim_js(&out).to_string()
}

fn compact(value: &str) -> String { normalize(value).replace(' ', "") }

/// Zero is the best match. `None` means the model does not match.
pub fn match_rank(query: &str, model: &ModelInfo) -> Option<usize> {
    let query = normalize(query);
    if query.is_empty() { return Some(0); }
    let compact_query = compact(&query);
    let name = normalize(&model.name);
    let fields: Vec<&str> = vec![&model.name, &model.id, &model.provider, model.provider_name.as_deref().unwrap_or(""), &model.key];
    if name.starts_with(&query) || compact(&model.name).starts_with(&compact_query) { return Some(0); }
    if name.split(' ').any(|word| word.starts_with(&query)) { return Some(1); }
    if name.contains(&query) || compact(&model.name).contains(&compact_query) { return Some(2); }
    if fields.iter().any(|field| normalize(field).contains(&query) || compact(field).contains(&compact_query)) { return Some(3); }
    let hay = fields.iter().map(|field| normalize(field)).collect::<Vec<_>>().join(" ");
    if query.split(' ').all(|word| hay.contains(word)) { return Some(4); }
    None
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelGroup { pub provider: String, pub models: Vec<ModelInfo> }

/// The compare list: favorites in saved order first, then the rest by name, filtered by `match_rank`.
pub fn compare_models(models: &[ModelInfo], query: &str, favorites: &[String]) -> Vec<ModelInfo> {
    let rank = favorites.iter().enumerate().map(|(i, key)| (key.as_str(), i)).collect::<HashMap<_, _>>();
    let mut matched = models.iter().filter(|model| match_rank(query, model).is_some()).cloned().collect::<Vec<_>>();
    matched.sort_by(|a, b| rank.get(a.key.as_str()).unwrap_or(&favorites.len()).cmp(rank.get(b.key.as_str()).unwrap_or(&favorites.len())).then_with(|| a.name.cmp(&b.name)));
    matched
}

/// Provider groups in query relevance order, with the current provider first for equally ranked groups.
pub fn group_models(models: &[ModelInfo], query: &str, current: Option<&str>) -> Vec<ModelGroup> {
    let mut ranked = BTreeMap::<String, Vec<(usize, ModelInfo)>>::new();
    for model in models {
        let Some(rank) = match_rank(query, model) else { continue };
        ranked.entry(model.provider.clone()).or_default().push((rank, model.clone()));
    }
    let current_provider = current.and_then(|key| models.iter().find(|model| model.key == key)).map(|model| model.provider.as_str());
    let mut groups = ranked.into_iter().map(|(provider, mut list)| {
        list.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
        (provider, list)
    }).collect::<Vec<_>>();
    let query_normalized = normalize(query);
    groups.sort_by(|a, b| {
        if !query_normalized.is_empty() {
            let d = a.1.iter().map(|entry| entry.0).min().unwrap_or(usize::MAX).cmp(&b.1.iter().map(|entry| entry.0).min().unwrap_or(usize::MAX));
            if d != std::cmp::Ordering::Equal { return d; }
        }
        if Some(a.0.as_str()) == current_provider { return std::cmp::Ordering::Less; }
        if Some(b.0.as_str()) == current_provider { return std::cmp::Ordering::Greater; }
        a.0.cmp(&b.0)
    });
    groups.into_iter().map(|(provider, list)| ModelGroup { provider, models: list.into_iter().map(|(_, model)| model).collect() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(provider: &str, id: &str, name: &str) -> ModelInfo { ModelInfo { key: format!("{provider}/{id}"), provider: provider.into(), id: id.into(), name: name.into(), provider_name: None, reasoning: None, vision: None, levels: vec![], favorite: None, custom: None } }
    fn models() -> Vec<ModelInfo> { vec![m("opencode-go", "gpt-5.5", "GPT-5.5"), m("opencode-go", "gpt-5.6-luna", "GPT-5.6-Luna"), m("opencode-go", "glm-5.3-flash", "GLM-5.3-Flash"), m("xai-oauth", "grok-4.7", "Grok 4.7"), m("local2", "GLM5", "GLM5"), m("opencode-go", "deepseek-v4.1-flash", "DeepSeek V4.1 Flash")] }
    #[test]
    fn ignores_punctuation_and_matches_words_fields_and_multiword_queries() {
        let models = models();
        assert_eq!(match_rank("gpt55", &models[0]), Some(0));
        assert_eq!(match_rank("glm 5.3", &models[2]), Some(0));
        assert_eq!(match_rank("nope", &models[0]), None);
        assert_eq!(match_rank("flash", &models[5]), Some(1));
        assert_eq!(match_rank("xai", &models[3]), Some(3));
        assert!(match_rank("deepseek flash", &models[5]).is_some());
        assert!(match_rank("local2 glm", &models[4]).is_some());
    }
    #[test]
    fn groups_by_provider_and_match_before_alphabetical_order() {
        let all = group_models(&models(), "", Some("xai-oauth/grok-4.7"));
        assert_eq!(all.iter().map(|group| group.provider.as_str()).collect::<Vec<_>>(), ["xai-oauth", "local2", "opencode-go"]);
        assert_eq!(all[2].models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["DeepSeek V4.1 Flash", "GLM-5.3-Flash", "GPT-5.5", "GPT-5.6-Luna"]);
        let glm = group_models(&models(), "glm", None);
        assert_eq!(glm.iter().flat_map(|group| group.models.iter().map(|m| m.key.as_str())).collect::<Vec<_>>(), ["local2/GLM5", "opencode-go/glm-5.3-flash"]);
        assert!(group_models(&models(), "zzz", None).is_empty());
        assert_eq!(compare_models(&models(), "", &["local2/GLM5".into()]).first().unwrap().key, "local2/GLM5");
    }
}
