//! A free context-rotation offer, ported from `src/web/rotation.ts`.
//! The rotation itself belongs to the server. This pure selector decides and words an offer;
//! browser storage and wall clocks are explicit inputs.

use crate::turns::ChatItem;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const ROTATION_PERCENT: f64 = 80.0;
pub const ROTATION_OFF_KEY: &str = "rotationOff";

/// Inputs that decide whether a nearly full session is worth rotating.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RotationInput {
    pub percent: Option<f64>,
    pub supported: bool,
    pub busy: bool,
    pub off: Option<bool>,
    pub since: Option<f64>,
    pub now: Option<f64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RotationHint {
    pub percent: f64,
    pub age_ms: Option<f64>,
}

/// Offer rotation only when the user has not dismissed it and the context is at its threshold.
pub fn rotation_hint(input: &RotationInput) -> Option<RotationHint> {
    if input.off == Some(true) || !input.supported || input.busy { return None; }
    let percent = input.percent?;
    if !percent.is_finite() || percent < ROTATION_PERCENT { return None; }
    let age_ms = match (input.since, input.now) { (Some(since), Some(now)) => Some((now - since).max(0.0)), _ => None };
    Some(RotationHint { percent: crate::words::js_round(percent), age_ms })
}

/// What the fresh session keeps, and that the old session stays open.
pub fn rotation_text(hint: &RotationHint) -> String {
    let percent = crate::words::js_number_to_string(hint.percent);
    format!("This session's context is {percent}% full. A fresh session keeps the newest turns word for word and one line for each older turn — no summary, no extra model call. This one stays open as it is.")
}

/// Whether a snapshot's harness can hand off this session.
pub fn rotation_supported(chat: &RotationChat) -> bool {
    chat.capabilities.get("supportsHandoff").and_then(Value::as_bool) == Some(true) && chat.session_id.is_some()
}

/// The newest finite item time, checking an item's completion before its start.
pub fn last_activity(items: &[ChatItem]) -> Option<f64> {
    for item in items.iter().rev() {
        let (at, ended_at) = match item {
            ChatItem::User(item) => (item.at, None),
            ChatItem::Assistant(item) => (item.at, item.ended_at),
            ChatItem::Tool(item) => (item.at, item.ended_at),
            ChatItem::Request(item) => (item.extra.get("at").and_then(Value::as_f64), None),
            ChatItem::Notice(item) => (item.at, None),
        };
        if let Some(at) = ended_at.or(at).filter(|at| at.is_finite()) { return Some(at); }
    }
    None
}

/// The snapshot fields the full-chat adapter reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RotationChat {
    pub capabilities: Map<String, Value>,
    pub session_id: Option<String>,
    pub context: Option<RotationContext>,
    pub status: String,
    pub items: Vec<ChatItem>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RotationContext {
    pub percent: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Build the offer from the snapshot's own figures and the caller's dismissal and clock.
pub fn chat_rotation(chat: &RotationChat, off: Option<bool>, now: f64) -> Option<RotationHint> {
    rotation_hint(&RotationInput {
        percent: chat.context.as_ref().and_then(|context| context.percent),
        supported: rotation_supported(chat),
        busy: !matches!(chat.status.as_str(), "idle" | "error"),
        off,
        since: last_activity(&chat.items),
        now: Some(now),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input(percent: Option<f64>) -> RotationInput { RotationInput { percent, supported: true, ..Default::default() } }
    fn chat() -> RotationChat {
        RotationChat {
            capabilities: serde_json::from_value(json!({"supportsHandoff":true})).unwrap(), session_id: Some("fake:1".into()),
            context: Some(RotationContext { percent: Some(90.0), extra: Map::new() }), status: "idle".into(),
            items: serde_json::from_value(json!([{"kind":"user","id":"u","text":"hi","at":1000}])).unwrap(), extra: Map::new(),
        }
    }

    #[test]
    fn comes_at_four_fifths_and_never_below_it() {
        assert_eq!(rotation_hint(&input(Some(ROTATION_PERCENT))), Some(RotationHint { percent: ROTATION_PERCENT, age_ms: None }));
        assert_eq!(rotation_hint(&input(Some(ROTATION_PERCENT - 1.0))), None);
        assert_eq!(rotation_hint(&input(Some(94.4))).unwrap().percent, 94.0);
        assert_eq!(rotation_hint(&input(None)), None);
        assert_eq!(rotation_hint(&input(Some(f64::NAN))), None);
    }

    #[test]
    fn stays_away_while_running_unsupported_or_dismissed() {
        assert_eq!(rotation_hint(&RotationInput { busy: true, ..input(Some(90.0)) }), None);
        assert_eq!(rotation_hint(&RotationInput { supported: false, ..input(Some(90.0)) }), None);
        assert_eq!(rotation_hint(&RotationInput { off: Some(true), ..input(Some(90.0)) }), None);
    }

    #[test]
    fn reads_the_snapshots_own_figures_and_latest_activity() {
        assert_eq!(chat_rotation(&chat(), None, 1_500.0), Some(RotationHint { percent: 90.0, age_ms: Some(500.0) }));
        assert_eq!(chat_rotation(&RotationChat { session_id: None, ..chat() }, None, 1_500.0), None);
        assert_eq!(chat_rotation(&RotationChat { status: "running".into(), ..chat() }, None, 1_500.0), None);
        let unsupported = RotationChat { capabilities: serde_json::from_value(json!({"supportsHandoff":false})).unwrap(), ..chat() };
        assert!(!rotation_supported(&unsupported));
        assert_eq!(chat_rotation(&chat(), None, 100.0).unwrap().age_ms, Some(0.0));
    }

    #[test]
    fn says_what_will_stay_verbatim() {
        let text = rotation_text(&RotationHint { percent: 82.0, age_ms: None });
        assert!(text.contains("82% full"));
        assert!(text.contains("word for word"));
        assert!(text.contains("no summary"));
    }
}
