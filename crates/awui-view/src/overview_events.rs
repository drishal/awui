//! Bounded overview deltas from the lightweight server stream, ported from
//! `src/shared/overview-events.ts`. Only already-known rows are patched;
//! additions, project moves, and stale gaps use a full API refresh.
//! Transcript data, transport, and subscription management stay with the host.

use crate::dashboard::RoomSummary;
use crate::session_groups::SessionsOverview;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A session delta's metadata-only fields. Unrecognised fields survive the bot-tag merge below.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionEvent {
    native_id: String,
    harness_id: String,
    title: String,
    updated_at: Option<String>,
    #[serde(default)]
    message_count: Option<u64>,
    #[serde(default)]
    live_chat_id: Option<String>,
    #[serde(default)]
    status: Option<awui_client::ChatStatus>,
    #[serde(default)]
    asking: Option<bool>,
    #[serde(default)]
    bot: Option<String>,
    #[serde(default)]
    inbox: Option<bool>,
    #[serde(default)]
    disposed: Option<bool>,
}

/// Patch the one existing row a delta names. The input stays unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOverviewMerge {
    pub overview: SessionsOverview,
    pub refresh: bool,
}

/// Merge a lightweight overview event (`mergeSessionOverview`). A snapshot or unknown session
/// requests a full refresh; room, machine-pressure and harness-status events leave the session list untouched.
pub fn merge_session_overview(overview: &SessionsOverview, event: &Value) -> SessionOverviewMerge {
    match event.get("type").and_then(Value::as_str) {
        Some("snapshot") => return SessionOverviewMerge { overview: overview.clone(), refresh: true },
        Some("room" | "pressure" | "harnesses") | None => return SessionOverviewMerge { overview: overview.clone(), refresh: false },
        Some("agent-status") => {
            let Some(at) = overview.sessions.iter().position(|session| Some(session.id.as_str()) == event.get("sessionId").and_then(Value::as_str)) else {
                return SessionOverviewMerge { overview: overview.clone(), refresh: false };
            };
            let mut overview = overview.clone();
            overview.sessions[at].agent_status = event.get("agentStatus").cloned().and_then(|value| serde_json::from_value(value).ok()).filter(|_| !event["agentStatus"].is_null());
            return SessionOverviewMerge { overview, refresh: false };
        }
        Some(_) => {}
    }
    let Ok(event) = serde_json::from_value::<SessionEvent>(event.clone()) else {
        return SessionOverviewMerge { overview: overview.clone(), refresh: true };
    };
    let id = format!("{}:{}", event.harness_id, event.native_id);
    let Some(at) = overview.sessions.iter().position(|session| session.id == id) else {
        return SessionOverviewMerge { overview: overview.clone(), refresh: true };
    };
    let mut overview = overview.clone();
    let session = &mut overview.sessions[at];
    // A resumed chat has no live title until the harness names it: keep the saved one.
    if !event.title.is_empty() { session.title = event.title; }
    // No date means nobody has talked in the chat here: opening it leaves the row where it was.
    if event.updated_at.is_some() { session.updated_at = event.updated_at; }
    if event.message_count.is_some() { session.message_count = event.message_count; }
    if event.disposed == Some(true) {
        session.status = Some(awui_client::ChatStatus::Disposed);
        session.live_chat_id = None;
    } else {
        session.live_chat_id = event.live_chat_id;
        session.status = event.status;
    }
    if event.bot.is_some() { session.bot = event.bot; }
    // The server's inbox mark only ever gets set by a delta, never taken away.
    if event.inbox == Some(true) { session.inbox = Some(true); }
    // A non-disposal update always includes waiting state, including its absence.
    session.asking = (event.disposed != Some(true) && event.asking == Some(true)).then_some(true);
    SessionOverviewMerge { overview, refresh: false }
}

/// Merge one room into its list (`mergeRoomOverview`). Replace known fields in place, or append a
/// genuinely new room. Non-room events leave the list unchanged.
pub fn merge_room_overview(rooms: &[RoomSummary], event: &Value) -> Vec<RoomSummary> {
    if event.get("type").and_then(Value::as_str) != Some("room") { return rooms.to_vec(); }
    let Ok(room) = serde_json::from_value::<RoomSummary>(event.get("room").cloned().unwrap_or(Value::Null)) else { return rooms.to_vec(); };
    let mut rooms = rooms.to_vec();
    if let Some(at) = rooms.iter().position(|known| known.id == room.id) { rooms[at] = room; }
    else { rooms.push(room); }
    rooms
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use crate::session_groups::{ProjectSession, SessionsOverview};

    fn overview() -> SessionsOverview {
        let session: ProjectSession = serde_json::from_value(json!({
            "id": "fake:abc", "harnessId": "fake", "workspaceId": "w1", "title": "Old",
            "updatedAt": "2026-01-01T00:00:00.000Z"
        })).unwrap();
        SessionsOverview { sessions: vec![session], ..Default::default() }
    }

    fn event(updated_at: Option<&str>) -> Value {
        json!({ "type": "session", "nativeId": "abc", "harnessId": "fake", "workspaceId": "w1",
            "title": "Working", "updatedAt": updated_at, "liveChatId": "c1", "status": "running" })
    }

    #[test]
    fn scopes_ids_and_clears_live_status_on_disposal() {
        let running = merge_session_overview(&overview(), &event(Some("2026-01-01T00:01:00.000Z")));
        assert!(!running.refresh);
        assert_eq!(running.overview.sessions[0].live_chat_id.as_deref(), Some("c1"));
        assert!(running.overview.sessions[0].pinned.is_none());
        let disposed = merge_session_overview(&running.overview, &json!({
            "type": "session", "nativeId": "abc", "harnessId": "fake", "workspaceId": "w1", "title": "Working",
            "updatedAt": "2026-01-01T00:02:00.000Z", "status": "disposed", "disposed": true
        }));
        assert_eq!(disposed.overview.sessions[0].status, Some(awui_client::ChatStatus::Disposed));
        assert!(disposed.overview.sessions[0].live_chat_id.is_none());
    }

    #[test]
    fn only_sets_the_inbox_mark() {
        let mut first = event(None);
        first["title"] = json!("Old");
        first["inbox"] = json!(true);
        let worked = merge_session_overview(&overview(), &first);
        assert_eq!(worked.overview.sessions[0].inbox, Some(true));
        let mut disposed = event(None);
        disposed["title"] = json!("Old");
        disposed["disposed"] = json!(true);
        disposed["status"] = json!("disposed");
        let idle = merge_session_overview(&worked.overview, &disposed);
        assert_eq!(idle.overview.sessions[0].inbox, Some(true));
    }

    #[test]
    fn an_undated_event_leaves_the_rows_date() {
        let opened = merge_session_overview(&overview(), &event(None));
        assert_eq!(opened.overview.sessions[0].updated_at.as_deref(), Some("2026-01-01T00:00:00.000Z"));
    }

    #[test]
    fn keeps_a_saved_title_and_separates_matching_native_ids() {
        let mut empty = event(None);
        empty["title"] = json!("");
        assert_eq!(merge_session_overview(&overview(), &empty).overview.sessions[0].title, "Old");
        let mut both = overview();
        both.sessions.push(ProjectSession { id: "omp:abc".into(), harness_id: "omp".into(), ..both.sessions[0].clone() });
        let mut omp = event(None);
        omp["harnessId"] = json!("omp");
        omp["title"] = json!("Other");
        let merged = merge_session_overview(&both, &omp);
        assert_eq!(merged.overview.sessions[0].title, "Old");
        assert_eq!(merged.overview.sessions[1].title, "Other");
    }

    #[test]
    fn keeps_a_bot_tag_and_agent_status_without_refreshing() {
        let mut tagged = overview();
        tagged.sessions[0].bot = Some("bot-1".into());
        let tagged = merge_session_overview(&tagged, &event(None));
        assert_eq!(tagged.overview.sessions[0].bot.as_deref(), Some("bot-1"));
        let status = json!({"type":"agent-status", "sessionId":"fake:abc", "agentStatus":{"state":"working","comment":"On it","at":1}});
        let working = merge_session_overview(&tagged.overview, &status);
        assert_eq!(working.overview.sessions[0].agent_status.as_ref().unwrap().comment, "On it");
        let cleared = merge_session_overview(&working.overview, &json!({"type":"agent-status", "sessionId":"fake:abc", "agentStatus":null}));
        assert!(cleared.overview.sessions[0].agent_status.is_none());
        assert!(!merge_session_overview(&tagged.overview, &json!({"type":"agent-status", "sessionId":"unknown", "agentStatus":null})).refresh);
    }

    #[test]
    fn snapshots_and_unknown_sessions_refresh_but_other_events_do_not() {
        assert!(merge_session_overview(&overview(), &json!({"type":"snapshot"})).refresh);
        assert!(!merge_session_overview(&overview(), &json!({"type":"room", "room":{}})).refresh);
        assert!(!merge_session_overview(&overview(), &json!({"type":"pressure", "state":"warn"})).refresh);
        assert!(!merge_session_overview(&overview(), &json!({"type":"harnesses"})).refresh);
        assert!(merge_session_overview(&overview(), &json!({"type":"session", "nativeId":"new", "harnessId":"fake"})).refresh);
    }

    #[test]
    fn adds_or_replaces_a_room_without_losing_its_usage() {
        let room = json!({"id":"r1", "name":"Room", "topic":null, "archived":false, "workspaceId":"w1", "leadName":"A", "memberCount":2,
            "botIds":[], "status":"idle", "pendingCount":0, "lastActivityAt":1, "usage":{"turns":0,"steps":0,"input":0,"cachedInput":0,"cacheWrite":0,"output":0,"cost":null,"unpriced":0}});
        let rooms = merge_room_overview(&[], &json!({"type":"room", "room":room}));
        let next = merge_room_overview(&rooms, &json!({"type":"room", "room":{"id":"r2", "name":"Other", "archived":true, "workspaceId":"w1", "memberCount":1, "botIds":[], "status":"idle", "pendingCount":0}}));
        assert_eq!(next.len(), 2);
        assert_eq!(next.iter().filter(|room| room.archived).count(), 1);
        let next = merge_room_overview(&next, &json!({"type":"room", "room":rooms[0].clone()}));
        assert_eq!(next[0].extra["usage"]["turns"], 0);
    }
}
