//! Session tabs: chats and Board rooms open on one native surface, and which one is shown.
//! Ported from `src/web/tabs.ts`. A tab can outlive its live chat and resume the session named by
//! `harness:nativeId`; rooms have their own tabs instead of replacing a chat. This module owns no
//! storage or clock: callers pass a stored value or a key timestamp and counter explicitly.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One open chat, draft, or room.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tab {
    /// Stable identity for drawing and storage (a chat id can change on resume).
    pub key: String,
    /// The live chat on the server, while there is one.
    pub chat_id: Option<String>,
    /// `harness:nativeId`, for resuming after the live chat is gone.
    pub session_id: Option<String>,
    pub harness_id: String,
    pub workspace_path: String,
    pub title: String,
    /// A Board room shown instead of a chat. Its chat and session ids stay null.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// A run finished while another tab was shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    /// Kept at the left of the strip, narrow, and protected from accidental closing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

/// The open tabs and the index of the shown one (`-1` for none).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TabState {
    pub tabs: Vec<Tab>,
    pub active: i64,
}

/// No open tabs: the start screen is showing.
pub fn no_tabs() -> TabState { TabState { tabs: vec![], active: -1 } }

/// A draft tab for a chat nobody has started yet. Its key is allocated on insertion.
pub fn draft_tab(harness_id: &str, workspace_path: &str) -> Tab {
    Tab { chat_id: None, session_id: None, harness_id: harness_id.into(), workspace_path: workspace_path.into(), title: "New chat".into(), key: String::new(), ..Default::default() }
}

/// Chat and session identity without the rest of the server's snapshot payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatIdentity {
    pub chat_id: Option<String>,
    pub session_id: Option<String>,
}

/// The snapshot fields a tab needs to identify and name its chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TabChatSnapshot {
    pub chat_id: Option<String>,
    pub session_id: Option<String>,
    pub harness_id: String,
    pub workspace: TabWorkspace,
    pub title: String,
}

/// The project the chat belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TabWorkspace { pub path: String }

fn from_snapshot(snapshot: &TabChatSnapshot, key: &str) -> Tab {
    Tab {
        key: key.into(),
        chat_id: snapshot.chat_id.clone(),
        session_id: snapshot.session_id.clone(),
        harness_id: snapshot.harness_id.clone(),
        workspace_path: snapshot.workspace.path.clone(),
        title: if snapshot.title.is_empty() { "New chat".into() } else { snapshot.title.clone() },
        ..Default::default()
    }
}

/// Allocate the browser's next tab id, with the wall clock supplied by the caller.
pub fn new_key(now_ms: u64, counter: &mut u64) -> String {
    let sequence = *counter;
    *counter += 1;
    format!("t{}{}", base36(now_ms as u128), base36(sequence as u128))
}

fn base36(mut value: u128) -> String {
    if value == 0 { return "0".into(); }
    let mut digits = Vec::new();
    while value > 0 {
        let digit = (value % 36) as u8;
        digits.push(if digit < 10 { (b'0' + digit) as char } else { (b'a' + digit - 10) as char });
        value /= 36;
    }
    digits.iter().rev().collect()
}

fn find_match(tabs: &[Tab], chat: &ChatIdentity) -> Option<usize> {
    tabs.iter().position(|tab| (chat.chat_id.as_ref().is_some_and(|id| tab.chat_id.as_ref() == Some(id))) || (chat.session_id.as_ref().is_some_and(|id| tab.session_id.as_ref() == Some(id))))
}

/// The tab already holding this chat or session, or `-1`.
pub fn find_tab(state: &TabState, chat: &ChatIdentity) -> i64 { find_match(&state.tabs, chat).map_or(-1, |i| i as i64) }

/// The tab already showing this room, or `-1`.
pub fn find_room_tab(state: &TabState, room_id: &str) -> i64 { state.tabs.iter().position(|tab| tab.room_id.as_deref() == Some(room_id)).map_or(-1, |i| i as i64) }

/// Optional placement inputs for `place_chat`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaceChatOptions {
    pub new_tab: bool,
    pub background: bool,
    pub for_key: Option<String>,
}

/// Put a chat on screen, or fill its intended tab without changing the shown tab in the background.
pub fn place_chat(state: &TabState, snapshot: &TabChatSnapshot, options: &PlaceChatOptions, now_ms: u64, counter: &mut u64) -> TabState {
    let base = from_snapshot(snapshot, "");
    if options.background {
        if let Some(key) = &options.for_key {
            if let Some(at) = state.tabs.iter().position(|tab| &tab.key == key) {
                let mut tabs = state.tabs.clone();
                let pinned = tabs[at].pinned;
                tabs[at] = Tab { key: key.clone(), pinned, ..base };
                return TabState { tabs, active: state.active };
            }
        }
        // A stale draft key never steals the screen or drops the newly created chat.
        let at = ((state.active + 1).max(0) as usize).max(crate::tab_order::pinned_count(&state.tabs));
        let mut tabs = state.tabs.clone();
        tabs.insert(at.min(tabs.len()), Tab { key: new_key(now_ms, counter), ..base });
        return TabState { tabs, active: state.active };
    }
    place_tab(state, &base, options.new_tab, now_ms, counter)
}

/// Put a chat or session in a tab. An existing match wins; otherwise `new_tab` opens beside the
/// shown one, and the default replaces the shown tab while retaining its key and pin.
pub fn place_tab(state: &TabState, tab: &Tab, new_tab: bool, now_ms: u64, counter: &mut u64) -> TabState {
    if let Some(existing) = find_match(&state.tabs, &ChatIdentity { chat_id: tab.chat_id.clone(), session_id: tab.session_id.clone() }) {
        let mut tabs = state.tabs.clone();
        let was = &tabs[existing];
        tabs[existing] = Tab { key: was.key.clone(), pinned: was.pinned, ..tab.clone() };
        return TabState { tabs, active: existing as i64 };
    }
    if new_tab || state.active < 0 {
        let mut tabs = state.tabs.clone();
        let at = ((state.active + 1).max(0) as usize).max(crate::tab_order::pinned_count(&state.tabs)).min(tabs.len());
        tabs.insert(at, Tab { key: new_key(now_ms, counter), ..tab.clone() });
        return TabState { tabs, active: at as i64 };
    }
    let mut tabs = state.tabs.clone();
    let Some(was) = state.tabs.get(state.active as usize) else { return state.clone(); };
    let replacement = Tab { key: was.key.clone(), pinned: was.pinned, ..tab.clone() };
    tabs[state.active as usize] = replacement;
    TabState { tabs, active: state.active }
}

/// Put a room in a tab of its own, after the shown tab and never among the pinned ones.
pub fn place_room_tab(state: &TabState, room_id: &str, title: &str, now_ms: u64, counter: &mut u64) -> TabState {
    if let Some(existing) = state.tabs.iter().position(|tab| tab.room_id.as_deref() == Some(room_id)) {
        let was = &state.tabs[existing];
        if was.title == title && state.active == existing as i64 && was.unread != Some(true) { return state.clone(); }
        let mut tabs = state.tabs.clone();
        tabs[existing] = Tab { title: title.into(), unread: None, ..was.clone() };
        return TabState { tabs, active: existing as i64 };
    }
    let at = ((state.active + 1).max(0) as usize).max(crate::tab_order::pinned_count(&state.tabs));
    let tab = Tab { key: new_key(now_ms, counter), chat_id: None, session_id: None, harness_id: String::new(), workspace_path: String::new(), title: title.into(), room_id: Some(room_id.into()), ..Default::default() };
    let mut tabs = state.tabs.clone();
    tabs.insert(at.min(tabs.len()), tab);
    TabState { tabs, active: at as i64 }
}

/// Rename room tabs from the current list; unchanged tabs stay as they were.
pub fn sync_room_titles(state: &TabState, rooms: &[(String, String)]) -> TabState {
    let mut tabs = state.tabs.clone();
    for tab in &mut tabs {
        let Some(room_id) = &tab.room_id else { continue };
        if let Some((_, name)) = rooms.iter().find(|(id, _)| id == room_id) {
            if &tab.title != name { tab.title = name.clone(); }
        }
    }
    TabState { tabs, active: state.active }
}

/// Close a tab; the shown one hands over to its right neighbour, otherwise its left.
pub fn close_tab(state: &TabState, index: i64) -> TabState {
    if index < 0 || index >= state.tabs.len() as i64 { return state.clone(); }
    let index = index as usize;
    let mut tabs = state.tabs.clone();
    tabs.remove(index);
    let active = if tabs.is_empty() { -1 } else if (index as i64) < state.active { state.active - 1 } else if index as i64 == state.active { (index as i64).min(tabs.len() as i64 - 1) } else { state.active };
    TabState { tabs, active }
}

/// The title and session fields used by `sync_tab`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TabChatUpdate {
    pub chat_id: Option<String>,
    pub session_id: Option<String>,
    pub title: String,
}

/// Keep a tab holding this chat or session in step with it, wherever it sits.
pub fn sync_tab(state: &TabState, chat: &TabChatUpdate) -> TabState {
    let Some(at) = find_match(&state.tabs, &ChatIdentity { chat_id: chat.chat_id.clone(), session_id: chat.session_id.clone() }) else { return state.clone(); };
    let tab = &state.tabs[at];
    if tab.title == chat.title && tab.session_id == chat.session_id { return state.clone(); }
    let mut tabs = state.tabs.clone();
    tabs[at] = Tab { title: chat.title.clone(), session_id: chat.session_id.clone(), ..tab.clone() };
    TabState { tabs, active: state.active }
}

/// Keep the shown tab in step with its chat, including a resumed chat's new id.
pub fn sync_active(state: &TabState, chat: Option<&TabChatSnapshot>) -> TabState {
    let Some(chat) = chat else { return state.clone(); };
    let Some(tab) = state.tabs.get(state.active.max(0) as usize).filter(|_| state.active >= 0) else { return state.clone(); };
    if tab.chat_id != chat.chat_id && !(chat.session_id.is_some() && tab.session_id == chat.session_id) { return state.clone(); }
    let next = Tab { pinned: tab.pinned, ..from_snapshot(chat, &tab.key) };
    if next.chat_id == tab.chat_id && next.session_id == tab.session_id && next.title == tab.title && tab.unread != Some(true) { return state.clone(); }
    let mut tabs = state.tabs.clone();
    tabs[state.active as usize] = next;
    TabState { tabs, active: state.active }
}

/// Mark background tabs whose runs finished.
pub fn mark_unread(state: &TabState, finished: &[String]) -> TabState {
    if finished.is_empty() { return state.clone(); }
    let mut tabs = state.tabs.clone();
    for (i, tab) in tabs.iter_mut().enumerate() {
        if i as i64 != state.active && tab.unread != Some(true) && tab.chat_id.as_ref().is_some_and(|id| finished.contains(id)) { tab.unread = Some(true); }
    }
    TabState { tabs, active: state.active }
}

/// Live chat ids with a real run in progress. A harness that is only starting is not a run.
pub fn running_chats(sessions: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for session in sessions {
        let Some(id) = session.get("liveChatId").and_then(Value::as_str).filter(|id| !id.is_empty()) else { continue };
        if matches!(session.get("status").and_then(Value::as_str), Some("running" | "stopping" | "compacting")) && !out.iter().any(|known| known == id) { out.push(id.into()); }
    }
    out
}

/// Read this device's stored tabs. Invalid shapes become no tabs; unread marks do not survive,
/// and pins are moved to the front while the shown tab is followed by identity.
pub fn load_tabs(raw: &Value) -> TabState {
    let Some(raw_tabs) = raw.get("tabs").and_then(Value::as_array) else { return no_tabs(); };
    let tabs: Vec<Tab> = raw_tabs.iter().filter(|tab| tab.get("key").and_then(Value::as_str).is_some() && tab.get("harnessId").and_then(Value::as_str).is_some() && tab.get("workspacePath").and_then(Value::as_str).is_some()).map(|tab| {
        let mut value = tab.clone();
        if let Some(object) = value.as_object_mut() {
            object.remove("unread");
            if object.get("pinned") != Some(&Value::Bool(true)) { object.remove("pinned"); }
            if !object.get("title").is_some_and(Value::is_string) { object.insert("title".into(), Value::String("Chat".into())); }
        }
        serde_json::from_value(value).unwrap_or_default()
    }).collect();
    let raw_active = raw.get("active").and_then(Value::as_i64).filter(|at| *at >= 0 && (*at as usize) < tabs.len());
    let active = raw_active.unwrap_or(if tabs.is_empty() { -1 } else { 0 });
    let shown = tabs.get(active.max(0) as usize).map(|tab| tab.key.clone());
    let tabs = crate::tab_order::keep_groups(&tabs);
    TabState { active: shown.and_then(|key| tabs.iter().position(|tab| tab.key == key)).map_or(active, |at| at as i64), tabs }
}

/// The JSON to persist for a tab state. Drafts with no session cannot return; their tabs are stored
/// as in the browser, and the resume path decides whether they can be reopened. Unread marks go away.
pub fn save_tabs(state: &TabState) -> Value {
    let tabs: Vec<Value> = state.tabs.iter().map(|tab| {
        let mut value = serde_json::to_value(tab).unwrap_or_else(|_| serde_json::json!({}));
        // A Tab with a key is an inserted open tab. A draft has no key only before insertion.
        if value.get("key").and_then(Value::as_str) == Some("") { value.as_object_mut().map(|object| object.remove("key")); }
        if let Some(object) = value.as_object_mut() {
            object.remove("unread");
            if object.get("pinned") == Some(&Value::Null) { object.remove("pinned"); }
        }
        value
    }).collect();
    serde_json::json!({ "tabs": tabs, "active": state.active })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot(id: &str, session: Option<&str>, title: &str) -> TabChatSnapshot {
        TabChatSnapshot { chat_id: Some(id.into()), session_id: session.map(Into::into), harness_id: "fake".into(), workspace: TabWorkspace { path: "/p".into() }, title: title.into() }
    }
    fn identity(id: &str) -> ChatIdentity { ChatIdentity { chat_id: Some(id.into()), session_id: Some(format!("fake:{id}")) } }
    fn ids(state: &TabState) -> Vec<Option<String>> { state.tabs.iter().map(|tab| tab.chat_id.clone()).collect() }

    #[test]
    fn opens_and_reuses_chat_tabs() {
        let mut counter = 0;
        let mut state = place_chat(&no_tabs(), &snapshot("a", Some("fake:a"), "a"), &Default::default(), 1, &mut counter);
        state = place_chat(&state, &snapshot("b", Some("fake:b"), "b"), &PlaceChatOptions { new_tab: true, ..Default::default() }, 2, &mut counter);
        assert_eq!(ids(&state), vec![Some("a".into()), Some("b".into())]);
        let key = state.tabs[0].key.clone();
        state = place_chat(&state, &snapshot("a2", Some("fake:a"), "a2"), &Default::default(), 3, &mut counter);
        assert_eq!((state.active, state.tabs[0].key.as_str()), (0, key.as_str()));
        assert_eq!(find_tab(&state, &identity("a2")), 0);
        assert_eq!(find_tab(&state, &ChatIdentity::default()), -1);
    }

    #[test]
    fn background_creation_fills_its_draft_or_sits_beside_the_shown_tab() {
        let mut counter = 0;
        let mut tabs = vec![draft_tab("fake", "/p"), draft_tab("fake", "/p")];
        tabs[1].key = "draft".into();
        let state = TabState { tabs, active: 1 };
        let key = "draft".to_string();
        let next = place_chat(&state, &snapshot("new", Some("fake:new"), "Named"), &PlaceChatOptions { background: true, for_key: Some(key), ..Default::default() }, 4, &mut counter);
        assert_eq!(next.active, 1);
        assert_eq!(next.tabs[1].title, "Named");
        let beside = place_chat(&state, &snapshot("new2", Some("fake:new2"), "Other"), &PlaceChatOptions { background: true, ..Default::default() }, 5, &mut counter);
        assert_eq!(beside.active, 1);
        assert_eq!(beside.tabs.len(), 3);
    }

    #[test]
    fn closing_hands_over_right_then_left() {
        let tabs = vec!["a", "b", "c"].into_iter().map(|key| Tab { key: key.into(), ..Default::default() }).collect();
        let state = TabState { tabs, active: 1 };
        assert_eq!(close_tab(&state, 1).tabs[1].key, "c");
        assert_eq!(close_tab(&state, 1).active, 1);
        assert_eq!(close_tab(&TabState { active: 2, ..state.clone() }, 2).active, 1);
        assert_eq!(close_tab(&state, 99), state);
        assert_eq!(close_tab(&TabState { tabs: vec![state.tabs[0].clone()], active: 0 }, 0), no_tabs());
    }

    #[test]
    fn syncs_titles_and_unread_marks_without_touching_the_shown_chat() {
        let mut counter = 0;
        let mut state = place_chat(&no_tabs(), &snapshot("a", None, "New chat"), &Default::default(), 1, &mut counter);
        state = place_chat(&state, &snapshot("b", Some("fake:b"), "b"), &PlaceChatOptions { new_tab: true, ..Default::default() }, 2, &mut counter);
        let named = sync_tab(&state, &TabChatUpdate { chat_id: Some("a".into()), session_id: Some("fake:a".into()), title: "Fix".into() });
        assert_eq!(named.tabs[0].title, "Fix");
        assert_eq!(named.active, state.active);
        let marked = mark_unread(&state, &["a".into(), "b".into()]);
        assert_eq!(marked.tabs.iter().map(|tab| tab.unread).collect::<Vec<_>>(), vec![Some(true), None]);
        assert_eq!(place_chat(&marked, &snapshot("a", Some("fake:a"), "a"), &Default::default(), 3, &mut counter).tabs[0].unread, None);
        assert_eq!(sync_active(&named, Some(&snapshot("a", Some("fake:a"), "Fix"))), named);
    }

    #[test]
    fn restores_pins_and_drops_unread_and_bad_titles() {
        let raw = json!({"tabs": [
            {"key":"a", "chatId":null, "sessionId":null, "harnessId":"fake", "workspacePath":"/p", "title":null, "unread":true},
            {"key":"b", "chatId":null, "sessionId":null, "harnessId":"fake", "workspacePath":"/p", "title":"B", "pinned":true}
        ], "active":0});
        let state = load_tabs(&raw);
        assert_eq!(state.tabs.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!(state.active, 1);
        assert_eq!(state.tabs[1].title, "Chat");
        assert_eq!(state.tabs[1].unread, None);
        assert!(save_tabs(&state)["tabs"][0].get("unread").is_none());
        assert_eq!(load_tabs(&Value::Null), no_tabs());
    }

    #[test]
    fn only_real_runs_count() {
        let sessions = json!([{"liveChatId":"a","status":"running"},{"liveChatId":"b","status":"starting"},{"liveChatId":"c","status":"compacting"},{"status":"running"},{"liveChatId":"d","status":"idle"}]);
        assert_eq!(running_chats(sessions.as_array().unwrap()), ["a", "c"]);
    }
}
