//! A run stopped on a usage limit, from `src/shared/limit-stop.ts`: read the last turn's failure, its explicit reset,
//! or the latest full account window. Pure; the caller supplies the clock and the local UTC offsets at the candidate
//! same-day and following-day reset, since Rust must not read the host timezone implicitly.

use crate::{turns::{ChatItem, ChatStatus}, usage::UsageLimitsInput};
use serde::{Deserialize, Serialize};

/// What a client sends when the reset arrives: the harness carries on from the cut.
pub const CONTINUE_TEXT: &str = "Continue from where you stopped.";

/// The item that said the run stopped and its known reset, in epoch milliseconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitStop { pub id: String, pub resets_at: Option<f64> }

impl LimitStop {
    /// Whether the transcript already carries this stop's fallback offer or the chat it moved to: then the
    /// composer's recovery card stays away, so one limit is never asked about twice (`Composer.tsx` `stopped`).
    pub fn handled_in(&self, items: &[ChatItem]) -> bool {
        items.iter().any(|item| matches!(item, ChatItem::Notice(notice)
            if notice.id.strip_prefix("fallback:") == Some(self.id.as_str()) && (notice.fallback.is_some() || notice.extra.get("chatId").is_some_and(|chat| !chat.is_null()))))
    }
}

fn digits(text: &str) -> Option<f64> { (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())).then(|| text.parse::<f64>().ok()).flatten() }

/// Match the source's whitelisted failure phrases, including the 429 word boundary.
pub fn has_limit_text(text: &str) -> bool {
    let text = text.to_lowercase();
    if ["usage limit", "rate limit", "rate-limit", "ratelimit", "limit reached", "hit your limit", "out of credits", "out of quota", "quota exceeded", "too many requests", "resource_exhausted", "resource exhausted"].iter().any(|phrase| text.contains(phrase)) { return true; }
    text.match_indices("429").any(|(at, _)| {
        let boundary = |index: Option<usize>| index.is_none_or(|i| !text.as_bytes()[i].is_ascii_alphanumeric() && text.as_bytes()[i] != b'_');
        boundary(at.checked_sub(1)) && boundary((at + 3 < text.len()).then_some(at + 3))
    })
}

/// "resets 5pm", "resets at 17:30", "resets 9:15 am" as the next such time after `now`.
/// The two offsets belong to the candidate same-day and next-day local readings, respectively.
pub fn reset_from_text(text: &str, now: f64, same_day_offset_ms: f64, next_day_offset_ms: f64) -> Option<f64> {
    let lower = text.to_lowercase();
    for (at, _) in lower.match_indices("|") {
        let tail = &text[at + 1..];
        let count = tail.bytes().take_while(u8::is_ascii_digit).count();
        if (10..=13).contains(&count) && tail.as_bytes().get(count).is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_') {
            let epoch = digits(&tail[..count])?;
            return Some(if count == 10 { epoch * 1000.0 } else { epoch });
        }
    }
    for (at, _) in lower.match_indices("reset") {
        let Some(mut tail) = lower[at + 5..].strip_prefix('s').or(Some(&lower[at + 5..])) else { continue };
        let Some(trimmed) = tail.strip_prefix(|byte: char| matches!(byte, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}')) else { continue };
        tail = trimmed;
        if let Some(rest) = tail.strip_prefix("at ") { tail = rest.trim_start_matches(|byte: char| matches!(byte, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}')); }
        let hour_start = tail.bytes().take_while(u8::is_ascii_digit).count();
        if hour_start == 0 || hour_start > 2 { continue; }
        let mut hour = digits(&tail[..hour_start])?;
        tail = &tail[hour_start..];
        let mut minute = 0.0;
        let mut has_minutes = false;
        if let Some(rest) = tail.strip_prefix(':') {
            if !rest.as_bytes().get(2).is_none_or(|byte| !byte.is_ascii_digit()) || !rest.as_bytes().get(..2).is_some_and(|two| two.iter().all(u8::is_ascii_digit)) { continue; }
            minute = digits(&rest[..2])?;
            tail = &rest[2..];
            has_minutes = true;
        }
        tail = tail.trim_start_matches(|byte: char| matches!(byte, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}'));
        let half = if tail.starts_with("am") { "am" } else if tail.starts_with("pm") { "pm" } else { "" };
        if half.is_empty() && !has_minutes { continue; }
        if half == "pm" && hour < 12.0 { hour += 12.0; }
        if half == "am" && hour == 12.0 { hour = 0.0; }
        if hour > 23.0 || minute > 59.0 { continue; }
        let wall = now + same_day_offset_ms;
        let day = (wall / 86_400_000.0).floor() * 86_400_000.0;
        let candidate = day + hour * 3_600_000.0 + minute * 60_000.0 - same_day_offset_ms;
        return Some(if candidate > now { candidate } else { day + 86_400_000.0 + hour * 3_600_000.0 + minute * 60_000.0 - next_day_offset_ms });
    }
    None
}

/// The latest reset among full windows, scoped to one source when supplied.
pub fn limit_reset_at(limits: Option<&UsageLimitsInput>, now: f64, source: Option<&str>) -> Option<f64> {
    let mut best = None;
    for account in limits.map_or(&[][..], |limits| limits.accounts.as_slice()) {
        if source.is_some_and(|source| source != account.source) { continue; }
        for window in &account.windows {
            let full = if account.limited { window.used.unwrap_or(1.0) } else { window.used.unwrap_or(0.0) } >= 0.99;
            if full && window.resets_at.is_some_and(|at| at > now && best.is_none_or(|best: f64| at > best)) { best = window.resets_at; }
        }
    }
    best
}

fn last_turn_text(item: &ChatItem) -> Option<String> {
    match item {
        ChatItem::Assistant(item) => item.error.clone().or_else(|| (item.text.len() < 400).then(|| item.text.clone())),
        ChatItem::Notice(item) if item.level != "info" => Some(item.text.clone()),
        _ => None,
    }
}

/// The last turn's limit stop, if it ended on one. `source` is the harness name limits report.
pub fn limit_stop(items: &[ChatItem], status: ChatStatus, limits: Option<&UsageLimitsInput>, source: &str, now: f64, same_day_offset_ms: f64, next_day_offset_ms: f64) -> Option<LimitStop> {
    if !matches!(status, ChatStatus::Idle | ChatStatus::Error) { return None; }
    let start = items.iter().rposition(|item| matches!(item, ChatItem::User(_))).map_or(0, |at| at + 1);
    for item in items[start..].iter().rev() {
        let Some(text) = last_turn_text(item) else { continue };
        if text.is_empty() || !has_limit_text(&text) { continue; }
        return Some(LimitStop { id: item.id().into(), resets_at: reset_from_text(&text, now, same_day_offset_ms, next_day_offset_ms).or_else(|| limit_reset_at(limits, now, Some(source))) });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: f64 = 1_791_907_200_000.0; // 2026-10-13T12:00:00Z
    fn user(id: &str) -> ChatItem { serde_json::from_value(json!({"kind":"user","id":id,"text":"go"})).unwrap() }
    fn reply(id: &str, error: &str) -> ChatItem { serde_json::from_value(json!({"kind":"assistant","id":id,"text":"","thinking":"","streaming":false,"error":error})).unwrap() }
    fn limits() -> UsageLimitsInput { serde_json::from_value(json!({"accounts":[{"id":"claude","source":"Claude Code","provider":"anthropic","limited":true,"at":NOW,"windows":[{"label":"5h","used":1,"resetsAt":NOW+3_600_000.0}]}],"errors":[]})).unwrap() }

    #[test]
    fn reads_epoch_wall_clock_and_account_resets() {
        assert_eq!(reset_from_text("Claude AI usage limit reached|1791900000", NOW, 7_200_000.0, 7_200_000.0), Some(1_791_900_000_000.0));
        assert_eq!(reset_from_text("You've hit your limit · resets 5pm", NOW, 7_200_000.0, 7_200_000.0), Some(NOW + 82_800_000.0));
        assert_eq!(reset_from_text("resets 9:30 am", NOW, 7_200_000.0, 7_200_000.0), Some(NOW + 55_800_000.0));
        assert_eq!(reset_from_text("resets soon", NOW, 0.0, 0.0), None);
        let stop = limit_stop(&[user("u"), reply("a", "Rate limit exceeded (429)")], ChatStatus::Idle, Some(&limits()), "Claude Code", NOW, 0.0, 0.0);
        assert_eq!(stop, Some(LimitStop { id: "a".into(), resets_at: Some(NOW + 3_600_000.0) }));
        assert_eq!(limit_stop(&[user("u"), reply("a", "Rate limit")], ChatStatus::Running, Some(&limits()), "Claude Code", NOW, 0.0, 0.0), None);
    }

    #[test]
    fn an_offer_or_its_new_chat_stands_in_for_the_recovery_card() {
        let notice = |extra: serde_json::Value| {
            let mut value = json!({"kind":"notice","id":"fallback:a","level":"info","text":"Usage limit reached"});
            value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<ChatItem>(value).unwrap()
        };
        let stop = LimitStop { id: "a".into(), resets_at: None };
        assert!(stop.handled_in(&[notice(json!({"fallback":{"target":"Claude","resetsAt":null}}))]));
        assert!(stop.handled_in(&[notice(json!({"chatId":"next"}))]));
        assert!(!stop.handled_in(&[notice(json!({}))]), "waiting for the reset keeps the card");
        assert!(!LimitStop { id: "b".into(), resets_at: None }.handled_in(&[notice(json!({"chatId":"next"}))]));
    }

    #[test]
    fn only_the_last_turn_counts_and_scoped_windows_choose_the_latest_future_reset() {
        assert_eq!(limit_stop(&[user("u"), reply("a", "Rate limit"), user("next"), reply("b", "ok")], ChatStatus::Idle, None, "x", NOW, 0.0, 0.0), None);
        let limits: UsageLimitsInput = serde_json::from_value(json!({"accounts":[
            {"id":"a","source":"A","provider":"x","limited":true,"at":NOW,"windows":[{"label":"short","used":1,"resetsAt":NOW+1.0},{"label":"week","used":1,"resetsAt":NOW+100.0},{"label":"past","used":1,"resetsAt":NOW-1.0}]},
            {"id":"b","source":"B","provider":"y","limited":false,"at":NOW,"windows":[{"label":"half","used":0.5,"resetsAt":NOW+999.0},{"label":"full","used":1,"resetsAt":NOW+10.0}]}
        ],"errors":[]})).unwrap();
        assert_eq!(limit_reset_at(Some(&limits), NOW, None), Some(NOW + 100.0));
        assert_eq!(limit_reset_at(Some(&limits), NOW, Some("B")), Some(NOW + 10.0));
        assert_eq!(limit_reset_at(None, NOW, None), None);
    }
}
