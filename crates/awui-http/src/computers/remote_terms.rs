//! Native remote-terminal proxy. A caller chooses only a linked computer, target folder, and grid.
//! Target replay and live frames use the same SSE shapes as ordinary local terminals.
use std::{collections::HashMap, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}};

use awui_link::protocol::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{app::{AppState, error_response}, terminal::TerminalEvent};
use super::{ComputerError, Computers};
use axum::response::{IntoResponse, Response};

#[derive(Clone)]
pub(crate) struct RemoteTerminal {
    pub id: String,
    pub computer: String,
    pub target_id: String,
    pub viewer: String,
    seq: Arc<Mutex<u64>>,
    identity: Arc<()>,
    pub opened_at: i64,
}

impl RemoteTerminal {
    pub fn new(computer: String, target: String, opened_at: i64) -> Self {
        let viewer = format!("viewer-{}", awui_harness::chats::uuid_v4());
        let id = format!("term-{computer}-{target}");
        Self { id, computer, target_id: target, viewer, seq: Arc::new(Mutex::new(0)), identity: Arc::new(()), opened_at }
    }
    fn next(&self, frame: TermOutputFrame, _first: bool) -> Option<TerminalEvent> {
        let mut last = self.seq.lock().unwrap_or_else(|error| error.into_inner());
        if frame.seq <= *last { return None; }
        *last = frame.seq;
        if frame.is_exit() { return Some(TerminalEvent::Exit(frame.code)); }
        let data = STANDARD.decode(&frame.data).ok()?;
        Some(TerminalEvent::Data(data))
    }
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn explicit_and_legacy_exits_are_typed_and_never_replayed_again() {
        let terminal = RemoteTerminal::new("computer".into(), "target".into(),0);
        let data = STANDARD.encode(b"binary\0marker");
        assert!(matches!(terminal.next(TermOutputFrame::output(2, data.clone()), true), Some(TerminalEvent::Data(bytes)) if bytes == b"binary\0marker"));
        assert!(terminal.next(TermOutputFrame::output(2, data), true).is_none());
        for frame in [TermOutputFrame::exit(3, Some(0)), serde_json::from_value(json!({"seq":4,"data":"","code":0})).unwrap(), TermOutputFrame::exit(5, None)] {
            assert!(frame.is_exit());
            assert!(matches!(terminal.next(frame, true), Some(TerminalEvent::Exit(_))));
        }
        assert!(terminal.next(TermOutputFrame::exit(5,None), true).is_none());
        assert!(terminal.next(TermOutputFrame::output(2, STANDARD.encode("duplicate")), false).is_none());
    }
}

#[derive(Default)]
pub(crate) struct RemoteTerminals { records: HashMap<String, RemoteTerminal>, closed: HashMap<(String, String), String>, next_view: AtomicU64 }
impl RemoteTerminals {
    fn next_viewer(&mut self) -> String { format!("viewer-{}", self.next_view.fetch_add(1, Ordering::Relaxed) + 1) }
    fn get(&self, id: &str) -> Result<RemoteTerminal, ComputerError> {
        self.records.get(id).cloned().filter(|terminal| !self.closed.contains_key(&(terminal.computer.clone(), terminal.target_id.clone()))).ok_or_else(|| ComputerError::new(axum::http::StatusCode::NOT_FOUND, "terminal_gone", "That remote shell is closed"))
    }
    fn insert(&mut self, record: RemoteTerminal) -> Result<(String, i64), Response> {
        if self.closed.contains_key(&(record.computer.clone(), record.target_id.clone())) { return Err(ComputerError::new(axum::http::StatusCode::NOT_FOUND, "terminal_gone", "That remote shell is closed").into_response()); }
        if let Some(existing) = self.records.get(&record.id) { return Ok((existing.id.clone(), existing.opened_at)); }
        let reply = (record.id.clone(), record.opened_at);
        self.records.insert(record.id.clone(), record);
        Ok(reply)
    }
    fn close_target(&mut self, terminal: &RemoteTerminal) {
        self.closed.insert((terminal.computer.clone(), terminal.target_id.clone()), terminal.id.clone());
    }
    fn remove(&mut self, id: &str, terminal: &RemoteTerminal) {
        self.close_target(terminal);
        // A request closing an older record cannot remove its idempotent replacement.
        if self.records.get(id).is_some_and(|current| Arc::ptr_eq(&current.identity, &terminal.identity)) { self.records.remove(id); }
    }
    #[cfg(test)]
    fn len(&self) -> usize { self.records.len() }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RemoteOpen {
    pub computer: String,
    pub computer_cwd: String,
    #[serde(default = "default_cols")] pub cols: u16,
    #[serde(default = "default_rows")] pub rows: u16,
    #[serde(default)] pub client_request_id: Option<String>,
}
fn default_cols() -> u16 { 100 }
fn default_rows() -> u16 { 30 }

/// Any linked-terminal field makes this a linked create: a stray `computerCwd` or
/// `clientRequestId` without `computer` is refused by `RemoteOpen`, never silently
/// opened as a local terminal.
pub(crate) fn wants_remote(body: &Value) -> bool {
    ["computer", "computerCwd", "clientRequestId"].iter().any(|key| body.get(*key).is_some())
}

pub(crate) async fn create(state: &AppState, body: Value) -> Result<(String, i64), Response> {
    let request: RemoteOpen = serde_json::from_value(body).map_err(|_| invalid("The linked terminal selection is invalid"))?;
    if !(10..=400).contains(&request.cols) || !(4..=120).contains(&request.rows) || request.computer.is_empty() || request.computer_cwd.len() > 4096 { return Err(invalid("A linked terminal needs a computer, target folder, and valid grid")); }
    let service = service(state)?;
    let computer = service.resolve_remote(&request.computer).map_err(ComputerError::into_response)?;
    // The target enforces this again; refusing here gives a clean 403 and never dials
    // a computer whose grant to us does not include terminals.
    let record = service.local_record(&computer).ok_or_else(|| ComputerError::new(axum::http::StatusCode::NOT_FOUND, "computer_not_found", "No such linked computer").into_response())?;
    if record.paused { return Err(ComputerError::new(axum::http::StatusCode::CONFLICT, "computer_paused", "This linked computer is paused").into_response()); }
    if !record.outbound_grant.as_ref().is_some_and(|grant| grant.allows(Capability::TermOpen)) {
        return Err(ComputerError::new(axum::http::StatusCode::FORBIDDEN, "not_granted", "This linked computer has not granted terminals from here").into_response());
    }
    let opened = service.call::<_, TermOpenResponse>(&computer, LinkMethod::TermOpen, &TermOpenRequest { cwd: request.computer_cwd, cols: request.cols, rows: request.rows, client_request_id: request.client_request_id }).await.map_err(ComputerError::into_response)?;
    let terminal = RemoteTerminal::new(computer, opened.term_id, opened.created_at);
    state.remote_terminals().lock().unwrap_or_else(|error| error.into_inner()).insert(terminal)
}

pub(crate) async fn write(state: &AppState, id: &str, data: String) -> Result<(), Response> {
    if data.chars().count() > crate::terminal::WRITE_MAX { return Err(invalid("data: is longer than one write")); }
    let terminal = lookup(state, id).map_err(ComputerError::into_response)?;
    service(state)?.call::<_, EmptyResponse>(&terminal.computer, LinkMethod::TermInput, &TermInputRequest { term_id: terminal.target_id, data: STANDARD.encode(data.into_bytes()), viewer_id: None }).await.map(|_| ()).map_err(ComputerError::into_response)
}

pub(crate) async fn resize(state: &AppState, id: &str, cols: u16, rows: u16) -> Result<(), Response> {
    if !(10..=400).contains(&cols) || !(4..=120).contains(&rows) { return Err(invalid("Invalid terminal grid")); }
    let terminal = lookup(state, id).map_err(ComputerError::into_response)?;
    service(state)?.call::<_, EmptyResponse>(&terminal.computer, LinkMethod::TermResize, &TermResizeRequest { term_id: terminal.target_id, cols, rows, viewer_id: None }).await.map(|_| ()).map_err(ComputerError::into_response)
}

pub(crate) async fn close(state: &AppState, id: &str) -> Result<(), Response> {
    let terminal = lookup(state, id).map_err(ComputerError::into_response)?;
    service(state)?.call::<_, EmptyResponse>(&terminal.computer, LinkMethod::TermClose, &TermCloseRequest { term_id: terminal.target_id.clone(), viewer_id: None }).await.map_err(ComputerError::into_response)?;
    state.remote_terminals().lock().unwrap_or_else(|error| error.into_inner()).remove(id, &terminal);
    Ok(())
}

pub(crate) fn events(state: AppState, id: String, sender: mpsc::Sender<Result<Bytes, std::io::Error>>) {
    tokio::spawn(async move {
        if sender.send(Ok(Bytes::from_static(b"event: heartbeat\ndata: {}\n\n"))).await.is_err() { return; }
        let terminal = match lookup(&state, &id) {
            Ok(mut terminal) => {
                terminal.viewer = state.remote_terminals().lock().unwrap_or_else(|error| error.into_inner()).next_viewer();
                terminal
            },
            Err(_) => return,
        };
        let service = match service(&state) { Ok(service) => service, Err(_) => return };
        let result = follow(&service, &terminal, &sender).await;
        let _ = result;
        drop(sender);
        // A viewer leaving starts its own detached clock; it never kills the remote shell.
        if let Some(connection) = service.manager.connection(&terminal.computer) {
            let _ = connection.request_typed::<_, EmptyResponse>(LinkMethod::TermDetach, &TermDetachRequest { term_id: terminal.target_id, viewer_id: terminal.viewer }).await;
        }
    });
}

async fn follow(service: &Arc<Computers>, terminal: &RemoteTerminal, sender: &mpsc::Sender<Result<Bytes, std::io::Error>>) -> Result<(), ()> {
    let mut replay = true;
    loop {
        let request = TermAttachRequest { term_id: terminal.target_id.clone(), after_seq: *terminal.seq.lock().unwrap_or_else(|error| error.into_inner()), viewer_id: terminal.viewer.clone(), stream: None, wait: Some(true) };
        let response = service.call::<_, TermAttachResponse>(&terminal.computer, LinkMethod::TermAttach, &request).await.map_err(|_| ())?;
        if response.gap {
            let notice = b"event: replay\ndata: {\"text\":\"\\r\\n[awui: earlier output was lost while the link was down]\\r\\n\"}\n\n";
            sender.send(Ok(Bytes::from_static(notice))).await.map_err(|_| ())?;
        }
        for frame in response.output {
            let exit = frame.is_exit();
            let Some(event) = terminal.next(frame, replay) else { continue; };
            let text = match event {
                TerminalEvent::Data(bytes) => format!("event: {}\ndata: {}\n\n", if replay { "replay" } else { "terminal" }, json!({"text":String::from_utf8_lossy(&bytes)})),
                TerminalEvent::Exit(code) => format!("event: exit\ndata: {}\n\n", json!({"code":code,"signal":null})),
            };
            replay = false;
            sender.send(Ok(Bytes::from(text))).await.map_err(|_| ())?;
            if exit { return Ok(()); }
        }
        // An empty poll waits briefly, then detaches on return. No stalled lease or duplicate writer survives it.
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

fn lookup(state: &AppState, id: &str) -> Result<RemoteTerminal, ComputerError> { state.remote_terminals().lock().unwrap_or_else(|error| error.into_inner()).get(id) }

fn service(state: &AppState) -> Result<Arc<Computers>, Response> { state.computers().cloned().ok_or_else(|| error_response(axum::http::StatusCode::NOT_FOUND, "computers_off", "Linked computers are not enabled", None)) }
fn invalid(message: &str) -> Response { error_response(axum::http::StatusCode::BAD_REQUEST, "invalid_request", message, None) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leased_viewers_are_never_aliased() {
        let mut store = RemoteTerminals::default();
        let first = store.next_viewer();
        let second = store.next_viewer();
        assert_ne!(first, second);
    }

    #[test]
    fn duplicate_opens_share_one_record_and_stale_close_cannot_revive_a_target() {
        let mut terminals = RemoteTerminals::default();
        let first = RemoteTerminal::new("peer".into(), "target".into(), 100);
        let id = first.id.clone();
        assert_eq!(terminals.insert(first.clone()).unwrap(), (id.clone(), 100));
        assert_eq!(terminals.insert(RemoteTerminal::new("peer".into(), "target".into(), 101)).unwrap(), (id.clone(), 100));
        assert_eq!(terminals.len(), 1);
        terminals.remove(&id, &first);
        let error = terminals.insert(RemoteTerminal::new("peer".into(), "target".into(), 102)).unwrap_err();
        assert_eq!(error.status(), axum::http::StatusCode::NOT_FOUND);
        assert_eq!(terminals.len(), 0);
    }

    #[test]
    fn a_stale_close_does_not_remove_a_replaced_record() {
        let mut terminals = RemoteTerminals::default();
        let old = RemoteTerminal::new("peer".into(), "old-target".into(), 100);
        let current = RemoteTerminal::new("peer".into(), "new-target".into(), 200);
        let id = current.id.clone();
        terminals.insert(old.clone()).unwrap();
        terminals.records.insert(id.clone(), current);
        terminals.remove(&id, &old);
        assert!(terminals.get(&id).is_ok(), "old close detached its replacement");
        terminals.remove(&id, &old);
        assert!(terminals.get(&id).is_ok(), "a target tombstone must not erase a different live target");
    }
}
