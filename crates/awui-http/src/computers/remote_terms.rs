//! Native remote-terminal proxy. A caller chooses only a linked computer, target folder, and grid.
//! Target replay and live frames use the same SSE shapes as ordinary local terminals.
use std::{collections::HashMap, sync::{Arc, Mutex}};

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
}

impl RemoteTerminal {
    pub fn new(computer: String, target: String) -> Self {
        let viewer = format!("viewer-{}", awui_harness::chats::uuid_v4());
        let id = format!("term-{computer}-{target}");
        Self { id, computer, target_id: target, viewer, seq: Arc::new(Mutex::new(0)) }
    }
    fn next(&self, seq: u64, payload: &Value, first: bool) -> Option<TerminalEvent> {
        let mut last = self.seq.lock().unwrap_or_else(|error| error.into_inner());
        if payload.get("exited").and_then(Value::as_bool) == Some(true) { return Some(TerminalEvent::Exit(payload.get("code").and_then(Value::as_i64).and_then(|code| i32::try_from(code).ok()))); }
        if seq <= *last { return None; }
        *last = seq;
        let data = STANDARD.decode(payload.get("data").and_then(Value::as_str).unwrap_or("")).ok()?;
        let _ = first;
        Some(TerminalEvent::Data(data))
    }
}

#[derive(Default)]
pub(crate) struct RemoteTerminals { records: HashMap<String, RemoteTerminal> }
impl RemoteTerminals {
    fn get(&self, id: &str) -> Result<RemoteTerminal, ComputerError> { self.records.get(id).cloned().ok_or_else(|| ComputerError::new(axum::http::StatusCode::NOT_FOUND, "terminal_gone", "That remote shell is closed")) }
    fn insert(&mut self, record: RemoteTerminal) { self.records.insert(record.id.clone(), record); }
    fn remove(&mut self, id: &str) { self.records.remove(id); }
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

pub(crate) fn wants_remote(body: &Value) -> bool { body.get("computer").is_some() }

pub(crate) async fn create(state: &AppState, body: Value) -> Result<(String, i64), Response> {
    let request: RemoteOpen = serde_json::from_value(body).map_err(|_| invalid("The linked terminal selection is invalid"))?;
    if !(10..=400).contains(&request.cols) || !(4..=120).contains(&request.rows) || request.computer.is_empty() || request.computer_cwd.len() > 4096 { return Err(invalid("A linked terminal needs a computer, target folder, and valid grid")); }
    let service = service(state)?;
    let computer = service.resolve_remote(&request.computer).map_err(ComputerError::into_response)?;
    let opened = service.call::<_, TermOpenResponse>(&computer, LinkMethod::TermOpen, &TermOpenRequest { cwd: request.computer_cwd, cols: request.cols, rows: request.rows, client_request_id: request.client_request_id }).await.map_err(ComputerError::into_response)?;
    let terminal = RemoteTerminal::new(computer, opened.term_id);
    let id = terminal.id.clone();
    state.remote_terminals().lock().unwrap_or_else(|error| error.into_inner()).insert(terminal);
    Ok((id, opened.created_at))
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
    service(state)?.call::<_, EmptyResponse>(&terminal.computer, LinkMethod::TermClose, &TermCloseRequest { term_id: terminal.target_id, viewer_id: None }).await.map_err(ComputerError::into_response)?;
    state.remote_terminals().lock().unwrap_or_else(|error| error.into_inner()).remove(id);
    Ok(())
}

pub(crate) fn events(state: AppState, id: String, sender: mpsc::Sender<Result<Bytes, std::io::Error>>) {
    tokio::spawn(async move {
        if sender.send(Ok(Bytes::from_static(b"event: heartbeat\ndata: {}\n\n"))).await.is_err() { return; }
        let terminal = match lookup(&state, &id) { Ok(terminal) => terminal, Err(_) => return };
        let service = match service(&state) { Ok(service) => service, Err(_) => return };
        let result = follow(&service, &terminal, &sender).await;
        let _ = result;
        drop(sender);
        // A viewer leaving starts the detached clock; it never kills the remote shell.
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
            let exit = frame.code.is_some();
            let seq = frame.seq;
            let Some(event) = terminal.next(seq, &serde_json::to_value(&frame).unwrap_or_default(), replay) else { continue; };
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
