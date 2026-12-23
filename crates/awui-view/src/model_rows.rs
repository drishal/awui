//! What a model picker's row, filter strip and foot say (`src/web/model-rows.ts`), drawn by Rune's picker as the web's.
//! A row leads with its family's mark: the name's first word, not the provider (one provider serves a dozen makers) and
//! not the id (whose prefix is often only the provider's own). Everything else is a fact the harness declared.

use awui_client::ModelInfo;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::model_label::level_title;
use crate::model_search::{group_models, normalize};

/// The theme's own colours a mark may take, as token names.
pub const MARK_HUES: [&str; 5] = ["info", "thinking", "orange", "link", "accent"];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelMark {
    /// The family's initial, for a family without a drawn mark.
    pub letter: String,
    pub hue: &'static str,
    /// A harness whose own mark is this family's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<&'static str>,
}

/// The first word of a model's name, lowercased: "GPT-5.5 Mini" and "GPT-6" are both `gpt`.
pub fn model_family(name: &str) -> String {
    name.chars().skip_while(|c| !c.is_alphabetic()).take_while(|c| c.is_alphabetic()).collect::<String>().to_lowercase()
}

/// A row's leading mark. An unknown family keeps one hue for good: it is worked out from its letters.
pub fn model_mark(name: &str) -> ModelMark {
    let family = model_family(name);
    let letter = (if family.is_empty() { name } else { &family }).chars().find(|c| c.is_alphanumeric()).unwrap_or('?').to_uppercase().collect();
    // The families whose maker's mark awui already ships for its harness, and the hue each reads in.
    let (art, hue) = match family.as_str() {
        "claude" => (Some("claude"), "orange"),
        "gpt" => (Some("codex"), "info"),
        "grok" => (Some("grok"), "thinking"),
        "deepseek" => (Some("dsh"), "link"),
        _ => (None, MARK_HUES[family.chars().map(|c| c as usize).sum::<usize>() % MARK_HUES.len()]),
    };
    ModelMark { letter, hue, art }
}

/// One choice of the filter strip: `all`, `favorites`, `recent`, or `provider:<id>`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelFilter {
    pub id: String,
    pub label: String,
    pub count: usize,
}

/// The filter strip: All, then the person's own lists, then each provider in the list's own order. Empty when there is
/// nothing to tell apart (one provider and no list of one's own), so a small catalogue has no strip.
pub fn model_filters(models: &[ModelInfo], favorites: usize, recent: usize, current: Option<&str>) -> Vec<ModelFilter> {
    let groups = group_models(models, "", current);
    if groups.len() < 2 && favorites == 0 && recent == 0 { return vec![]; }
    let mut out = vec![ModelFilter { id: "all".into(), label: "All".into(), count: models.len() }];
    if favorites > 0 { out.push(ModelFilter { id: "favorites".into(), label: "Favorites".into(), count: favorites }); }
    if recent > 0 { out.push(ModelFilter { id: "recent".into(), label: "Recent".into(), count: recent }); }
    out.extend(groups.into_iter().map(|g| ModelFilter {
        id: format!("provider:{}", g.provider),
        label: g.models.first().and_then(|m| m.provider_name.clone()).unwrap_or(g.provider),
        count: g.models.len(),
    }));
    out
}

/// The strongest level a model takes, in one short word for a narrow column; empty when it lists none.
pub fn level_word(model: &ModelInfo) -> String {
    match model.levels.last().map(String::as_str) {
        None | Some("") => String::new(),
        Some("xhigh") => "X-high".into(),
        Some(top) => level_title(top),
    }
}

/// What tells apart models of the same name within one list, by key: the provider when they come from different ones,
/// else the id. A name that is alone in its list needs nothing.
pub fn same_names(models: &[ModelInfo]) -> BTreeMap<String, String> {
    let mut by_name: HashMap<&str, Vec<&ModelInfo>> = HashMap::new();
    for model in models { by_name.entry(&model.name).or_default().push(model); }
    let mut out = BTreeMap::new();
    for twins in by_name.into_values().filter(|twins| twins.len() > 1) {
        let providers = twins.iter().map(|m| &m.provider).collect::<HashSet<_>>().len();
        for m in &twins {
            out.insert(m.key.clone(), if providers == twins.len() { m.provider_name.clone().unwrap_or_else(|| m.provider.clone()) } else { m.id.clone() });
        }
    }
    out
}

/// A part of a name, and whether the search matched it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NamePart {
    pub text: String,
    pub hit: bool,
}

/// Mark what the search found in a name, the way matching reads it: "gpt55" lights all of "GPT-5.5", "glm flash" both words.
pub fn name_parts(name: &str, query: &str) -> Vec<NamePart> {
    let query = normalize(query);
    let words: Vec<&str> = query.split(' ').filter(|w| !w.is_empty()).collect();
    let chars: Vec<char> = name.chars().collect();
    // The name's letters and digits only, each with its place in the name.
    let kept: Vec<(usize, char)> = chars.iter().enumerate().filter_map(|(i, c)| {
        let mut low = c.to_lowercase();
        let first = low.next()?;
        (low.next().is_none() && first.is_alphanumeric()).then_some((i, first))
    }).collect();
    let mut hit = vec![false; chars.len()];
    let mut light = |needle: &str| {
        let want: Vec<char> = needle.chars().collect();
        if want.is_empty() { return false; }
        let Some(run) = kept.windows(want.len()).find(|run| run.iter().map(|(_, c)| c).eq(want.iter())) else { return false };
        // Everything between the first and last letter, so a dash inside a match is not a hole in it.
        hit[run[0].0..=run[run.len() - 1].0].fill(true);
        true
    };
    if !light(&words.concat()) { for word in &words { light(word); } }
    let mut parts: Vec<NamePart> = vec![];
    for (c, hit) in chars.into_iter().zip(hit) {
        match parts.last_mut() {
            Some(last) if last.hit == hit => last.text.push(c),
            _ => parts.push(NamePart { text: c.to_string(), hit }),
        }
    }
    parts
}
