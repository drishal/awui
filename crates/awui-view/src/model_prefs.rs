//! `src/shared/model-prefs.ts`: favorites, hidden models, and custom models laid over a harness's own list. Menus
//! apply these rules without changing the harness's catalog; a listed custom model is marked, never duplicated.

use awui_client::ModelInfo;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const MAX_FAVORITE_MODELS: usize = 32;
pub const MAX_HIDDEN_MODELS: usize = 500;
pub const MAX_CUSTOM_MODELS: usize = 64;

/// A model the person added by `provider/id`, including ids that themselves contain slashes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomModel {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPrefs {
    pub favorites: Vec<String>,
    pub hidden: Vec<String>,
    pub custom: Vec<CustomModel>,
}

pub fn no_model_prefs() -> ModelPrefs { ModelPrefs::default() }

/// `provider/id` with no whitespace, and a three-to-256 UTF-16-code-unit key as JavaScript measures it.
pub fn is_model_key(key: &str) -> bool {
    let length = key.encode_utf16().count();
    if !(3..=256).contains(&length) { return false; }
    let Some((provider, id)) = key.split_once('/') else { return false; };
    !provider.is_empty() && !id.is_empty() && provider.chars().all(|c| !c.is_whitespace() && c != '/') && id.chars().all(|c| !c.is_whitespace())
}

pub fn custom_model_info(model: &CustomModel) -> ModelInfo {
    let (provider, id) = model.key.split_once('/').map_or((model.key.as_str(), model.key.as_str()), |(p, id)| (p, id));
    ModelInfo {
        key: model.key.clone(), provider: provider.into(), id: id.into(), name: model.name.clone().unwrap_or_else(|| id.into()),
        provider_name: None, reasoning: None, vision: None, levels: vec![], favorite: None, custom: Some(true),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelPrefLists {
    pub shown: Vec<ModelInfo>,
    pub hidden: Vec<ModelInfo>,
}

/// Favorites are first in saved order; a hidden current/default model remains selectable. Nothing is duplicated
/// when the harness lists a person's custom key itself. All the harness's own details survive the markers.
pub fn apply_model_prefs(models: &[ModelInfo], prefs: Option<&ModelPrefs>, keep: &[Option<String>]) -> ModelPrefLists {
    let Some(prefs) = prefs else { return ModelPrefLists { shown: models.to_vec(), hidden: vec![] }; };
    if prefs.favorites.is_empty() && prefs.hidden.is_empty() && prefs.custom.is_empty() { return ModelPrefLists { shown: models.to_vec(), hidden: vec![] }; }
    let listed: HashSet<&str> = models.iter().map(|model| model.key.as_str()).collect();
    let custom: HashSet<&str> = prefs.custom.iter().map(|model| model.key.as_str()).collect();
    let rank: HashMap<&str, usize> = prefs.favorites.iter().enumerate().map(|(i, key)| (key.as_str(), i)).collect();
    let hidden: HashSet<&str> = prefs.hidden.iter().map(String::as_str).collect();
    let kept: HashSet<&str> = keep.iter().flatten().map(String::as_str).collect();
    let mut all: Vec<ModelInfo> = models.to_vec();
    all.extend(prefs.custom.iter().filter(|model| !listed.contains(model.key.as_str())).map(custom_model_info));
    let marked: Vec<ModelInfo> = all.into_iter().map(|mut model| {
        if rank.contains_key(model.key.as_str()) { model.favorite = Some(true); }
        if custom.contains(model.key.as_str()) { model.custom = Some(true); }
        model
    }).collect();
    let mut favorites: Vec<ModelInfo> = marked.iter().filter(|model| model.favorite == Some(true)).cloned().collect();
    favorites.sort_by_key(|model| rank.get(model.key.as_str()).copied().unwrap_or(0));
    let ordered: Vec<ModelInfo> = favorites.into_iter().chain(marked.into_iter().filter(|model| model.favorite != Some(true))).collect();
    ModelPrefLists {
        shown: ordered.iter().filter(|model| !hidden.contains(model.key.as_str()) || kept.contains(model.key.as_str())).cloned().collect(),
        hidden: ordered.into_iter().filter(|model| hidden.contains(model.key.as_str()) && !kept.contains(model.key.as_str())).collect(),
    }
}

/// JavaScript's Set is insertion ordered: bounds keep the first distinct keys, not the latest occurrence.
fn unique(values: &[String], limit: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    values.iter().filter(|key| seen.insert((*key).clone())).take(limit).cloned().collect()
}

fn bounded(prefs: ModelPrefs) -> ModelPrefs {
    let mut seen = HashSet::new();
    ModelPrefs {
        favorites: unique(&prefs.favorites, MAX_FAVORITE_MODELS),
        hidden: unique(&prefs.hidden, MAX_HIDDEN_MODELS),
        custom: prefs.custom.into_iter().filter(|model| seen.insert(model.key.clone())).take(MAX_CUSTOM_MODELS).collect(),
    }
}

pub fn toggle_favorite_model(prefs: &ModelPrefs, key: &str) -> ModelPrefs {
    let on = prefs.favorites.iter().any(|favorite| favorite == key);
    bounded(ModelPrefs {
        favorites: if on { prefs.favorites.iter().filter(|favorite| *favorite != key).cloned().collect() } else { std::iter::once(key.to_string()).chain(prefs.favorites.iter().cloned()).collect() },
        hidden: if on { prefs.hidden.clone() } else { prefs.hidden.iter().filter(|hidden| *hidden != key).cloned().collect() },
        custom: prefs.custom.clone(),
    })
}

pub fn toggle_hidden_model(prefs: &ModelPrefs, key: &str) -> ModelPrefs {
    let on = prefs.hidden.iter().any(|hidden| hidden == key);
    bounded(ModelPrefs {
        hidden: if on { prefs.hidden.iter().filter(|hidden| *hidden != key).cloned().collect() } else { prefs.hidden.iter().cloned().chain(std::iter::once(key.to_string())).collect() },
        favorites: if on { prefs.favorites.clone() } else { prefs.favorites.iter().filter(|favorite| *favorite != key).cloned().collect() },
        custom: prefs.custom.clone(),
    })
}

pub fn add_custom_model(prefs: &ModelPrefs, model: &CustomModel) -> ModelPrefs {
    bounded(ModelPrefs {
        favorites: prefs.favorites.clone(),
        hidden: prefs.hidden.iter().filter(|hidden| *hidden != &model.key).cloned().collect(),
        custom: prefs.custom.iter().filter(|custom| custom.key != model.key).cloned().chain(std::iter::once(model.clone())).collect(),
    })
}

pub fn remove_custom_model(prefs: &ModelPrefs, key: &str) -> ModelPrefs {
    bounded(ModelPrefs {
        favorites: prefs.favorites.iter().filter(|favorite| *favorite != key).cloned().collect(),
        hidden: prefs.hidden.iter().filter(|hidden| *hidden != key).cloned().collect(),
        custom: prefs.custom.iter().filter(|custom| custom.key != key).cloned().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(key: &str) -> ModelInfo {
        let (provider, id) = key.split_once('/').unwrap_or((key, key));
        ModelInfo { key: key.into(), provider: provider.into(), id: id.into(), name: id.into(), provider_name: None, reasoning: None, vision: None, levels: vec![], favorite: None, custom: None }
    }
    fn listed() -> Vec<ModelInfo> { ["a/one", "a/two", "b/three", "b/four"].iter().map(|key| model(key)).collect() }
    fn keys(list: &[ModelInfo]) -> Vec<&str> { list.iter().map(|model| model.key.as_str()).collect() }
    fn prefs(favorites: &[&str], hidden: &[&str], custom: &[&str]) -> ModelPrefs {
        ModelPrefs { favorites: favorites.iter().map(|s| (*s).into()).collect(), hidden: hidden.iter().map(|s| (*s).into()).collect(), custom: custom.iter().map(|key| CustomModel { key: (*key).into(), name: None }).collect() }
    }

    #[test]
    fn leaves_an_unconfigured_list_alone() {
        let list = listed();
        assert_eq!(apply_model_prefs(&list, None, &[]), ModelPrefLists { shown: list.clone(), hidden: vec![] });
        assert_eq!(apply_model_prefs(&list, Some(&no_model_prefs()), &[]).shown, list);
    }

    #[test]
    fn orders_favorites_separates_hidden_and_marks_listed_custom_models() {
        let mut p = prefs(&["b/three", "a/two"], &["a/one", "b/four"], &["c/five", "a/two"]);
        p.custom[0].name = Some("Five".into());
        let result = apply_model_prefs(&listed(), Some(&p), &[]);
        assert_eq!(keys(&result.shown), vec!["b/three", "a/two", "c/five"]);
        assert_eq!(result.shown.iter().filter(|model| model.favorite == Some(true)).map(|model| model.key.as_str()).collect::<Vec<_>>(), vec!["b/three", "a/two"]);
        assert_eq!(result.shown.iter().find(|model| model.key == "c/five").unwrap(), &ModelInfo { name: "Five".into(), ..custom_model_info(&CustomModel { key: "c/five".into(), name: None }) });
        assert_eq!(result.shown.iter().filter(|model| model.key == "a/two").count(), 1);
        assert_eq!(keys(&result.hidden), vec!["a/one", "b/four"]);
    }

    #[test]
    fn keeps_the_selected_and_default_models_when_hidden() {
        let result = apply_model_prefs(&listed(), Some(&prefs(&[], &["a/one", "b/four"], &[])), &[Some("a/one".into()), None]);
        assert_eq!(keys(&result.shown), vec!["a/one", "a/two", "b/three"]);
        assert_eq!(keys(&result.hidden), vec!["b/four"]);
    }

    #[test]
    fn toggling_favorite_and_hidden_remove_the_opposite_mark() {
        let fav = toggle_favorite_model(&prefs(&["a/one"], &["b/three"], &[]), "b/three");
        assert_eq!(fav, prefs(&["b/three", "a/one"], &[], &[]));
        assert_eq!(toggle_favorite_model(&fav, "b/three").favorites, vec!["a/one"]);
        let hid = toggle_hidden_model(&fav, "a/one");
        assert_eq!(hid, prefs(&["b/three"], &["a/one"], &[]));
        assert!(toggle_hidden_model(&hid, "a/one").hidden.is_empty());
    }

    #[test]
    fn adds_custom_once_and_removes_every_mark() {
        let added = add_custom_model(&add_custom_model(&no_model_prefs(), &CustomModel { key: "c/five".into(), name: None }), &CustomModel { key: "c/five".into(), name: Some("Five".into()) });
        assert_eq!(added.custom, vec![CustomModel { key: "c/five".into(), name: Some("Five".into()) }]);
        assert_eq!(remove_custom_model(&toggle_favorite_model(&added, "c/five"), "c/five"), no_model_prefs());
        assert_eq!(custom_model_info(&CustomModel { key: "local/llama/3.3:70b".into(), name: None }).id, "llama/3.3:70b");
    }

    #[test]
    fn accepts_only_provider_slash_id_without_spaces() {
        assert!(!is_model_key("ab"));
        assert_eq!(["anthropic/claude-opus-5-5", "opus", "a /b", "/b", "a/"].map(is_model_key), [true, false, false, false, false]);
        assert!(!is_model_key(&"a".repeat(257)));
    }

    #[test]
    fn bounds_and_deduplicates_in_saved_order() {
        let many: Vec<String> = (0..40).map(|n| format!("p/{n}")).collect();
        let p = ModelPrefs { favorites: std::iter::once("p/0".into()).chain(many.iter().cloned()).collect(), ..prefs(&[], &[], &[]) };
        let result = toggle_hidden_model(&p, "p/0");
        assert_eq!(result.favorites.len(), MAX_FAVORITE_MODELS);
        assert_eq!(result.favorites.iter().filter(|key| *key == "p/0").count(), 0);
        assert_eq!(result.favorites[0], "p/1");
        assert_eq!(result.hidden, vec!["p/0"]);
    }
}
