//! Subscription limits in words and numbers: `src/web/limit-words.ts` ported. Whose account, how full each window is,
//! and when it resets. Pure, with no React, so the web Usage panel and the terminal clients word a limit the same way;
//! the golden cases in `tests/fixtures/view` hold the answers to the web's.

use serde::{Deserialize, Serialize};

/// A subscription's limits, as a harness reports them (`src/shared/protocol.ts`'s `LimitAccount`), only the fields the
/// words read (`limit_words.rs` owns the wire type; `forecast.rs` reads it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitAccount {
    /// Stable while the server runs: `claude`, `omp:openai-codex:0`.
    pub id: String,
    /// The harness that reported it.
    pub source: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default)]
    pub windows: Vec<crate::usage::LimitWindow>,
    /// Requests are refused until a window resets.
    pub limited: bool,
    /// Epoch ms of the report.
    pub at: f64,
}

/// A rate-limit window of a subscription (`src/shared/protocol.ts`'s `LimitWindow`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    /// "5 hours", "7 days", "30 days".
    pub label: String,
    /// Share used, 0–1; null when the source gives only a status.
    #[serde(default)]
    pub used: Option<f64>,
    /// Epoch ms.
    #[serde(default)]
    pub resets_at: Option<f64>,
}

/// The accounts a limits panel lists (`src/shared/protocol.ts`'s `UsageLimits`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageLimitsInput {
    #[serde(default)]
    pub accounts: Vec<LimitAccount>,
    #[serde(default)]
    pub errors: Vec<String>,
}

fn provider_name(provider: &str) -> &str {
    match provider {
        "anthropic" => "Anthropic",
        "openai-codex" => "ChatGPT",
        "openai" => "OpenAI",
        "google-gemini-cli" => "Gemini",
        "google-antigravity" => "Antigravity",
        "github-copilot" => "Copilot",
        other => other,
    }
}

/// The account's name as the panel shows it (`accountName`).
pub fn account_name(a: &crate::usage::LimitAccount) -> String {
    if a.source == "Claude Code" {
        return "Claude".into();
    }
    provider_name(&a.provider).to_string()
}

/// How full the window reads: "ok" under 70%, "warn" from 70, "full" from 90 or when limited (`level`).
pub fn level(used: Option<f64>, limited: bool) -> String {
    if limited || used.is_some_and(|u| u >= 0.9) {
        return "full".into();
    }
    if used.is_some_and(|u| u >= 0.7) {
        return "warn".into();
    }
    "ok".into()
}

/// "in 3h 12m", "in 2d 4h", "in 40m"; null when no reset is known (`resetsIn`).
pub fn resets_in(at: Option<f64>, now: f64) -> Option<String> {
    let at = at?;
    let min = crate::words::js_round((at - now) / 60_000.0).max(0.0) as i64;
    if min < 60 {
        return Some(format!("in {min}m"));
    }
    let h = min / 60;
    if h < 48 {
        return Some(format!("in {h}h {}m", min % 60));
    }
    Some(format!("in {}d {}h", h / 24, h % 24))
}

/// The share as the panel shows it: "—", "0%", "42%", "100%" (`percent`).
pub fn percent(used: Option<f64>) -> String {
    match used {
        None => "—".into(),
        Some(used) => format!("{}%", crate::words::js_round(used * 100.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_an_account_by_its_provider_and_harness() {
        assert_eq!(account_name(&crate::usage::LimitAccount { provider: "anthropic".into(), ..Default::default() }), "Anthropic");
        assert_eq!(account_name(&crate::usage::LimitAccount { provider: "openai-codex".into(), ..Default::default() }), "ChatGPT");
        assert_eq!(account_name(&crate::usage::LimitAccount { provider: "unknown-provider".into(), ..Default::default() }), "unknown-provider");
        assert_eq!(account_name(&crate::usage::LimitAccount { source: "Claude Code".into(), provider: "anthropic".into(), ..Default::default() }), "Claude");
        assert_eq!(account_name(&crate::usage::LimitAccount { source: "omp".into(), provider: "anthropic".into(), ..Default::default() }), "Anthropic");
    }

    #[test]
    fn grades_a_window_by_how_full_it_is() {
        assert_eq!(level(Some(0.5), false), "ok");
        assert_eq!(level(Some(0.75), false), "warn");
        assert_eq!(level(Some(0.95), false), "full");
        assert_eq!(level(Some(0.1), true), "full");
        assert_eq!(level(None, false), "ok");
        assert_eq!(level(Some(0.7), false), "warn");
        assert_eq!(level(Some(0.9), false), "full");
    }

    #[test]
    fn says_when_a_window_resets() {
        let now = 1_791_475_200_000.0; // 2026-10-07T12:00:00Z
        assert_eq!(resets_in(Some(now + 40.0 * 60_000.0), now).as_deref(), Some("in 40m"));
        assert_eq!(resets_in(Some(now + 192.0 * 60_000.0), now).as_deref(), Some("in 3h 12m"));
        assert_eq!(resets_in(Some(now + 52.0 * 3_600_000.0), now).as_deref(), Some("in 2d 4h"));
        assert_eq!(resets_in(None, now), None);
        assert_eq!(resets_in(Some(now - 5.0 * 60_000.0), now).as_deref(), Some("in 0m"));
    }

    #[test]
    fn writes_a_share_as_the_panel_shows_it() {
        assert_eq!(percent(None), "—");
        assert_eq!(percent(Some(0.0)), "0%");
        assert_eq!(percent(Some(0.42)), "42%");
        assert_eq!(percent(Some(0.426)), "43%");
        assert_eq!(percent(Some(1.0)), "100%");
    }
}
