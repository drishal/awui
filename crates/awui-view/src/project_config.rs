//! The worktree picker's view of a project's own `awui.yml` (`src/web/project-config.ts`, ported): what it asks
//! for, whether this exact version is trusted, and the one button that runs its setup command. An untrusted file
//! never offers to run anything, and a changed file asks again. Reading and trusting the file stay server-side.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The pure settings of `awui.yml` that the picker reads (`ProjectConfigStatus.config`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectConfigSettings {
    pub base: Option<String>,
    pub shared: Option<Vec<String>>,
    pub setup: Option<String>,
    pub skills: Option<BTreeMap<String, String>>,
}

/// A project's checked-in config status (`ProjectConfigStatus`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfigStatus {
    pub file: String,
    pub hash: String,
    pub trusted: bool,
    pub config: ProjectConfigSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// What the file asks for, in one line; null when it asks for nothing awui can act on (`projectConfigWants`).
pub fn project_config_wants(status: &ProjectConfigStatus) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(base) = &status.config.base {
        parts.push(format!("starts from {base}"));
    }
    if let Some(shared) = &status.config.shared {
        if !shared.is_empty() {
            parts.push(format!("shares {}", shared.join(", ")));
        }
    }
    if status.config.setup.is_some() {
        parts.push("has a setup command".into());
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Whether its setup command may be offered: the file parsed, names one, and this version is trusted (`canRunSetup`).
pub fn can_run_setup(status: Option<&ProjectConfigStatus>) -> bool {
    status.is_some_and(|status| status.problem.is_none() && status.config.setup.is_some() && status.trusted)
}

/// The trust button's words: trust the version, or say the file changed under the dialog (`trustLabel`).
pub fn trust_label(status: &ProjectConfigStatus) -> String {
    let short = crate::strings::utf16_slice(&status.hash, 0, 8);
    if status.trusted { format!("Trusted ({short})") } else { format!("Trust this {} ({short})", status.file) }
}

/// The base a create form starts on: the project's own default, else HEAD (`defaultBase`).
pub fn default_base(status: Option<&ProjectConfigStatus>) -> String {
    status.and_then(|status| status.config.base.clone()).unwrap_or_else(|| "HEAD".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> ProjectConfigStatus {
        ProjectConfigStatus {
            file: "awui.yml".into(), hash: "0123456789abcdef".into(), trusted: false,
            config: ProjectConfigSettings { base: Some("main".into()), shared: Some(vec!["node_modules".into()]), setup: Some("npm ci".into()), skills: None }, problem: None,
        }
    }

    #[test]
    fn says_in_words_what_the_picker_offers() {
        let status = base();
        assert_eq!(project_config_wants(&status).as_deref(), Some("starts from main · shares node_modules · has a setup command"));
        assert!(!can_run_setup(Some(&status)));
        assert!(can_run_setup(Some(&ProjectConfigStatus { trusted: true, ..status.clone() })));
        assert!(!can_run_setup(Some(&ProjectConfigStatus { trusted: true, problem: Some("awui.yml is not valid YAML".into()), ..status.clone() })));
        assert!(!can_run_setup(None));
        assert_eq!(trust_label(&status), "Trust this awui.yml (01234567)");
        assert_eq!(trust_label(&ProjectConfigStatus { trusted: true, ..status.clone() }), "Trusted (01234567)");
        assert_eq!(default_base(Some(&status)), "main");
        assert_eq!(default_base(None), "HEAD");
    }

    #[test]
    fn has_nothing_to_offer_for_an_empty_or_incomplete_config() {
        let empty = ProjectConfigStatus { config: ProjectConfigSettings::default(), ..base() };
        assert_eq!(project_config_wants(&empty), None);
        assert!(!can_run_setup(Some(&empty)));
        assert!(!can_run_setup(Some(&ProjectConfigStatus { config: ProjectConfigSettings { setup: Some("npm ci".into()), ..ProjectConfigSettings::default() }, ..empty })));
        assert_eq!(default_base(Some(&ProjectConfigStatus { config: ProjectConfigSettings { base: Some(String::new()), ..ProjectConfigSettings::default() }, ..base() })), "");
    }
}
