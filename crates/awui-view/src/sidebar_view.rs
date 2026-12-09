//! The sidebar's saved session-list view, ported from `src/web/sidebar-view.ts`.
//! Team lists bots and rooms, which only Awui owns. Another scope draws Recent without overwriting
//! the saved choice. The host supplies raw storage JSON and applies write/remove decisions; React,
//! browser subscriptions, and `storage.ts` remain outside this module.

use serde::{Deserialize, Serialize};

pub const SIDEBAR_STORAGE_KEY: &str = "sidebarView";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarView {
    #[default]
    Recent,
    Projects,
    Team,
}

impl SidebarView {
    pub fn as_str(self) -> &'static str {
        match self { Self::Recent => "recent", Self::Projects => "projects", Self::Team => "team" }
    }
}

/// The saved view, Recent until a person picks otherwise (`readSidebarView`). A missing, malformed,
/// or unrecognised stored value is ignored, just as the browser's `load` fallback does.
pub fn read_sidebar_view(stored: Option<&str>) -> SidebarView {
    stored.and_then(|raw| serde_json::from_str(raw).ok()).unwrap_or_default()
}

/// The complete raw value for the host to store (`writeSidebarView`); None removes the default key.
pub fn stored_sidebar_view(view: SidebarView) -> Option<String> {
    (view != SidebarView::Recent).then(|| format!("\"{}\"", view.as_str()))
}

/// The harness identity a scope fallback needs, without coupling this module to the start screen's
/// larger harness descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessId {
    pub id: String,
}

/// The view a scope draws (`effectiveSidebarView`). Team requires both the selected Awui harness and
/// an available Awui entry; a fallback changes no saved choice.
pub fn effective_sidebar_view(saved: SidebarView, harness_id: Option<&str>, harnesses: &[HarnessId]) -> SidebarView {
    if saved != SidebarView::Team { return saved; }
    if harness_id == Some("awui") && harnesses.iter().any(|harness| harness.id == "awui") { SidebarView::Team } else { SidebarView::Recent }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn harnesses() -> Vec<HarnessId> { ["awui", "fake"].into_iter().map(|id| HarnessId { id: id.into() }).collect() }

    #[test]
    fn saved_views_default_serialize_and_clear() {
        assert_eq!(read_sidebar_view(None), SidebarView::Recent);
        assert_eq!(read_sidebar_view(Some("not json")), SidebarView::Recent);
        assert_eq!(read_sidebar_view(Some("\"grid\"")), SidebarView::Recent);
        assert_eq!(read_sidebar_view(Some("null")), SidebarView::Recent);
        assert_eq!(read_sidebar_view(Some("\"projects\"")), SidebarView::Projects);
        assert_eq!(stored_sidebar_view(SidebarView::Projects).as_deref(), Some("\"projects\""));
        assert_eq!(stored_sidebar_view(SidebarView::Team).as_deref(), Some("\"team\""));
        assert_eq!(stored_sidebar_view(SidebarView::Recent), None);
        assert_eq!(read_sidebar_view(stored_sidebar_view(SidebarView::Team).as_deref()), SidebarView::Team);
    }

    #[test]
    fn team_draws_only_in_the_awui_scope() {
        assert_eq!(effective_sidebar_view(SidebarView::Team, Some("awui"), &harnesses()), SidebarView::Team);
        for id in [Some("fake"), None] {
            assert_eq!(effective_sidebar_view(SidebarView::Team, id, &harnesses()), SidebarView::Recent);
        }
        assert_eq!(effective_sidebar_view(SidebarView::Team, Some("awui"), &[HarnessId { id: "fake".into() }]), SidebarView::Recent);
        assert_eq!(effective_sidebar_view(SidebarView::Projects, Some("fake"), &harnesses()), SidebarView::Projects);
        assert_eq!(effective_sidebar_view(SidebarView::Recent, Some("awui"), &harnesses()), SidebarView::Recent);
    }
}
