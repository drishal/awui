//! Harness colours come from the server's `HarnessStatus.accent` theme token, so a new adapter needs no CSS.
//! Each harness maps to a root variable `--harness-<id>`, and an element points `--harness` at it.
//! `src/web/harness-colors.ts`, ported. Native clients apply these returned assignments through their own
//! variable system; the web still owns the CSSOM mutation. No DOM is read here.

use serde::{Deserialize, Serialize};
use serde_json::Map;

/// One harness's server colour token, the only fields this pure mapping needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessColorInput {
    pub id: String,
    pub accent: String,
    #[serde(flatten)]
    pub other: Map<String, serde_json::Value>,
}

/// A computed harness variable assignment: `property` and its CSS variable expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessProperty {
    pub property: String,
    pub value: String,
}

/// Classify one token exactly as the web does: 1–32 lowercase ASCII letters, digits or hyphens.
pub fn harness_token(text: &str) -> bool {
    let len = text.encode_utf16().count();
    (1..=32).contains(&len) && text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Style that colours an element (dot, badge, spinner, chip) as this harness; no assignment when unknown.
pub fn harness_color(id: Option<&str>) -> Option<HarnessProperty> {
    let id = id.filter(|id| harness_token(id))?;
    Some(HarnessProperty { property: "--harness".into(), value: format!("var(--harness-{id}, var(--muted))") })
}

/// The `--harness-<id>` assignments to apply at the root, in the harnesses' listed order.
/// Invalid ids and accents are skipped; valid duplicate ids overwrite in the same last-wins order.
pub fn harness_accents(harnesses: &[HarnessColorInput]) -> Vec<HarnessProperty> {
    harnesses.iter().filter(|h| harness_token(&h.id) && harness_token(&h.accent)).map(|h| HarnessProperty {
        property: format!("--harness-{}", h.id),
        value: format!("var(--{})", h.accent),
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_ascii_script_and_length_boundaries() {
        assert!(harness_token("pi"));
        assert!(harness_token("claude-work"));
        assert!(harness_token("012345678901234567890123456789ab"));
        assert!(!harness_token("012345678901234567890123456789abc"));
        assert!(!harness_token(""));
        assert!(!harness_token("Pi"));
        assert!(!harness_token("bad;--x:url"));
        assert!(!harness_token("服务器"));
        assert!(!harness_token("pi_other"));
        assert!(harness_color(None).is_none());
        assert_eq!(harness_color(Some("pi")).unwrap().value, "var(--harness-pi, var(--muted))");
    }

    #[test]
    fn returns_valid_root_assignments_and_skips_invalid_ones() {
        let harnesses = vec![
            HarnessColorInput { id: "pi".into(), accent: "link".into(), other: Map::new() },
            HarnessColorInput { id: "Pi".into(), accent: "thinking".into(), other: Map::new() },
            HarnessColorInput { id: "claude".into(), accent: "orange;--x".into(), other: Map::new() },
            HarnessColorInput { id: "omp".into(), accent: "info".into(), other: Map::new() },
        ];
        let assignments = harness_accents(&harnesses);
        assert_eq!(assignments.len(), 2);
        assert_eq!(assignments[0], HarnessProperty { property: "--harness-pi".into(), value: "var(--link)".into() });
        assert_eq!(assignments[1], HarnessProperty { property: "--harness-omp".into(), value: "var(--info)".into() });
        assert!(harness_accents(&[]).is_empty());
    }
}
