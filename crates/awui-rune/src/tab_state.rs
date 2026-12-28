
//! Retain each open chat's live reader and metadata per stable native session id.
//! The harness owns run lifetimes; closing a tab drops only this client's stream.
use awui_view::{open_chats, session::Session, session_groups::ProjectSession, tab_order, tabs::{self, Tab}};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn canonical(session: &Session) -> String {
    session.value.get("sessionId").and_then(Value::as_str).unwrap_or(session.chat_id.as_str()).into()
}
fn id(tab: &Tab) -> Option<&str> { tab.session_id.as_deref().or(tab.chat_id.as_deref()) }
fn raw_id(tab: &Tab) -> Option<&str> { tab.session_id.as_deref() }fn snapshot(session: &Session) -> Tab {
    Tab {
        key: String::new(),
        chat_id: Some(session.chat_id.clone()),
        session_id: session.value.get("sessionId").and_then(Value::as_str).map(str::to_string),
        harness_id: session.value.get("harnessId").and_then(Value::as_str).unwrap_or_default().to_string(),
        workspace_path: session.value.pointer("/workspace/path").and_then(Value::as_str).unwrap_or_default().to_string(),
        title: session.value.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or("New chat").into(),
        pinned: None, unread: None, room_id: None,
    }
}

/// A saved tab's one native session, checked against the server's listing: what a worker needs to open it.
pub(crate) struct NativeOpen { native: String, harness_id: String, workspace_path: String, workspace_id: String, live_chat: Option<String> }

impl NativeOpen {
    pub(crate) fn of(tab: &Tab, overview: &[ProjectSession]) -> Result<NativeOpen, String> {
        let Some(native) = tab.session_id.clone() else { return Err("That session has no native identity.".into()) };
        let Some(project) = overview.iter().find(|project| project.id == native) else { return Err("The saved session's workspace is not available.".into()) };
        if project.computer.is_some() || project.handover == Some(true) {
            return Err("A linked-computer or handed-over session must be opened from its host.".into());
        }
        if project.harness_id != tab.harness_id {
            return Err("The saved harness no longer matches this session.".into());
        }
        Ok(NativeOpen { native, harness_id: tab.harness_id.clone(), workspace_path: tab.workspace_path.clone(), workspace_id: project.workspace_id.clone(), live_chat: project.live_chat_id.clone() })
    }

    /// Blocks while the harness starts: never on the window's own thread.
    pub(crate) fn open(&self, base: &str) -> Result<Session, String> {
        let opened = match self.live_chat.as_deref() {
            Some(chat) => Session::open(base, chat),
            None => Session::resume(base, &self.harness_id, &self.workspace_id, &self.native),
        }?;
        if canonical(&opened) != self.native
            || opened.value.get("harnessId").and_then(Value::as_str) != Some(self.harness_id.as_str())
            || opened.value.pointer("/workspace/path").and_then(Value::as_str) != Some(self.workspace_path.as_str())
        {
            return Err("The harness returned a different session or project.".into());
        }
        Ok(opened)
    }
}

#[derive(Default)]
pub(crate) struct TabLifecycle {
    pub state: tabs::TabState,
    readers: BTreeMap<String, Session>,
    pending_drafts: BTreeMap<String, String>,
    /// The draft tabs, by key, that hold something unsent: another chat opens beside one, never in its place.
    unsent: BTreeSet<String>,
    closed: Vec<Closed>,
    used: u64,
}

/// A closed tab that can be brought back. A draft exists nowhere else, so its words wait here with it.
struct Closed { tab: Tab, words: String }

impl TabLifecycle {
    pub fn has_sessions(&self) -> bool { !self.readers.is_empty() }
    /// The retained reader for a native session, when this client still holds its stream.
    pub(crate) fn reader(&self, native: &str) -> Option<&Session> { self.readers.get(native) }
    /// Mark background tabs whose runs just finished (the web's `markUnread`): the shown tab never wears one.
    pub fn mark_finished(&mut self, finished_native: &[String]) {
        if finished_native.is_empty() { return; }
        let active = self.state.active;
        for (i, tab) in self.state.tabs.iter_mut().enumerate() {
            if i as i64 == active || tab.unread == Some(true) { continue; }
            if tab.session_id.as_ref().is_some_and(|id| finished_native.contains(id)) || tab.chat_id.as_ref().is_some_and(|id| finished_native.contains(id)) {
                tab.unread = Some(true);
            }
        }
    }
    /// Showing a tab takes its finished-while-away mark off (the web clears it on activation).
    pub fn clear_unread(&mut self, index: usize) {
        if let Some(tab) = self.state.tabs.get_mut(index) { tab.unread = None; }
    }
    pub fn active_index(&self) -> usize { self.state.active.max(0) as usize }
    pub fn index_of(&self, native: &str) -> Option<usize> { self.state.tabs.iter().position(|tab| id(tab) == Some(native)) }
    pub fn current_id(&self) -> Option<String> { self.state.tabs.get(self.active_index()).and_then(id).map(ToOwned::to_owned) }

    pub fn tab_is_draft(&self, index: usize) -> bool {
        self.state.tabs.get(index).is_some_and(|tab| id(tab).is_none() && tab.room_id.is_none())
    }

    pub fn select_room(&mut self, room_id: &str, title: &str) {
        self.state = tabs::place_room_tab(&self.state, room_id, title, crate::wall_ms() as u64, &mut self.used);
    }

    pub fn room_named(&mut self, id: &str, name: &str) {
        self.state = tabs::sync_room_titles(&self.state, &[(id.to_string(), name.to_string())]);
    }

    /// A start tab uses the shared model too, so it cannot be erased by the next overview update.
    pub fn new_draft(&mut self, harness: &str, workspace: &str) {
        self.state = tabs::place_tab(&self.state, &tabs::draft_tab(harness, workspace), true, crate::wall_ms() as u64, &mut self.used);
    }

    /// Empty-start-tab text uses a draft key (not a session id). It remains local to this tab.
    pub fn stash_draft(&self, key: &str, draft: &str, prefs: &mut crate::prefs::Prefs) {
        if !key.is_empty() { prefs.set_tab_draft(key, if draft.is_empty() { None } else { Some(draft) }); }
    }

    /// Name a draft tab after its words, and note whether it holds anything (a picture counts, and has no name).
    pub fn name_draft(&mut self, key: &str, text: &str, attached: bool) {
        let Some(tab) = self.state.tabs.iter_mut().find(|tab| tab.key == key && open_chats::is_draft(tab)) else { return };
        tab.title = open_chats::draft_title(text);
        if attached || !text.trim().is_empty() { self.unsent.insert(key.into()); } else { self.unsent.remove(key); }
    }

    pub fn select_index(&mut self, index: usize) {
        if index < self.state.tabs.len() { self.state.active = index as i64; }
    }

    /// A live event can supply the native ID after the provisional chat reader was opened.
    /// Sync only that already-known record; never grow a tab or another stream during polling.
    pub fn sync_current(&mut self, session: &Session) {
        let incoming = snapshot(session);
        self.state = tabs::sync_tab(&self.state, &tabs::TabChatUpdate { chat_id: incoming.chat_id, session_id: incoming.session_id, title: incoming.title });
    }

    /// Respect the server's latest native identity while retaining the tab's stable visual order.
    fn register(&mut self, session: &Session) {
        let incoming = snapshot(session);
        // A provisional live-chat key is never sufficient to discard the native identity that later arrives.
        let at = self.state.tabs.iter().position(|tab| {
            incoming.session_id.as_ref().is_some_and(|native| tab.session_id.as_ref() == Some(native))
                || incoming.chat_id == tab.chat_id
        });
        if let Some(at) = at {
            let old = self.state.tabs[at].clone();
            self.state.tabs[at] = Tab {
                key: old.key,
                pinned: old.pinned,
                unread: old.unread,
                session_id: old.session_id.or(incoming.session_id.clone()),
                ..incoming
            };
            if self.state.active < 0 || self.state.tabs.get(self.state.active as usize).is_none() {
                self.state.active = at as i64;
            }
            return;
        }
        // A start tab becomes its first chat. Every other distinct native session keeps its own tab,
        // so placing it beside the old one never strands the retained reader behind a replaced identity.
        let new_tab = !self.tab_is_draft(self.active_index()) || self.state.tabs.get(self.active_index()).is_some_and(|tab| self.unsent.contains(&tab.key));
        self.state = tabs::place_tab(&self.state, &incoming, new_tab, crate::wall_ms() as u64, &mut self.used);
    }

    /// Change the kept draft of a tab that is not on screen, by the key its composer saves under
    /// (`composer_ui::draft_key`). `false` when no open tab has that key.
    pub fn edit_draft(&mut self, key: &str, prefs: &mut crate::prefs::Prefs, edit: impl FnOnce(&str) -> String) -> bool {
        let Some(tab) = self.state.tabs.iter().find(|tab| id(tab).unwrap_or(&tab.key) == key) else { return false };
        let chat = id(tab).is_some();
        let text = edit(&self.pending_drafts.get(key).cloned().or_else(|| prefs.tab_draft(key)).unwrap_or_default());
        prefs.set_tab_draft(key, Some(&text));
        if chat { self.pending_drafts.insert(key.to_string(), text); }
        true
    }

    pub fn capture(&mut self, mut session: Session, draft: &str) {
            self.rekey_readers();
            let native = canonical(&session);
            if native.is_empty() { return; }
            self.pending_drafts.insert(native.clone(), draft.into());
            self.register(&session);
            // A background tab keeps its record and cursor but no live SSE thread.
            session.pause();
            self.readers.insert(native, session);
        }

    /// Consume one returned channel after the real header/API handshake and foreground it.
    /// Use its native id rather than a stale title or whichever harness is currently selected.
    pub fn adopt(&mut self, session: Session) -> Session {
        let native = canonical(&session);
        self.register(&session);
        if native.is_empty() { return session; }
        self.readers.insert(native.clone(), session);
        self.select(&native).expect("session present in owner after adoption")
    }

    /// Return an already-retained reader: no `Session::resume` for a currently attached chat.
    pub fn select(&mut self, native: &str) -> Option<Session> {
            self.rekey_readers();
            let at = self.index_of(native)?;
            self.state.active = at as i64;
            let chat_key = self.state.tabs.get(at).and_then(|tab| tab.chat_id.clone());
            let mut session = self.readers.remove(native).or_else(|| chat_key.and_then(|key| self.readers.remove(&key)))?;
            // Foregrounding resumes the stream from its cursor (a replay, or a fresh snapshot).
            session.unpause();
            Some(session)
    }

    /// A tab behind the open one, by its chat.
    pub(crate) fn reader_of(&mut self, chat_id: &str) -> Option<&mut Session> { self.readers.values_mut().find(|session| session.chat_id == chat_id) }

    /// Whether an open tab still holds this chat's reader.
    pub(crate) fn holds_chat(&self, chat_id: &str) -> bool { self.readers.values().any(|session| session.chat_id == chat_id) }

    /// A reopened tab whose session would not open goes back to history, and the tab shown before it takes the screen.
    pub(crate) fn abandon(&mut self, shown: Option<&str>, reopened: bool) {
        if reopened && let Some(at) = usize::try_from(self.state.active).ok().filter(|at| *at < self.state.tabs.len()) {
            let tab = self.state.tabs.remove(at);
            self.keep_closed(tab, String::new());
        }
        self.state.active = shown.and_then(|key| self.state.tabs.iter().position(|tab| tab.key == key)).map_or(
            self.state.active.clamp(-1, self.state.tabs.len() as i64 - 1),
            |at| at as i64,
        );
    }

    pub fn take_current(&mut self) -> Option<Session> {
            self.rekey_readers();
            let native = self.current_id()?;
            let mut session = self.readers.remove(&native)?;
            session.unpause();
            Some(session)
    }
    pub fn take_draft(&self, native: &str) -> Option<String> { self.pending_drafts.get(native).cloned() }
    fn rekey_readers(&mut self) {
        let moved: Vec<(String, String)> = self.readers.iter().filter_map(|(key, session)| {
            session.value.get("sessionId").and_then(Value::as_str).filter(|native| *native != key).map(|native| (key.to_string(), native.to_string()))
        }).collect();
        for (old_key, native) in moved {
            if let Some(reader) = self.readers.remove(&old_key) {
                self.readers.entry(native.clone()).or_insert(reader);
            }
            if let Some(draft) = self.pending_drafts.remove(&old_key) {
                self.pending_drafts.entry(native).or_insert(draft);
            }
        }
    }
    pub fn drain(&mut self, foreground: Option<&str>) -> bool {
                let changed = self.readers.iter_mut().filter(|(native, _)| foreground != Some(native.as_str())).fold(false, |updated, (_, reader)| crate::performance::drain(reader) || updated);
                self.rekey_readers();
                changed
    }

    pub fn close(&mut self, index: usize) -> Option<Tab> {
        let tab = self.state.tabs.get(index)?.clone();
        if tab.pinned == Some(true) { return None; }
        if let Some(native) = id(&tab) {
            self.readers.remove(native);
            self.pending_drafts.remove(native);
        }
        self.state = tabs::close_tab(&self.state, index as i64);
        self.unsent.remove(&tab.key);
        // Metadata survives only for explicit reopen; the closed reader stays dropped. A draft is kept by `keep_closed`,
        // with its words, when it had any.
        if tab.session_id.is_some() { self.keep_closed(tab.clone(), String::new()); }
        Some(tab)
    }

    /// Remember a closed tab for Reopen: the last ten.
    pub fn keep_closed(&mut self, tab: Tab, words: String) {
        self.closed.push(Closed { tab, words });
        if self.closed.len() > 10 { self.closed.remove(0); }
    }

    pub fn has_closed_tab(&self) -> bool { !self.closed.is_empty() }

    /// Whether a notice's Reopen or Undo still has its tab to bring back.
    pub fn is_closed(&self, key: &str) -> bool { self.closed.iter().any(|closed| closed.tab.key == key) }

    #[cfg(test)]
    pub fn reopen(&mut self) -> Option<usize> { self.reopen_tab(None).map(|(at, _)| at) }

    /// Bring back a closed tab, the newest or the one named, and the words a draft had.
    pub fn reopen_tab(&mut self, key: Option<&str>) -> Option<(usize, String)> {
        let from = match key {
            Some(key) => self.closed.iter().position(|closed| closed.tab.key == key)?,
            None => self.closed.len().checked_sub(1)?,
        };
        let Closed { mut tab, words } = self.closed.remove(from);
        tab.pinned = None;
        if let Some(native) = tab.session_id.as_deref() {
            if let Some(at) = self.index_of(native) {
                self.state.active = at as i64;
                return Some((at, words));
            }
        }
        let pins = self.state.tabs.iter().filter(|tab| tab.pinned == Some(true)).count();
        let at = (self.active_index() + 1).max(pins).min(self.state.tabs.len());
        self.state.tabs.insert(at, tab);
        self.state.active = at as i64;
        Some((at, words))
    }
    pub fn pin(&mut self, index: usize) {
        let pinned = self.state.tabs.get(index).is_some_and(|tab| tab.pinned == Some(true));
        self.state = tab_order::set_pinned(&self.state, index as i64, !pinned);
    }
    pub fn moved(&mut self, index: usize, direction: i32) {
        self.state = tab_order::move_tab(&self.state, index as i64, index as i64 + direction as i64);
    }
    /// A drag's drop: the tab at `from` goes to `to`, kept inside its pinned or unpinned group by the shared model.
    pub fn move_to(&mut self, from: usize, to: usize) {
        self.state = tab_order::move_tab(&self.state, from as i64, to as i64);
    }
    pub fn save(&self, prefs: &mut crate::prefs::Prefs) {
        prefs.keep_tabs(tabs::save_tabs(&self.state), self.current_id().as_deref());
        for (native, draft) in &self.pending_drafts {
            prefs.type_tab_draft(native, Some(draft));
        }
    }

    /// Restore each saved harness/workspace or live chat: arbitrary default harness choices
    /// never silently replace the session identity that tab actually belongs to.
    pub fn restore(&mut self, saved: tabs::TabState, overview: &[ProjectSession], base: &str, prefs: &crate::prefs::Prefs) {
        for tab in &saved.tabs {
            if open_chats::is_draft(tab) && prefs.tab_draft(&tab.key).is_some() { self.unsent.insert(tab.key.clone()); }
            let Some(raw) = raw_id(tab) else { continue };
            if let Some(text) = prefs.tab_draft(raw) { self.pending_drafts.insert(raw.to_string(), text); }
            if self.readers.contains_key(raw) { continue; }
            let Some(project) = overview.iter().find(|row| row.id == raw && row.computer.is_none() && row.handover != Some(true)) else { continue };
            if project.harness_id != tab.harness_id { continue; }
            let opened = match &project.live_chat_id {
                Some(chat_id) => Session::open(base, chat_id),
                None => continue,
            };
            let Ok(session) = opened else {
                continue;
            };
            if canonical(&session) != raw
                || session.value.get("harnessId").and_then(Value::as_str) != Some(tab.harness_id.as_str())
                || session.value.pointer("/workspace/path").and_then(Value::as_str) != Some(tab.workspace_path.as_str())
            {
                continue;
            }
            // Restored tabs sit in the background: keep the record and cursor, no live stream.
            let mut session = session;
            session.pause();
            self.readers.insert(raw.to_string(), session);
        }
        self.state = saved;
        self.state.active = if self.state.tabs.is_empty() { -1 } else {
            let wanted = self.state.active.clamp(0, self.state.tabs.len().saturating_sub(1) as i64) as usize;
            if self.state.tabs.get(wanted).is_some_and(|tab| self.unsent.contains(&tab.key) || raw_id(tab).is_some_and(|native| self.readers.contains_key(native))) { wanted as i64 }
            else if let Some(at) = self.state.tabs.iter().position(|tab| raw_id(tab).is_some_and(|native| self.readers.contains_key(native))) { at as i64 }
            else { wanted as i64 }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    
    fn request(socket: &mut std::net::TcpStream) -> String {
        socket.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
        let mut input = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let count = std::io::Read::read(socket, &mut buffer).unwrap();
            assert!(count > 0);
            input.extend_from_slice(&buffer[..count]);
            let Some(at) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
            let length = String::from_utf8_lossy(&input[..at]).lines().find_map(|line| line.strip_prefix("Content-Length:").or_else(|| line.strip_prefix("content-length:"))).map_or(0, |value| value.trim().parse::<usize>().unwrap());
            if input.len() < at + length { continue; }
            break String::from_utf8_lossy(&input[..at + length]).to_string();
        }
    }

    fn reply(socket: &mut std::net::TcpStream, value: Value) {
        let body = value.to_string();
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    }
    fn session(native: &str, harness: &str, workspace: &str) -> Session {
        Session::recorded("http://localhost:1", native, json!({ "sessionId":native, "harnessId":harness, "workspace":{"path":workspace}, "title":"native name" }))
    }
    /// One whole chat snapshot the way the real server answers a resume POST and its follow-up GET.
    fn chat_snapshot(chat_id: &str, native: &str, harness: &str, workspace_id: &str, path: &str) -> Value {
        json!({
            "chatId": chat_id, "harnessId": harness, "sessionId": native,
            "workspace": { "id": workspace_id, "path": path, "name": "restore test" },
            "title": "restored native session", "status": "running", "runStartedAt": null,
            "config": {}, "capabilities": {}, "items": [], "pending": []
        })
    }

    #[test]
    fn adoption_and_switching_preserve_provenance_and_background_readers() {
        let mut owner = TabLifecycle::default();
        owner.capture(session("fake-b:session-b", "fake-b", "/tmp/work-b"), "unfinished B");
        let a = owner.adopt(session("fake:session-a", "fake", "/tmp/work-a"));
        assert_eq!(a.value["harnessId"], "fake");
        owner.capture(a, "draft A");
        let b = owner.select("fake-b:session-b").expect("retained B reader");
        assert_eq!(b.value["harnessId"], "fake-b");
        assert_eq!(b.value["workspace"]["path"], "/tmp/work-b");
        assert_eq!(owner.take_draft("fake-b:session-b").as_deref(), Some("unfinished B"));
        assert!(owner.readers.contains_key("fake:session-a"), "other native readers remain live when B takes the screen");
        owner.close(0);
        let other = owner.take_current().expect("closing B selects retained A");
        assert_eq!(canonical(&other), "fake:session-a");
        assert_eq!(other.value["harnessId"], "fake");
        assert_eq!(other.value["workspace"]["path"], "/tmp/work-a");
    }

    #[test]
    fn persisted_native_restore_keeps_exact_harness_workspace_and_drafts() {
        let dir = std::env::temp_dir().join(format!("awui-tab-restore-test-{}-persisted_native_restore_keeps_exact_harness_workspace_and_drafts", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let work_a = dir.join("work-a").to_str().unwrap().to_string();
        let work_b = dir.join("work-b").to_str().unwrap().to_string();
        let prefs_path = dir.join("prefs.json");

        // Run one: two native tabs with distinct harnesses, workspace ids and filesystem paths
        // capture their drafts, folds and reading offsets into a file-backed store of their own.
        let mut writer = TabLifecycle::default();
        writer.capture(session("fake:session-a", "fake", &work_a), "draft A persists");
        writer.capture(session("fake-b:session-b", "fake-b", &work_b), "draft B persists");
        let mut prefs = crate::prefs::Prefs::at(prefs_path.clone());
        prefs.set_tab_folds("fake:session-a", &["request".to_string(), "thought".to_string()]);
        prefs.set_tab_scroll("fake:session-a", Some(120.5));
        prefs.set_tab_folds("fake-b:session-b", &["diff".to_string()]);
        prefs.set_tab_scroll("fake-b:session-b", Some(48.0));
        writer.save(&mut prefs);
        prefs.flush();
        assert_eq!(prefs.saved_tab().as_deref(), Some("fake-b:session-b"), "save records the shown native tab");
        drop(writer);

        // Run two: the saved tab state reloads from that file before any live chat exists again.
        let reloaded = crate::prefs::Prefs::at(prefs_path);
        let saved = tabs::load_tabs(&reloaded.value("tabs"));
        assert_eq!(saved.tabs.len(), 2, "the saved tab state must survive the prefs round trip; the reloaded prefs held tabs = {:?}", reloaded.value("tabs"));
        let tab_a = saved.tabs.iter().find(|tab| tab.session_id.as_deref() == Some("fake:session-a")).expect("the saved first native tab");
        assert_eq!(tab_a.harness_id, "fake");
        assert_eq!(tab_a.workspace_path, work_a);
        let tab_b = saved.tabs.iter().find(|tab| tab.session_id.as_deref() == Some("fake-b:session-b")).expect("the saved second native tab");
        assert_eq!(tab_b.harness_id, "fake-b");
        assert_eq!(tab_b.workspace_path, work_b);
        assert_eq!(reloaded.saved_tab().as_deref(), Some("fake-b:session-b"));
        assert_eq!(reloaded.tab_draft("fake:session-a").as_deref(), Some("draft A persists"));
        assert_eq!(reloaded.tab_folds("fake:session-a"), vec!["request", "thought"]);
        assert_eq!(reloaded.tab_scroll("fake:session-a"), Some(120.5));

        // A local server answers the two resume POSTs and their follow-up snapshot GETs, and
        // accepts the sessions' background event streams separately without serving them again.
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let snap_a = chat_snapshot("chat-a-restore", "fake:session-a", "fake", "ws-aaa", &work_a);
        let snap_b = chat_snapshot("chat-b-restore", "fake-b:session-b", "fake-b", "ws-bbb", &work_b);
        enum Served { Resume { harness: String, workspace: String, session: String }, Chat(String) }
        let (tx, rx) = std::sync::mpsc::channel::<Served>();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        struct StopOnDrop(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for StopOnDrop { fn drop(&mut self) { self.0.store(true, std::sync::atomic::Ordering::Relaxed); } }
        let _stop_on_drop = StopOnDrop(stop.clone());
        let worker_stop = stop.clone();
        let worker = std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let mut held = Vec::new();
            while !worker_stop.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket.set_nonblocking(false).unwrap();
                        let text = request(&mut socket);
                        let head = text.lines().next().unwrap_or_default().to_string();
                        if head.starts_with("POST /api/chats/resume ") {
                            let body: Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap_or(Value::Null);
                            let harness = body.get("harnessId").and_then(Value::as_str).unwrap_or_default().to_string();
                            tx.send(Served::Resume {
                                harness: harness.clone(),
                                workspace: body.get("workspaceId").and_then(Value::as_str).unwrap_or_default().to_string(),
                                session: body.get("sessionId").and_then(Value::as_str).unwrap_or_default().to_string(),
                            }).unwrap();
                            reply(&mut socket, if harness == "fake" { snap_a.clone() } else { snap_b.clone() });
                        } else if let Some(rest) = head.strip_prefix("GET /api/chats/") {
                            let path = rest.split(' ').next().unwrap_or_default();
                            if path.ends_with("/events") {
                                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nretry: 2000\n\n").unwrap();
                                held.push(socket);
                            } else {
                                tx.send(Served::Chat(path.to_string())).unwrap();
                                reply(&mut socket, if path == "chat-a-restore" { snap_a.clone() } else { snap_b.clone() });
                            }
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
        });

        // Only an actually-live saved chat autoattaches. The cold record is retained, not resurrected at boot.
        let overview = vec![
            ProjectSession { id: "fake:session-a".into(), harness_id: "fake".into(), workspace_id: "ws-aaa".into(), live_chat_id: Some("chat-a-restore".into()), ..Default::default() },
            ProjectSession { id: "fake-b:session-b".into(), harness_id: "fake-b".into(), workspace_id: "ws-bbb".into(), ..Default::default() },
        ];
        let mut owner = TabLifecycle::default();
        owner.restore(saved.clone(), &overview, &base, &reloaded);

        let mut resumes: Vec<(String, String, String)> = Vec::new();
        let mut chats: Vec<String> = Vec::new();
        while chats.len() < 1 {
            match rx.recv_timeout(std::time::Duration::from_secs(1)) {
                Ok(Served::Resume { harness, workspace, session }) => resumes.push((harness, workspace, session)),
                Ok(Served::Chat(chat_id)) => chats.push(chat_id),
                Err(_) => break,
            }
        }
        assert_eq!(chats, vec!["chat-a-restore"], "only the live saved session is fetched at startup: {resumes:?} {chats:?}");
        assert!(resumes.is_empty(), "startup must not send a resume intent for cold saved tabs: {resumes:?}");
        assert_eq!(owner.readers.len(), 1, "only A becomes a live native channel on startup");
        assert_eq!(owner.state.tabs.len(), 2, "cold B's native record stays retained for explicit selection");
        assert_eq!(owner.take_draft("fake-b:session-b").as_deref(), Some("draft B persists"));

        // Explicit selection resumes only B, at its actual workspace ID, not A's harness or a path.
        let record_b = saved.tabs.iter().find(|tab| tab.session_id.as_deref() == Some("fake-b:session-b")).cloned().expect("saved native B");
        let from_a = owner.select("fake:session-a").expect("A's retained channel");
        owner.capture(from_a, "draft A persists");
        let b = NativeOpen::of(&record_b, &overview).and_then(|open| open.open(&base)).expect("explicitly resume cold B");
        let b = owner.adopt(b);
        assert_eq!(canonical(&b), "fake-b:session-b");
        assert_eq!(b.value["harnessId"], "fake-b");
        assert_eq!(b.value["workspace"]["id"], "ws-bbb");
        assert_eq!(b.value["workspace"]["path"], work_b.as_str());
        owner.capture(b, "draft B persists");

        while resumes.len() < 1 || chats.len() < 2 {
            match rx.recv_timeout(std::time::Duration::from_secs(1)) {
                Ok(Served::Resume { harness, workspace, session }) => resumes.push((harness, workspace, session)),
                Ok(Served::Chat(chat_id)) => chats.push(chat_id),
                Err(_) => panic!("the explicit cold-B resume did not complete: {resumes:?} {chats:?}"),
            }
        }
        assert_eq!(resumes, vec![("fake-b".into(), "ws-bbb".into(), "fake-b:session-b".into())]);
        assert_eq!(chats, vec!["chat-a-restore", "chat-b-restore"]);

        // One viewer closes. A later deliberate reopen resumes exactly that native ID, with no
        // additional HTTP work on B's retained channel. Cached reuse keeps a single reader per native session.
        let at_a = owner.index_of("fake:session-a").expect("A remains visible");
        let before_reopen_b = owner.index_of("fake-b:session-b").expect("B remains open");
        assert_eq!(owner.state.tabs[before_reopen_b].workspace_path, work_b);
        let retired = owner.close(at_a).expect("close A's viewer");
        assert_eq!(retired.session_id.as_deref(), Some("fake:session-a"));
        assert!(!owner.readers.contains_key("fake:session-a"));
        assert!(owner.readers.contains_key("fake-b:session-b"));
        let at_a = owner.reopen().expect("A's record is in history");
        let a = NativeOpen::of(&owner.state.tabs[at_a], &overview).and_then(|open| open.open(&base)).expect("deliberately reopen exactly A");
        let a = owner.adopt(a);
        assert_eq!(canonical(&a), "fake:session-a");
        assert_eq!(a.value["harnessId"], "fake");
        assert_eq!(a.value["workspace"]["id"], "ws-aaa");
        assert_eq!(a.value["workspace"]["path"], work_a.as_str());
        owner.capture(a, "draft A reopened");
        while resumes.len() < 1 || chats.len() < 3 {
            match rx.recv_timeout(std::time::Duration::from_secs(1)) {
                Ok(Served::Resume { harness, workspace, session }) => resumes.push((harness, workspace, session)),
                Ok(Served::Chat(chat_id)) => chats.push(chat_id),
                Err(_) => panic!("reopening A did not complete: {resumes:?} {chats:?}"),
            }
        }
        resumes.sort();
        chats.sort();
        assert_eq!(resumes, vec![("fake-b".into(), "ws-bbb".into(), "fake-b:session-b".into())]);
        assert_eq!(chats, vec!["chat-a-restore", "chat-a-restore", "chat-b-restore"]);
        assert!(!owner.has_closed_tab());
        assert!(owner.readers.contains_key("fake-b:session-b"), "B's channel stayed retained during A's reopen");
        let selected_b = owner.select("fake-b:session-b").expect("B reuses its already retained reader");
        assert_eq!(canonical(&selected_b), "fake-b:session-b");
        assert_eq!(owner.take_draft("fake-b:session-b").as_deref(), Some("draft B persists"));

        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        worker.join().unwrap();
        let mut unexpected = 0;
        while rx.try_recv().is_ok() { unexpected += 1; }
        assert_eq!(unexpected, 0, "no resume or chat GET follows the restore: {unexpected} unexpected requests");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
