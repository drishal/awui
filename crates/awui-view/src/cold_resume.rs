//! The cold-resume hint: a chat idle past its prompt cache's expiry pays to rebuild that prefix with
//! its next prompt, and compacting first is usually cheaper. A reported cache expiry wins; otherwise
//! last activity plus a cache lifetime is the fallback clock. The composer offers; the user decides.

use awui_client::SessionUsage;
use crate::turns::ChatItem;
use serde::{Deserialize, Serialize};

/// Below this much context, rebuilding the prefix is not worth a compaction.
pub const COLD_RESUME_MIN_TOKENS: f64 = 200_000.0;
/// Claude's longest cache is an hour, plus slack.
pub const COLD_RESUME_FALLBACK_MS: f64 = 70.0 * 60_000.0;
/// The device's answer to "Don't ask again".
pub const COLD_RESUME_OFF_KEY: &str = "coldResumeOff";

/// The chat state and the device decision needed for a cold-resume hint.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ColdResumeInput {
    /// The last thing the chat did: fallback clock for no reported cache expiry.
    pub last_activity_at: Option<f64>,
    pub usage: Option<SessionUsage>,
    /// The context the next prompt would carry, if reported.
    pub context_tokens: Option<f64>,
    /// Compacting is offered only where the harness can do it.
    pub supports_compact: bool,
    /// The user's remembered "Don't ask again".
    pub off: bool,
    /// Explicit clock; the native host supplies it rather than the view reading a clock itself.
    pub now: Option<f64>,
}

/// The cold-resume hint, when offered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColdResumeHint {
    /// How long ago the prompt cache stopped being readable.
    pub ago_ms: f64,
    /// The context a compaction would shrink.
    pub tokens: f64,
}

/// The hint, or null when the chat is warm, small, unsupported, or dismissed.
pub fn cold_resume_hint(input: &ColdResumeInput, now: f64) -> Option<ColdResumeHint> {
    if input.off || !input.supports_compact { return None; }
    let tokens = input.context_tokens.unwrap_or(0.0);
    if tokens < COLD_RESUME_MIN_TOKENS { return None; }
    let expires_at = input.usage.as_ref().and_then(|usage| usage.prompt_cache_expires_at).or_else(|| input.last_activity_at.map(|last| last + input.usage.as_ref().and_then(|usage| usage.prompt_cache_ttl_ms).unwrap_or(COLD_RESUME_FALLBACK_MS)))?;
    if now < expires_at { return None; }
    Some(ColdResumeHint { ago_ms: now - expires_at, tokens })
}

/// When the chat last did anything, from the newest item's end time or its start time. Null when none carries one.
pub fn last_activity(items: &[ChatItem]) -> Option<f64> {
    items.iter().rev().find_map(|item| match item {
        ChatItem::User(item) => item.at,
        ChatItem::Assistant(item) => item.ended_at.or(item.at),
        ChatItem::Tool(item) => item.ended_at.or(item.at),
        ChatItem::Request(item) => item.extra.get("at").and_then(serde_json::Value::as_f64),
        ChatItem::Notice(item) => item.at,
    }.filter(|at| at.is_finite()))
}

/// "40m", "3h 12m", "2d 4h": a span of time, shortest form that stays readable.
pub fn span(ms: f64) -> String {
    let min = crate::words::js_round(ms / 60_000.0).max(0.0);
    if min < 60.0 { return format!("{}m", crate::words::js_number_to_string(min)); }
    let h = (min / 60.0).floor();
    if h < 48.0 { return format!("{}h {}m", crate::words::js_number_to_string(h), crate::words::js_number_to_string(min % 60.0)); }
    format!("{}d {}h", crate::words::js_number_to_string((h / 24.0).floor()), crate::words::js_number_to_string(h % 24.0))
}

/// The hint's one line, in the words the composer shows. English grouping is supplied explicitly as
/// this supported fixed formatting; a new locale must map its own digit groups in the native client.
pub fn cold_resume_text(hint: &ColdResumeHint) -> String { format!("The prompt cache expired {} ago: the next prompt re-sends {} tokens.", span(hint.ago_ms), locale_tokens(hint.tokens)) }

fn locale_tokens(n: f64) -> String {
    let whole = crate::words::js_round(n) as i64;
    let negative = whole < 0;
    let digits = whole.unsigned_abs().to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.bytes().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 { grouped.push(','); }
        grouped.push(char::from(digit));
    }
    if negative { format!("-{grouped}") } else { grouped }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: f64 = 1_700_000_000_000.0;
    fn usage(ttl: Option<f64>, expires: Option<f64>) -> SessionUsage { SessionUsage { prompt_cache_ttl_ms: ttl, prompt_cache_expires_at: expires, ..Default::default() } }
    fn base() -> ColdResumeInput { ColdResumeInput { supports_compact: true, context_tokens: Some(250_000.0), usage: Some(usage(Some(300_000.0), Some(NOW - 20.0 * 60_000.0))), now: Some(NOW), ..Default::default() } }

    #[test]
    fn offers_compaction_only_for_an_expired_large_supported_session() {
        assert_eq!(cold_resume_hint(&base(), NOW), Some(ColdResumeHint { ago_ms: 20.0 * 60_000.0, tokens: 250_000.0 }));
        assert_eq!(cold_resume_hint(&ColdResumeInput { usage: Some(usage(Some(3_600_000.0), Some(NOW + 60_000.0))), ..base() }, NOW), None);
        assert_eq!(cold_resume_hint(&ColdResumeInput { context_tokens: Some(COLD_RESUME_MIN_TOKENS - 1.0), ..base() }, NOW), None);
        assert_eq!(cold_resume_hint(&ColdResumeInput { context_tokens: None, ..base() }, NOW), None);
        assert_eq!(cold_resume_hint(&ColdResumeInput { supports_compact: false, ..base() }, NOW), None);
        assert_eq!(cold_resume_hint(&ColdResumeInput { off: true, ..base() }, NOW), None);
    }

    #[test]
    fn uses_activity_and_lifetime_when_expiry_is_missing() {
        let old = NOW - COLD_RESUME_FALLBACK_MS - 5.0 * 60_000.0;
        assert_eq!(cold_resume_hint(&ColdResumeInput { usage: None, last_activity_at: Some(old), ..base() }, NOW), Some(ColdResumeHint { ago_ms: 5.0 * 60_000.0, tokens: 250_000.0 }));
        assert_eq!(cold_resume_hint(&ColdResumeInput { usage: None, last_activity_at: Some(NOW - 30.0 * 60_000.0), ..base() }, NOW), None);
        assert_eq!(cold_resume_hint(&ColdResumeInput { usage: None, last_activity_at: None, ..base() }, NOW), None);
        assert_eq!(cold_resume_hint(&ColdResumeInput { usage: Some(usage(Some(300_000.0), None)), last_activity_at: Some(NOW - 10.0 * 60_000.0), ..base() }, NOW), Some(ColdResumeHint { ago_ms: 5.0 * 60_000.0, tokens: 250_000.0 }));
    }

    #[test]
    fn words_the_hint_and_formats_spans() {
        assert_eq!(cold_resume_text(&ColdResumeHint { ago_ms: 20.0 * 60_000.0, tokens: 250_000.0 }), "The prompt cache expired 20m ago: the next prompt re-sends 250,000 tokens.");
        assert_eq!(span(20.0 * 60_000.0), "20m");
        assert_eq!(span(3.0 * 3_600_000.0 + 12.0 * 60_000.0), "3h 12m");
        assert_eq!(span(50.0 * 3_600_000.0), "2d 2h");
    }

    #[test]
    fn last_activity_is_a_finite_newest_item_time() {
        let items: Vec<ChatItem> = serde_json::from_value(json!([
            {"kind":"user","id":"u1","text":"hi","at":1000},
            {"kind":"assistant","id":"a","text":"ok","thinking":"","streaming":false,"at":2000,"endedAt":2500},
            {"kind":"notice","id":"n","level":"info","text":"x"},
        ])).unwrap();
        assert_eq!(last_activity(&items), Some(2500.0));
        let items: Vec<ChatItem> = serde_json::from_value(json!([
            {"kind":"user","id":"u1","text":"hi","at":1000},
            {"kind":"assistant","id":"a","text":"ok","thinking":"","streaming":false,"at":2000},
            {"kind":"user","id":"u2","text":"hi","at":3000},
        ])).unwrap();
        assert_eq!(last_activity(&items), Some(3000.0));
        assert_eq!(last_activity(&[]), None);
        let items: Vec<ChatItem> = serde_json::from_value(json!([{"kind":"user","id":"u","text":"hi"},{"kind":"assistant","id":"a","text":"ok","thinking":"","streaming":false}])).unwrap();
        assert_eq!(last_activity(&items), None);
    }
}
