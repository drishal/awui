//! Pure optimistic updates at the edges of `src/web/sessions.ts`'s fetched overview.
//! Pins and order paint immediately, while the server remains authoritative. Blocking
//! fetches, stale-sequence/stream races, cache invalidation, SSE deltas, and refresh timers
//! are deliberately client effects, not duplicated in this module.

use awui_client::SessionsOverview;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Apply one mark, removing every previous mutable lifecycle field but keeping live activity metadata.
/// The mark's `unread` and `inbox` stay when supplied: a refresh can mark a row already read locally.
pub fn mark_session(overview: &Value, session_id: &str, mark: &Map<String, Value>) -> Value {
    let mut next = overview.clone();
    let Some(rows) = next["sessions"].as_array_mut() else { return next; };
    for row in rows {
        if row["id"].as_str() != Some(session_id) { continue; }
        let Some(object) = row.as_object_mut() else { continue; };
        let parked = object.get("parked").is_some_and(|parked| parked == &Value::Bool(true));
        for field in ["pinned", "archived", "settled", "snoozedUntil", "parked"] { object.remove(field); }
        object.extend(mark.clone());
        if parked { object.insert("parked".into(), Value::Bool(true)); }
    }
    next
}

/// Show a hand-ordered list while its server answer is in flight, preserving other named orders.
pub fn order_sessions(overview: &Value, key: &str, ids: &[String]) -> Value {
    let mut next = overview.clone();
    if let Some(orders) = next.get_mut("orders").and_then(Value::as_object_mut) { orders.insert(key.into(), Value::Array(ids.iter().map(|id| Value::String(id.clone())).collect())); }
    next
}

/// Herdr is outside awui's overview stream: poll only while it reports work or a block.
pub fn herdr_busy(overview: &SessionsOverview) -> bool {
    overview.sessions.iter().any(|session| session.extra.get("herdr").and_then(|herdr| herdr["status"].as_str()).is_some_and(|status| status == "working" || status == "blocked"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_mark_keeps_live_and_activity_facts_and_cannot_unpark() {
        let before = json!({"workspaces":[],"sessions":[{"id":"fake:a","pinned":true,"archived":true,"settled":true,"snoozedUntil":12,"unread":true,"inbox":true,"parked":true,"asking":true}],"orders":{}});
        let after = mark_session(&before, "fake:a", &json!({"settled":true}).as_object().unwrap().clone());
        assert_eq!(after["sessions"][0]["pinned"], Value::Null);
        assert_eq!(after["sessions"][0]["unread"], Value::Bool(true));
        assert_eq!(after["sessions"][0]["inbox"], Value::Bool(true));
        assert_eq!(after["sessions"][0]["parked"], Value::Bool(true));
        assert_eq!(after["sessions"][0]["asking"], Value::Bool(true));
        assert_eq!(before["sessions"][0]["pinned"], Value::Bool(true));
    }

    #[test]
    fn hand_order_and_herdr_busy_preserve_other_records() {
        let before = json!({"workspaces":[],"sessions":[],"orders":{"other":["fake:a"]}});
        let after = order_sessions(&before, "project:one", &["fake:b".into()]);
        assert_eq!(after["orders"], json!({"other":["fake:a"],"project:one":["fake:b"]}));
        let busy: SessionsOverview = serde_json::from_value(json!({"workspaces":[],"sessions":[{"id":"a","harnessId":"fake","title":"A","herdr":{"status":"working"}}],"errors":[]})).unwrap();
        assert!(herdr_busy(&busy));
        assert!(!herdr_busy(&serde_json::from_value(json!({"workspaces":[],"sessions":[],"errors":[]})).unwrap()));
    }
}

