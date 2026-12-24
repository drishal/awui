//! The pure bootstrap fold behind `src/web/harness-status.ts`: fresh rows replace the
//! matching harnesses without disturbing order or the rest of bootstrap. A no-op poll
//! returns the original value so clients do not repaint every interval. HTTP polling,
//! the focus listener, and its timer remain client effects.

use awui_client::{Bootstrap, HarnessStatus};

/// Compare exactly the fields the web merge inspects; opaque additions to a status do
/// not by themselves turn an otherwise identical poll into a changed bootstrap.
fn same_record(left: &serde_json::Value, right: &serde_json::Value) -> bool {
    let (Some(left), Some(right)) = (left.as_object(), right.as_object()) else { return left == right; };
    left.len() == right.len() && left.iter().all(|(key, value)| right.get(key) == Some(value))
}

fn same_status(a: &HarnessStatus, b: &HarnessStatus) -> bool {
    a.id == b.id && a.display_name == b.display_name && a.available == b.available && a.enabled == b.enabled
        && a.version == b.version && a.version_detail == b.version_detail && a.reason == b.reason && a.accent == b.accent
        && a.setup_command == b.setup_command && a.warnings == b.warnings
        && same_record(&serde_json::to_value(&a.capabilities).unwrap(), &serde_json::to_value(&b.capabilities).unwrap())
        && same_record(&serde_json::to_value(&a.overrides).unwrap(), &serde_json::to_value(&b.overrides).unwrap())
}

/// Replace answered rows in place. No answers, and answers that change nothing, preserve identity.
pub fn merge_harnesses<'a>(boot: &'a Bootstrap, fresh: &[HarnessStatus]) -> std::borrow::Cow<'a, Bootstrap> {
    if fresh.is_empty() { return std::borrow::Cow::Borrowed(boot); }
    let mut changed = false;
    let harnesses = boot.harnesses.iter().map(|status| {
        fresh.iter().find(|next| next.id == status.id).filter(|next| !same_status(status, next)).map_or_else(|| {
            status.clone()
        }, |next| {
            changed = true;
            next.clone()
        })
    }).collect();
    if changed { std::borrow::Cow::Owned(Bootstrap { harnesses, ..boot.clone() }) } else { std::borrow::Cow::Borrowed(boot) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::{BootstrapAuth, HarnessCapabilities};
    use std::collections::BTreeMap;

    fn status(id: &str, available: bool, version: Option<&str>) -> HarnessStatus {
        HarnessStatus {
            id: id.into(), display_name: id.into(), base_id: None, available,
            version: version.map(Into::into), version_detail: None, reason: None,
            warnings: vec![], capabilities: HarnessCapabilities::default(), overrides: BTreeMap::new(),
            accent: "link".into(), enabled: None, setup_command: None, icon: None,
        }
    }

    fn boot(harnesses: Vec<HarnessStatus>) -> Bootstrap {
        Bootstrap {
            voice_mode: None,
            voice_speak: None,
            version: "1".into(), build: "b".into(),
            auth: BootstrapAuth { mode: "local".into(), username: None, remote_enabled: false },
            harnesses, roots: vec![], home: "/home".into(), grants: None, start_harness: None,
            model_prefs: BTreeMap::new(), limits: serde_json::json!({"maxMessageChars":10}), pairing: Default::default(), extra: BTreeMap::new(),
        }
    }

    #[test]
    fn replaces_answered_rows_and_preserves_every_other_row() {
        let before = boot(vec![status("pi", true, Some("1.0.0")), status("hermes", false, None)]);
        let merged = merge_harnesses(&before, &[status("hermes", true, Some("0.23.0"))]);
        assert_eq!(merged.harnesses.iter().map(|h| (&*h.id, h.available, h.version.as_deref())).collect::<Vec<_>>(), [("pi", true, Some("1.0.0")), ("hermes", true, Some("0.23.0"))]);
        assert_eq!(merged.home, "/home");
        assert!(matches!(merged, std::borrow::Cow::Owned(_)));
    }

    #[test]
    fn keeps_the_same_payload_when_a_poll_learns_nothing() {
        let before = boot(vec![status("hermes", false, None), status("pi", true, Some("1.0.0"))]);
        assert!(matches!(merge_harnesses(&before, &[]), std::borrow::Cow::Borrowed(_)));
        assert!(matches!(merge_harnesses(&before, &[status("hermes", false, None)]), std::borrow::Cow::Borrowed(_)));
    }
}
