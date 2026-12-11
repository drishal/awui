//! Target-owned shells for linked computers. Each caller has its own cap and viewer leases.
//! The real PTY stays in `Terminals`; no remote request chooses a shell or environment.
//! Output is binary-safe, numbered, bounded, and never logged.
use std::{collections::{HashMap, VecDeque}, path::PathBuf, sync::{Arc, Mutex}};

use awui_link::protocol::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};

use tokio::sync::mpsc;

use crate::terminal::{Terminal, TerminalError, TerminalEvent, Terminals};
use super::local_host::refusal;

pub(crate) const DETACHED_TTL_MS: i64 = 3_600_000;
const MAX_OPENS_PER_MINUTE: usize = 30;
const MAX_VIEWER_ID: usize = 512;
pub(crate) const MAX_REPLAY_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_FRAME_BYTES: usize = 64 * 1024;
pub(crate) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Debug, Clone)]
pub(crate) struct TerminalFrame { pub seq: u64, pub data: Vec<u8> }

struct RemoteTerminal {
    terminal: Arc<Terminal>,
    cwd: PathBuf,
    cols: u16,
    rows: u16,
    created_at: i64,
    frames: VecDeque<TerminalFrame>,
    bytes: usize,
    last_seq: u64,
    viewers: HashMap<String, mpsc::Sender<TerminalEvent>>,
}


impl RemoteTerminal {
    fn publish(&mut self, data: Vec<u8>) {
        for part in data.chunks(MAX_FRAME_BYTES) {
            self.last_seq += 1;
            self.bytes += part.len();
            self.frames.push_back(TerminalFrame { seq: self.last_seq, data: part.to_vec() });
            self.viewers.retain(|_, viewer| viewer.try_send(TerminalEvent::Data(part.to_vec())).is_ok());
        }
        while self.bytes > MAX_REPLAY_BYTES {
            let Some(frame) = self.frames.pop_front() else { break; };
            self.bytes = self.bytes.saturating_sub(frame.data.len());
        }
    }

    fn info(&self) -> TermInfo {
        TermInfo { term_id: self.terminal.id.clone(), cwd: self.cwd.to_string_lossy().into_owned(), cols: self.cols, rows: self.rows, created_at: self.created_at, exited: self.terminal.has_exited(), last_seq: self.last_seq }
    }
}

pub(crate) struct Terms {
    records: HashMap<String, (String, RemoteTerminal)>,
    receipts: HashMap<(String, String), (TermOpenRequest, TermOpenResponse)>,
    opens: HashMap<String, VecDeque<i64>>,
    detached: HashMap<String, i64>,
    clock: Clock,
}

impl Terms {
    pub(crate) fn reap_at(&mut self, now: i64) {
        let expired = self.records.iter().filter(|(id, (_, terminal))| terminal.viewers.is_empty() && self.detached.get(*id).is_some_and(|at| now.saturating_sub(*at) >= DETACHED_TTL_MS)).map(|(id, _)| id.clone()).collect::<Vec<_>>();
        for id in expired {
            if let Some((_, terminal)) = self.records.remove(&id) { terminal.terminal.close(); }
            self.detached.remove(&id);
        }
    }
    pub(crate) fn new(clock: Clock) -> Self { Self { records: HashMap::new(), receipts: HashMap::new(), opens: HashMap::new(), detached: HashMap::new(), clock } }

    fn count(&self, caller: &str) -> usize { self.records.values().filter(|(owner, terminal)| owner == caller && !terminal.terminal.has_exited()).count() }

    pub(crate) fn idempotent_open(&mut self, caller: &str, request: &TermOpenRequest) -> Result<Option<TermOpenResponse>, LinkError> {
        let Some(key) = request.client_request_id.as_deref() else { return Ok(None); };
        self.receipts.retain(|(owner, _), _| owner == caller);
        if key.len() > 128 || !crate::idempotency::key_ok(key) { return Err(refusal(ErrorCode::InvalidParams, "clientRequestId must be 8-128 letters, digits, or _ . : -")); }
        let Some((previous, response)) = self.receipts.get(&(caller.into(), key.into())) else { return Ok(None); };
        if previous != request { return Err(refusal(ErrorCode::Conflict, "This clientRequestId was used for a different terminal")); }
        Ok(Some(response.clone()))
    }

    pub(crate) fn open(&mut self, caller: &str, cwd: PathBuf, request: &TermOpenRequest, terminals: &Arc<Terminals>, shell: Option<String>, home: Option<String>, max_tasks: Option<usize>) -> Result<TermOpenResponse, LinkError> {
        let cap = max_tasks.unwrap_or(4).min(MAX_TERMINALS_PER_COMPUTER);
        self.reap();
        if self.count(caller) >= cap { return Err(refusal(ErrorCode::Limit, format!("At most {cap} live terminals are open for this linked computer"))); }
        let now = (self.clock)();
        let opens = self.opens.entry(caller.into()).or_default();
        while opens.front().is_some_and(|at| now.saturating_sub(*at) >= 60_000) { opens.pop_front(); }
        if opens.len() >= MAX_OPENS_PER_MINUTE { return Err(refusal(ErrorCode::Limit, "This linked computer opened too many terminals in the last minute")); }
        let workspace = format!("link-terminal:{caller}");
        let terminal = terminals.create_with_environment(&workspace, &cwd, request.cols, request.rows, shell, home, true).map_err(terminal_error)?;
        opens.push_back(now);
        let response = TermOpenResponse { term_id: terminal.id.clone(), created_at: now };
        self.records.insert(terminal.id.clone(), (caller.into(), RemoteTerminal {
            terminal, cwd, cols: request.cols, rows: request.rows, created_at: now,
            frames: VecDeque::new(), bytes: 0, last_seq: 0, viewers: HashMap::new(),
        }));
        // Opening without a viewer is detached immediately; a later attach cancels this initial deadline.
        self.detached.insert(response.term_id.clone(), now);
        if let Some(key) = request.client_request_id.as_deref() { self.receipts.insert((caller.into(), key.into()), (request.clone(), response.clone())); }
        Ok(response)
    }

    fn record_mut(&mut self, caller: &str, id: &str) -> Result<&mut RemoteTerminal, LinkError> {
        self.records.get_mut(id).filter(|(owner, _)| owner == caller).map(|(_, terminal)| terminal).ok_or_else(|| refusal(ErrorCode::NotFound, "Terminal not found"))
    }

    pub(crate) fn terminal_cwd(&self, caller: &str, id: &str) -> Result<PathBuf, LinkError> {
        self.records.get(id).filter(|(owner, _)| owner == caller).map(|(_, terminal)| terminal.cwd.clone()).ok_or_else(|| refusal(ErrorCode::NotFound, "Terminal not found"))
    }

    pub(crate) fn truncate_replay(&mut self, id: &str) {
        if let Some((_, terminal)) = self.records.get_mut(id) {
            while terminal.frames.len() > 1 {
                if let Some(frame) = terminal.frames.pop_front() { terminal.bytes = terminal.bytes.saturating_sub(frame.data.len()); }
            }
        }
    }




    pub(crate) fn output(&mut self, id: &str, event: TerminalEvent) {
        let Some((_, terminal)) = self.records.get_mut(id) else { return; };
        match event {
            TerminalEvent::Data(data) => terminal.publish(data),
            TerminalEvent::Exit(code) => terminal.viewers.retain(|_, viewer| viewer.try_send(TerminalEvent::Exit(code)).is_ok()),
        }
    }

    pub(crate) fn input(&mut self, caller: &str, request: &TermInputRequest) -> Result<(), LinkError> {
        let data = STANDARD.decode(&request.data).map_err(|_| refusal(ErrorCode::InvalidParams, "Terminal input must be standard base64"))?;
        if data.len() > MAX_TERM_INPUT_BYTES { return Err(refusal(ErrorCode::Limit, "One terminal input is bounded to 64 KiB")); }
        if request.viewer_id.as_deref().is_some_and(|id| id.len() > MAX_VIEWER_ID || id.bytes().any(|byte| byte.is_ascii_control())) { return Err(refusal(ErrorCode::InvalidParams, "Invalid terminal viewer id")); }
        let terminal = self.record_mut(caller, &request.term_id)?;
        check_viewer(terminal, request.viewer_id.as_deref())?;
        terminal.terminal.write(&data).map_err(terminal_error)
    }

    pub(crate) fn resize(&mut self, caller: &str, request: &TermResizeRequest) -> Result<(), LinkError> {
        if !(10..=400).contains(&request.cols) || !(4..=120).contains(&request.rows) { return Err(refusal(ErrorCode::InvalidParams, "Terminal dimensions must be 10-400 columns and 4-120 rows")); }
        let terminal = self.record_mut(caller, &request.term_id)?;
        check_viewer(terminal, request.viewer_id.as_deref())?;
        terminal.terminal.resize(request.cols, request.rows);
        terminal.cols = request.cols;
        terminal.rows = request.rows;
        Ok(())
    }

    pub(crate) fn close(&mut self, caller: &str, request: &TermIdRequest) -> Result<(), LinkError> {
        let terminal = self.record_mut(caller, &request.term_id)?;
        check_viewer(terminal, request.viewer_id.as_deref())?;
        terminal.terminal.close();
        self.records.remove(&request.term_id);
        self.detached.remove(&request.term_id);
        Ok(())
    }

    pub(crate) fn detach(&mut self, caller: &str, request: &TermDetachRequest) -> Result<(), LinkError> {
        let now = (self.clock)();
        let terminal = self.record_mut(caller, &request.term_id)?;
        terminal.viewers.remove(&request.viewer_id);
        if terminal.viewers.is_empty() { self.detached.insert(request.term_id.clone(), now); }
        Ok(())
    }

    pub(crate) fn list(&mut self, caller: &str) -> TermListResponse {
        TermListResponse { terminals: self.records.values().filter(|(owner, _)| owner == caller).map(|(_, terminal)| terminal.info()).collect() }
    }

    pub(crate) fn attach(&mut self, caller: &str, request: &TermAttachRequest) -> Result<(TermAttachResponse, Vec<TerminalFrame>, mpsc::Receiver<TerminalEvent>, mpsc::Sender<TerminalEvent>), LinkError> {
        valid_viewer(&request.viewer_id)?;
        if request.stream.as_deref().is_some_and(|stream| stream.len() > MAX_VIEWER_ID || !stream.starts_with("term:")) { return Err(refusal(ErrorCode::InvalidParams, "A terminal stream must use the term namespace")); }
        let terminal = self.record_mut(caller, &request.term_id)?;
        terminal.viewers.remove(&request.viewer_id);
        let (sender, receiver) = mpsc::channel(256);
        terminal.viewers.insert(request.viewer_id.clone(), sender.clone());
        let oldest = terminal.frames.front().map_or(terminal.last_seq + 1, |frame| frame.seq);
        let gap = request.after_seq.saturating_add(1) < oldest;
        let frames = terminal.frames.iter().filter(|frame| frame.seq > request.after_seq).cloned().collect::<Vec<_>>();
        self.detached.remove(&request.term_id);
        Ok((TermAttachResponse { replayed: request.after_seq + frames.len() as u64, gap, output: Vec::new() }, frames, receiver, sender))
    }

    pub(crate) fn detach_peer(&mut self, caller: &str) {
        for (id, (owner, terminal)) in self.records.iter_mut() {
            if owner == caller { terminal.viewers.clear(); self.detached.insert(id.clone(), (self.clock)()); }
        }
    }


    pub(crate) fn reap(&mut self) {
        let now = (self.clock)();
        let expired = self.records.iter().filter(|(id, (_, terminal))| terminal.viewers.is_empty() && self.detached.get(*id).is_some_and(|at| now.saturating_sub(*at) >= DETACHED_TTL_MS)).map(|(id, _)| id.clone()).collect::<Vec<_>>();
        for id in expired {
            if let Some((_, terminal)) = self.records.remove(&id) { terminal.terminal.close(); }
            self.detached.remove(&id);
        }
        let exited = self.records.iter().filter(|(_, (_, terminal))| terminal.terminal.has_exited() && terminal.viewers.is_empty()).map(|(id, _)| id.clone()).collect::<Vec<_>>();
        for id in exited { self.records.remove(&id); self.detached.remove(&id); }
    }

    pub(crate) fn shutdown(&mut self) {
        for (_, (_, terminal)) in self.records.drain() { terminal.terminal.close(); }
        self.receipts.clear();
        self.detached.clear();
        self.detached.clear();
    }

    pub(crate) fn lifecycle(&self) -> Vec<(String, bool, bool)> {
        self.records.iter().map(|(id, (_, terminal))| (id.clone(), terminal.viewers.is_empty(), self.detached.get(id).is_some())).collect()
    }
}
fn check_viewer(terminal: &RemoteTerminal, viewer: Option<&str>) -> Result<(), LinkError> {
    if viewer.is_none() || terminal.viewers.contains_key(viewer.unwrap_or("")) { Ok(()) } else { Err(refusal(ErrorCode::Forbidden, "Attach to this terminal before writing to it")) }
}

fn valid_viewer(id: &str) -> Result<(), LinkError> {
    if id.is_empty() || id.len() > MAX_VIEWER_ID || id.bytes().any(|byte| byte.is_ascii_control()) { return Err(refusal(ErrorCode::InvalidParams, "A terminal viewer id must be bounded printable text")); }
    Ok(())
}

fn terminal_error(error: TerminalError) -> LinkError {
    refusal(match error.status { 404 | 410 => ErrorCode::NotFound, 409 | 429 => ErrorCode::Limit, _ => ErrorCode::InternalError }, error.message)
}

pub(crate) type SharedTerms = Arc<Mutex<Terms>>;
pub(crate) fn shared() -> SharedTerms { Arc::new(Mutex::new(Terms::new(Arc::new(crate::security::now_ms)))) }
