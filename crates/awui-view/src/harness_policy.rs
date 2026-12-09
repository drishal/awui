//! Policy the client draws from a harness's declared capabilities (`src/web/harness-policy.ts`), so no
//! component names a harness id: a machine-wide chat surface (the awui harness) takes no project folder,
//! runs on the home workspace, and keeps a flat history. Unknown harnesses read as project-scoped, so a
//! status that has not loaded yet behaves like an ordinary coding harness.

pub use crate::start_screen::{HarnessOf as PolicyHarness, HarnessScope, project_scoped};

#[cfg(test)]
mod tests {
    use super::*;

    fn harness(id: &str, supports_project_folders: bool) -> PolicyHarness {
        PolicyHarness {
            id: id.into(),
            display_name: id.into(),
            available: true,
            reason: None,
            capabilities: Some(HarnessScope { supports_project_folders, web_only: false }),
        }
    }

    #[test]
    fn reads_what_the_harness_declares() {
        assert!(project_scoped(&[harness("pi", true)], "pi"));
        assert!(!project_scoped(&[harness("awui", false)], "awui"));
    }

    #[test]
    fn treats_an_unknown_harness_as_project_scoped() {
        assert!(project_scoped(&[], "pi"));
        assert!(project_scoped(&[harness("pi", true)], "awui"));
    }

    #[test]
    fn missing_capabilities_read_as_project_scoped() {
        let unknown = PolicyHarness { id: "pi".into(), display_name: "pi".into(), available: true, reason: None, capabilities: None };
        assert!(project_scoped(&[unknown], "pi"));
    }
}
