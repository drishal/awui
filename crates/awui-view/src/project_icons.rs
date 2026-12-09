//! Project-icon overlay and migration selection from `src/web/project-icons.ts`.
//! A person's current-device pick wins over the server-provided icon; a saved null removes it so
//! the automatic icon returns. `serde_json::Map` preserves JavaScript object insertion order.
//! API calls, storage, migration sequencing, and React subscriptions remain native-host effects.

use crate::strings::trim_js;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Lay the saved-answer overlays over the server's icons (`publish` in the web module). The input
/// maps are not changed. A null overlay means removal, not an empty icon object.
pub fn merge_project_icons(from_server: &Map<String, Value>, saved: &Map<String, Value>) -> Map<String, Value> {
    let mut merged = from_server.clone();
    for (id, icon) in saved {
        if icon.is_null() { merged.remove(id); }
        else { merged.insert(id.clone(), icon.clone()); }
    }
    merged
}

/// One old per-browser text pick to send to the server before clearing the legacy storage entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyIconMigration {
    pub id: String,
    pub text: String,
}

/// Choose legacy text picks that need uploading (`migrateOldPicks`). Blank text loses; a pick the
/// server already holds wins, including an empty-but-present pick object, as in JavaScript.
pub fn legacy_icon_migrations(old: &Map<String, Value>, from_server: &Map<String, Value>) -> Vec<LegacyIconMigration> {
    old.iter().filter_map(|(id, value)| {
        let text = trim_js(value.as_str()?);
        if text.is_empty() || from_server.get(id).and_then(|icon| icon.get("pick")).is_some_and(|pick| !pick.is_null()) { return None; }
        Some(LegacyIconMigration { id: id.clone(), text: text.into() })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn icons() -> Map<String, Value> {
        let mut icons = Map::new();
        icons.insert("one".into(), json!({"kind":"nix", "pick":{"text":"N", "hue":1}}));
        icons.insert("two".into(), json!({"kind":"braces"}));
        icons
    }

    #[test]
    fn current_picks_replace_and_null_restores_automatic() {
        let mut saved = Map::new();
        saved.insert("one".into(), json!({"kind":"nix", "pick":{"text":"🦀", "hue":2}}));
        saved.insert("two".into(), Value::Null);
        saved.insert("three".into(), json!({"pick":{"glyph":"flask"}}));
        let merged = merge_project_icons(&icons(), &saved);
        assert_eq!(merged["one"]["pick"]["text"], "🦀");
        assert!(!merged.contains_key("two"));
        assert_eq!(merged["three"]["pick"]["glyph"], "flask");
        assert!(icons().contains_key("two"));
        assert!(saved.contains_key("two"));
    }

    #[test]
    fn legacy_migration_skips_blanks_and_existing_server_picks() {
        let mut old = Map::new();
        for (id, text) in [("one", "ignored"), ("two", "  Moved  "), ("three", "  "), ("four", "✨")] { old.insert(id.into(), json!(text)); }
        let moves = legacy_icon_migrations(&old, &icons());
        assert_eq!(moves, vec![LegacyIconMigration { id: "two".into(), text: "Moved".into() }, LegacyIconMigration { id: "four".into(), text: "✨".into() }]);
        let mut empty_pick = icons();
        empty_pick.insert("two".into(), json!({"pick":{}}));
        assert!(legacy_icon_migrations(&old, &empty_pick).iter().all(|migration| migration.id != "two"));
    }
}
