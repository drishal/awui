//! Detect a server build different from the one this client loaded (`src/web/app-update.ts`).
//! The first remembered build wins. A different non-empty healthy response raises a persistent
//! stale flag; the host decides when and whether to reload. Fetch, visibility timers, service-worker
//! takeover, and reload remain host effects. Nothing reloads automatically during work or a draft.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const POLL_MS: u64 = 5 * 60_000;
pub const TAKEOVER_MS: u64 = 2_000;

/// The deterministic state behind the update banner.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildNotice {
    pub loaded: String,
    pub stale: bool,
}

/// Record the build the page was served from (`rememberBuild`). Empty and later builds cannot
/// replace the first one.
pub fn remember_build(notice: &mut BuildNotice, build: Option<&str>) {
    if notice.loaded.is_empty() {
        if let Some(build) = build.filter(|build| !build.is_empty()) { notice.loaded = build.into(); }
    }
}

/// Fold a completed health request (`checkForNewBuild`). The host supplies `None` for transport
/// failure or a non-OK response. A missing build, the same build, and repeated checks change nothing.
pub fn check_for_new_build(notice: &mut BuildNotice, response: Option<&Value>) -> bool {
    if notice.loaded.is_empty() || notice.stale { return notice.stale; }
    let build = response.and_then(|response| response.get("build")).and_then(Value::as_str);
    if build.is_some_and(|build| !build.is_empty() && build != notice.loaded) { notice.stale = true; }
    notice.stale
}

/// A visible-page poll asks the server for its health; a hidden one stays quiet (`watchForNewBuild`).
pub fn should_check_build(visible: bool) -> bool { visible }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn remembers_only_the_first_non_empty_build() {
        let mut notice = BuildNotice::default();
        remember_build(&mut notice, None);
        remember_build(&mut notice, Some(""));
        assert_eq!(notice.loaded, "");
        remember_build(&mut notice, Some("one"));
        remember_build(&mut notice, Some("two"));
        assert_eq!(notice.loaded, "one");
    }

    #[test]
    fn only_a_different_healthy_nonempty_build_marks_stale() {
        let mut notice = BuildNotice { loaded: "one".into(), stale: false };
        for response in [None, Some(&json!({})), Some(&json!({"build":null})), Some(&json!({"build":""})), Some(&json!({"build":"one"}))] {
            assert!(!check_for_new_build(&mut notice, response));
        }
        assert!(check_for_new_build(&mut notice, Some(&json!({"build":"two"}))));
        assert!(check_for_new_build(&mut notice, Some(&json!({"build":"three"}))));
        assert!(notice.stale);
        assert!(should_check_build(true));
        assert!(!should_check_build(false));
    }
}
