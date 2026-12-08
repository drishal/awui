//! Command palette search, ranking, and key recognition, ported from `src/web/palette.ts`.
//! Normalization is the shared `model_search` port. React nodes, run/preview callbacks,
//! icons, and navigator-derived platform detection stay in the host; only serializable
//! matching fields enter the ranker.

use crate::{model_search::normalize, shortcuts::is_mod_key};
use serde::{Deserialize, Serialize};

/// Fields that determine matching and stable ordering. Presentation callbacks supply the other fields.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteItem {
    pub id: String,
    pub section: String,
    pub label: String,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub keywords: Option<String>,
    #[serde(default, rename = "searchOnly")]
    pub search_only: Option<bool>,
}

fn compact(value: &str) -> String { normalize(value).replace(' ', "") }

/// Zero is the best rank; None means no match.
fn rank(item: &PaletteItem, query: &str, compact_query: &str) -> Option<usize> {
    let label = normalize(&item.label);
    if label.starts_with(query) || compact(&item.label).starts_with(compact_query) { return Some(0); }
    if label.split(' ').any(|word| word.starts_with(query)) { return Some(1); }
    if label.contains(query) || compact(&item.label).contains(compact_query) { return Some(2); }
    let rest = normalize(&format!("{} {}", item.hint.as_deref().unwrap_or(""), item.keywords.as_deref().unwrap_or("")));
    if rest.contains(query) { return Some(3); }
    let hay = format!("{} {} {}", normalize(&item.section), label, rest);
    if query.split(' ').all(|word| hay.contains(word)) { return Some(4); }
    None
}

/// Best matches first, preserving input order within a rank. With no query,
/// list every item not marked search-only. `limit` defaults in the UI to 60.
pub fn rank_items(items: &[PaletteItem], query: &str, limit: usize) -> Vec<PaletteItem> {
    let normalized = normalize(query);
    if normalized.is_empty() { return items.iter().filter(|item| item.search_only != Some(true)).take(limit).cloned().collect(); }
    let compact_query = compact(query);
    let mut ranked = items.iter().enumerate().filter_map(|(index, item)| rank(item, &normalized, &compact_query).map(|rank| (rank, index, item))).collect::<Vec<_>>();
    ranked.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    ranked.into_iter().take(limit).map(|(_, _, item)| item.clone()).collect()
}

/// Mod+K: Ctrl or, on a Mac, Meta. Alt and Shift exclude it.
pub fn is_palette_key(key: &str, ctrl_key: bool, meta_key: bool, alt_key: bool, shift_key: bool, mac: bool) -> bool {
    is_mod_key(ctrl_key, meta_key, mac) && !alt_key && !shift_key && key.to_lowercase() == "k"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, section: &str, label: &str, search_only: bool) -> PaletteItem {
        PaletteItem { id: id.into(), section: section.into(), label: label.into(), search_only: Some(search_only), ..Default::default() }
    }
    fn items() -> Vec<PaletteItem> {
        vec![
            item("new", "Actions", "New chat", false), item("compact", "Actions", "Compact context", false),
            PaletteItem { hint: Some("dotfiles".into()), keywords: Some("omp".into()), ..item("s1", "Sessions", "Fix the waybar", false) },
            PaletteItem { hint: Some("notes".into()), ..item("s2", "Sessions", "Old idea", true) },
            PaletteItem { hint: Some("anthropic".into()), keywords: Some("anthropic/opus-5-5".into()), ..item("m1", "Model", "Claude Opus 5.5", true) },
            item("t1", "Theme", "Theme: Dark", true),
        ]
    }
    fn ids(query: &str) -> Vec<String> { rank_items(&items(), query, 60).into_iter().map(|item| item.id).collect() }

    #[test]
    fn lists_common_actions_before_a_query_and_ranks_matches() {
        assert_eq!(ids(""), ["new", "compact", "s1"]);
        assert_eq!(ids("c"), ["compact", "m1", "new"]);
        assert_eq!(ids("chat"), ["new"]);
        assert_eq!(ids("dotfiles"), ["s1"]);
        assert_eq!(ids("opus55"), ["m1"]);
        assert_eq!(ids("model anthropic"), ["m1"]);
        assert_eq!(ids("theme dark"), ["t1"]);
        assert_eq!(ids("old"), ["s2"]);
        assert_eq!(ids("zzz"), Vec::<String>::new());
    }

    #[test]
    fn the_palette_chord_depends_on_platform_and_excludes_more_modifiers() {
        assert!(is_palette_key("k", true, false, false, false, false));
        assert!(is_palette_key("K", false, true, false, false, true));
        assert!(!is_palette_key("k", false, true, false, false, false));
        assert!(!is_palette_key("k", true, false, true, false, false));
        assert!(!is_palette_key("k", true, false, false, true, true));
    }
}
