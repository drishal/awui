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
const MAX_OPEN_RECEIPTS: usize = 1_000;
const MAX_VIEWER_ID: usize = 512;
pub(crate) const MAX_REPLAY_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_FRAME_BYTES: usize = 64 * 1024;
pub(crate) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Debug, Clone)]
pub(crate) struct TerminalFrame { pub seq: u64, pub data: Vec<u8>, pub exit: Option<Option<i32>> }
impl TerminalFrame {
    fn wire(&self) -> TermOutputFrame {
        match self.exit {
            Some(code) => TermOutputFrame::exit(self.seq, code),
            None => TermOutputFrame::output(self.seq, STANDARD.encode(&self.data)),
        }
    }
}

struct Viewer {
    generation: u64,
    sender: mpsc::Sender<TerminalEvent>,
}

struct RemoteTerminal {
    terminal: Arc<Terminal>,
    cwd: PathBuf,
    cols: u16,
    rows: u16,
    created_at: i64,
    frames: VecDeque<TerminalFrame>,
    bytes: usize,
    last_seq: u64,
    viewers: HashMap<String, Viewer>,
}
impl RemoteTerminal {
    fn evict(&mut self) {
        while self.bytes > MAX_REPLAY_BYTES {
            self.bytes -= self.frames.pop_front().unwrap().data.len();
        }
    }

    fn publish(&mut self, data: Vec<u8>) {
        for part in data.chunks(MAX_FRAME_BYTES) {
            self.last_seq += 1;
            self.bytes += part.len();
            self.frames.push_back(TerminalFrame { seq: self.last_seq, data: part.to_vec(), exit: None });
            self.evict();
            self.viewers.retain(|_, viewer| viewer.sender.try_send(TerminalEvent::Data(part.to_vec())).is_ok());
        }
    }

    fn info(&self) -> TermInfo {
        TermInfo { term_id: self.terminal.id.clone(), cwd: self.cwd.to_string_lossy().into_owned(), cols: self.cols, rows: self.rows, created_at: self.created_at, exited: self.terminal.has_exited(), last_seq: self.last_seq }
    }
}

pub(crate) struct Terms {
    records: HashMap<String, (String, RemoteTerminal)>,
    /// A completed response is also a closed-shell tombstone after its record is removed.
    receipts: HashMap<(String, String), (TermOpenRequest, TermOpenResponse)>,
    receipt_order: VecDeque<(String, String)>,
    opens: HashMap<String, VecDeque<i64>>,
    detached: HashMap<String, i64>,
    jobs: HashMap<String, tokio::task::AbortHandle>,
    registry: Arc<Terminals>,
    next_generation: u64,
    clock: Clock,
}

impl Terms {
    pub(crate) fn new(clock: Clock, registry: Arc<Terminals>) -> Self {
        Self { records: HashMap::new(), receipts: HashMap::new(), receipt_order: VecDeque::new(), opens: HashMap::new(), detached: HashMap::new(), jobs: HashMap::new(), registry, next_generation: 0, clock }
    }

    /// Both registries and the output task share one retirement path. `remove` also closes the PTY.
    fn forget(&mut self, id: &str) {
        self.records.remove(id);
        self.detached.remove(id);
        self.registry.remove(id);
        if let Some(job) = self.jobs.remove(id) { job.abort(); }
    }

    fn reap_expired(&mut self, now: i64) {
        let expired = self.records.iter().filter(|(id, (_, terminal))| terminal.viewers.is_empty() && self.detached.get(*id).is_some_and(|at| now.saturating_sub(*at) >= DETACHED_TTL_MS)).map(|(id, _)| id.clone()).collect::<Vec<_>>();
        for id in expired { self.forget(&id); }
    }

    pub(crate) fn reap_at(&mut self, now: i64) { self.reap_expired(now); }

    fn count(&self, caller: &str) -> usize { self.records.values().filter(|(owner, terminal)| owner == caller && !terminal.terminal.has_exited()).count() }

    fn receipt(&mut self, caller: &str, request: &TermOpenRequest) -> Result<Option<TermOpenResponse>, LinkError> {
        let Some(key) = request.client_request_id.as_deref() else { return Ok(None); };
        if !crate::idempotency::key_ok(key) { return Err(refusal(ErrorCode::InvalidParams, "clientRequestId must be 8-128 letters, digits, or _ . : -")); }
        self.receipts.retain(|(owner, _), _| owner == caller);
        self.receipt_order.retain(|(owner, _)| owner == caller);
        let Some((previous, response)) = self.receipts.get(&(caller.into(), key.into())) else { return Ok(None); };
        if previous != request { return Err(refusal(ErrorCode::Conflict, "This clientRequestId was used for a different terminal")); }
        // Retrying a closed receipt is a lookup failure, never permission to open a replacement.
        if !self.records.contains_key(&response.term_id) { return Err(refusal(ErrorCode::NotFound, "The terminal for this clientRequestId has closed")); }
        Ok(Some(response.clone()))
    }

    /// Authorization and path resolution happen before this synchronous critical section.
    /// No await separates the receipt lookup from PTY creation, so duplicate misses cannot race.
    pub(crate) fn open(&mut self, caller: &str, cwd: PathBuf, request: &TermOpenRequest, shell: Option<String>, home: Option<String>, max_tasks: Option<usize>) -> Result<TermOpenResponse, LinkError> {
        self.reap();
        if let Some(response) = self.receipt(caller, request)? { return Ok(response); }
        let cap = max_tasks.unwrap_or(4).min(MAX_TERMINALS_PER_COMPUTER);
        if self.count(caller) >= cap { return Err(refusal(ErrorCode::Limit, format!("At most {cap} live terminals are open for this linked computer"))); }
        let now = (self.clock)();
        let opens = self.opens.entry(caller.into()).or_default();
        while opens.front().is_some_and(|at| now.saturating_sub(*at) >= 60_000) { opens.pop_front(); }
        if opens.len() >= MAX_OPENS_PER_MINUTE { return Err(refusal(ErrorCode::Limit, "This linked computer opened too many terminals in the last minute")); }
        let workspace = format!("link-terminal:{caller}");
        let terminal = self.registry.create_with_environment(&workspace, &cwd, request.cols, request.rows, shell, home, true).map_err(terminal_error)?;
        opens.push_back(now);
        let response = TermOpenResponse { term_id: terminal.id.clone(), created_at: now };
        self.records.insert(terminal.id.clone(), (caller.into(), RemoteTerminal {
            terminal, cwd, cols: request.cols, rows: request.rows, created_at: now,
            frames: VecDeque::new(), bytes: 0, last_seq: 0, viewers: HashMap::new(),
        }));
        // Opening without a viewer is detached immediately; a later attach cancels this initial deadline.
        self.detached.insert(response.term_id.clone(), now);
        if let Some(key) = request.client_request_id.as_deref() {
            let receipt = (caller.into(), key.into());
            self.receipts.insert(receipt.clone(), (request.clone(), response.clone()));
            self.receipt_order.push_back(receipt);
            while self.receipts.len() > MAX_OPEN_RECEIPTS {
                let Some(oldest) = self.receipt_order.pop_front() else { break; };
                self.receipts.remove(&oldest);
            }
        }
        Ok(response)
    }

    fn record_mut(&mut self, caller: &str, id: &str) -> Result<&mut RemoteTerminal, LinkError> {
        self.records.get_mut(id).filter(|(owner, _)| owner == caller).map(|(_, terminal)| terminal).ok_or_else(|| refusal(ErrorCode::NotFound, "Terminal not found"))
    }

    pub(crate) fn terminal_cwd(&self, caller: &str, id: &str) -> Result<PathBuf, LinkError> {
        self.records.get(id).filter(|(owner, _)| owner == caller).map(|(_, terminal)| terminal.cwd.clone()).ok_or_else(|| refusal(ErrorCode::NotFound, "Terminal not found"))
    }

    pub(crate) fn track_output(&mut self, id: &str, job: tokio::task::AbortHandle) {
        if self.records.contains_key(id) { self.jobs.insert(id.into(), job); } else { job.abort(); }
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
            TerminalEvent::Exit(code) => {
                // Exit is a final, durable event even when the prior poll was cancelled.
                if !terminal.frames.iter().any(|frame| frame.exit.is_some()) {
                    terminal.last_seq += 1;
                    terminal.frames.push_back(TerminalFrame { seq: terminal.last_seq, data: Vec::new(), exit: Some(code) });
                    terminal.evict();
                }
                terminal.viewers.retain(|_, viewer| viewer.sender.try_send(TerminalEvent::Exit(code)).is_ok());
            },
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
        self.forget(&request.term_id);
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

    pub(crate) fn attach(&mut self, caller: &str, request: &TermAttachRequest, request_id: u64, terms: &SharedTerms) -> Result<(TermAttachResponse, Vec<TerminalFrame>, PollLease), LinkError> {
        valid_viewer(&request.viewer_id)?;
        if request.stream.as_deref().is_some_and(|stream| stream.len() > MAX_VIEWER_ID || !stream.starts_with("term:")) { return Err(refusal(ErrorCode::InvalidParams, "A terminal stream must use the term namespace")); }
        self.next_generation = self.next_generation.wrapping_add(1);
        let generation = self.next_generation;
        let terminal = self.record_mut(caller, &request.term_id)?;
        let (sender, receiver) = mpsc::channel(256);
        let response = self.replay(caller, request, request_id)?;
        let terminal = self.record_mut(caller, &request.term_id)?;
        let pending = terminal.frames.iter().filter(|frame| frame.seq > response.replayed).cloned().collect();
        terminal.viewers.insert(request.viewer_id.clone(), Viewer { generation, sender });
        let lease = PollLease { terms: terms.clone(), caller: caller.into(), term_id: request.term_id.clone(), viewer_id: request.viewer_id.clone(), generation, live: receiver };
        self.detached.remove(&request.term_id);
        Ok((response,pending,lease))
    }

    /// Reread retained history without replacing the long-poll receiver.
    pub(crate) fn replay(&mut self, caller: &str, request: &TermAttachRequest, request_id:u64) -> Result<TermAttachResponse, LinkError> {
        let terminal = self.record_mut(caller, &request.term_id)?;
        let oldest = terminal.frames.front().map_or(terminal.last_seq + 1, |frame| frame.seq);
        let gap = request.after_seq.saturating_add(1) < oldest;
        let frames = terminal.frames.iter().filter(|frame|frame.seq > request.after_seq).cloned().collect();
        Ok(replay_page(request_id,request.after_seq,frames,gap))
    }
    fn detach_generation(&mut self, caller: &str, term_id: &str, viewer_id: &str, generation: u64) {
        let Ok(terminal) = self.record_mut(caller, term_id) else { return; };
        if terminal.viewers.get(viewer_id).is_some_and(|viewer| viewer.generation != generation) { return; }
        terminal.viewers.remove(viewer_id);
        if terminal.viewers.is_empty() { self.detached.insert(term_id.into(), (self.clock)()); }
    }

    pub(crate) fn reap(&mut self) {
        let now = (self.clock)();
        self.reap_expired(now);
        let exited = self.records.iter().filter(|(_, (_, terminal))| terminal.terminal.has_exited() && terminal.viewers.is_empty()).map(|(id, _)| id.clone()).collect::<Vec<_>>();
        for id in exited { self.forget(&id); }
    }

    /// Attaching and its generation check replace that generation's monitoring only.
    pub(crate) fn viewer_count(&self, id: &str, viewer_id: &str) -> Option<(usize, Option<i64>)> {
        let (_, terminal) = self.records.get(id)?;
        Some((terminal.viewers.get(viewer_id).map_or(0, |_| 1), self.detached.get(id).copied()))
    }

    pub(crate) fn shutdown(&mut self) {
        let ids = self.records.keys().cloned().collect::<Vec<_>>();
        for id in ids { self.forget(&id); }
        self.receipts.clear();
        self.receipt_order.clear();
        self.detached.clear();
    }

    pub(crate) fn lifecycle(&self) -> Vec<(String, bool, bool)> {
        self.records.iter().map(|(id, (_, terminal))| (id.clone(), terminal.viewers.is_empty(), self.detached.get(id).is_some())).collect()
    }
}

/// Dropping a poll at any await releases only the generation it registered.
/// An explicit detach for a replacement viewer remains an ordinary, whole-viewer detach.
pub(crate) struct PollLease {
    terms: SharedTerms,
    caller: String,
    term_id: String,
    viewer_id: String,
    generation: u64,
    pub(crate) live: mpsc::Receiver<TerminalEvent>,
}

impl Drop for PollLease {
    fn drop(&mut self) {
        self.terms.lock().unwrap_or_else(|error| error.into_inner()).detach_generation(&self.caller, &self.term_id, &self.viewer_id, self.generation);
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

/// Page complete events by their actual RPC response size, including base64 expansion.
/// `gap` covers omissions as well as retention loss; omitted frames remain at the same cursor.
fn replay_page(request_id: u64, after_seq: u64, pending: Vec<TerminalFrame>, gap: bool) -> TermAttachResponse {
    let total = pending.len();
    let mut response = TermAttachResponse { replayed: after_seq, gap, output: Vec::new() };
    for frame in pending {
        response.output.push(frame.wire());
        if !response.fits_response(request_id) {
            response.output.pop();
            break;
        }
        response.replayed = frame.seq;
    }
    response.gap |= response.output.len() < total;
    response
}

#[cfg(test)]
mod replay_tests {
    use super::*;
    fn frame(seq:u64,bytes:usize)->TerminalFrame { TerminalFrame{seq,data:vec![0xff;bytes],exit:None} }
    #[test]
    fn adversarial_replay_is_bounded_and_continues_at_its_actual_sequence() {
        let original=(1..=40).map(|seq|frame(seq,64*1024)).collect::<Vec<_>>();
        let mut all=Vec::new();let mut cursor=0;
        for request_id in [1, u64::MAX] {
            all.clear();cursor=0;
            while cursor<40 {
                let page=replay_page(request_id,cursor, original.iter().filter(|frame|frame.seq>cursor).cloned().collect(), false);
                assert!(page.fits_response(request_id));
                assert_eq!(page.gap, page.output.last().map(|frame|frame.seq<40).unwrap_or(false),"paging must report only actual omissions");
                assert!(!page.output.is_empty());
                assert_eq!(page.replayed,page.output.last().map(|f|f.seq).unwrap());
                assert!(page.output.iter().all(|f|f.seq>cursor));cursor=page.replayed;all.extend(page.output);
            };
            assert_eq!(all.len(),original.len());
            assert_eq!(all.last().unwrap().seq,40);
            assert_eq!(all.iter().map(|frame| frame.seq).collect::<Vec<_>>(), (1..=40).collect::<Vec<_>>());
            assert!(original.iter().zip(all.iter()).all(|(a,b)|a.wire()==*b));
        }
    }
    #[test]
    fn pinned_response_id_does_not_discard_a_page_that_really_fits() {
        let one=replay_page(1,0,(1..=20).map(|next|frame(next,65536)).collect(),false);
        let other=replay_page(u64::MAX,0,(1..=20).map(|next|frame(next,65536)).collect(),false);
        assert!(one.output.len() >= other.output.len());
        assert!(!one.output.is_empty());
        assert!(one.fits_response(1));
        assert!(other.fits_response(u64::MAX));
    }
    #[test]
    fn binary_then_zero_exit_retains_order_and_kind() {
        let events=vec![frame(1,1),TerminalFrame{seq:2,data:vec![],exit:Some(Some(0))}];
        let page=replay_page(7,0,events,false);
        assert!(page.fits_response(7));assert_eq!(page.replayed,2);
        assert!(!page.output[0].is_exit());assert!(page.output[1].is_exit());
        assert_eq!(page.output[1].code,Some(0));
    }
    #[test]
    fn truncated_history_retains_exit_event_and_its_actual_cursor() {
        let frame=TerminalFrame { seq:7,data:Vec::new(),exit:Some(Some(0)) };
        let answer=replay_page(11,0,vec![frame],true);
        assert!(answer.gap);
        assert_eq!(answer.replayed,7);
        assert_eq!(answer.output.last().unwrap().kind,TermOutputKind::Exit);
        assert_eq!(answer.output[0].code,Some(0));
        assert!(answer.output[0].data.is_empty());
        let reconnect = replay_page(11, answer.replayed, Vec::new(), answer.gap);
        assert!(reconnect.output.is_empty());
        assert_eq!(reconnect.replayed,answer.replayed);
        assert!(answer.fits_response(11));
    }

    #[test]
    fn a_retention_or_paging_omission_is_reported_as_gap() {
        let first=frame(8,64*1024);
        let response=replay_page(0,0,vec![first.clone(),frame(9,64*1024)],true);
        assert!(response.gap);assert_eq!(response.output.first().map(|f|f.seq),Some(8));
        let next=replay_page(0,response.replayed,vec![first],true);
        assert!(next.gap);assert_eq!(next.replayed,8);assert_eq!(next.output.len(),1);
    }
}

pub(crate) type SharedTerms = Arc<Mutex<Terms>>;
pub(crate) fn shared(registry: Arc<Terminals>) -> SharedTerms { Arc::new(Mutex::new(Terms::new(Arc::new(crate::security::now_ms), registry))) }

#[cfg(test)]
mod lease_tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::time::Duration;

    fn fixture() -> (SharedTerms, Arc<Terminals>, Arc<AtomicI64>, PathBuf) {
        let registry = Arc::new(Terminals::new());
        let now = Arc::new(AtomicI64::new(10_000));
        let clock = now.clone();
        let terms = Arc::new(Mutex::new(Terms::new(Arc::new(move || clock.load(Ordering::SeqCst)), registry.clone())));
        let cwd = std::env::temp_dir().join(format!("awui-g3-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&cwd).unwrap();
        (terms, registry, now, cwd)
    }

    fn request(key: Option<&str>) -> TermOpenRequest {
        TermOpenRequest { cwd: String::new(), cols: 80, rows: 24, client_request_id: key.map(str::to_string) }
    }

    fn open(terms: &SharedTerms) -> TermOpenResponse {
        let cwd = terms.lock().unwrap().records.values().next().map(|(_, terminal)| terminal.cwd.clone())
            .unwrap_or_else(|| std::env::temp_dir().join(format!("awui-g3-{}", rand::random::<u64>())));
        std::fs::create_dir_all(&cwd).unwrap();
        terms.lock().unwrap().open("caller", cwd, &request(None), Some("/bin/sh".into()), None, Some(4)).unwrap()
    }

    fn attach(terms: &SharedTerms, id: &str) -> PollLease {
        let request = TermAttachRequest { term_id: id.into(), after_seq: 0, viewer_id: "viewer".into(), stream: None, wait: Some(true) };
        let terms_for_attach = terms.clone();
        let (_, _, lease) = terms_for_attach.lock().unwrap().attach("caller", &request, 1, &terms_for_attach).unwrap();
        lease
    }

    #[test]
    fn eviction_and_truncation_keep_one_ordered_history_and_its_exit() {
        let (terms, _, _, _) = fixture();
        let opened = open(&terms);
        let mut terms = terms.lock().unwrap();
        for _ in 0..(MAX_REPLAY_BYTES / MAX_FRAME_BYTES) + 2 {
            terms.output(&opened.term_id, TerminalEvent::Data(vec![0xff; MAX_FRAME_BYTES]));
        }
        terms.output(&opened.term_id, TerminalEvent::Exit(Some(0)));
        let terminal = &terms.records.get(&opened.term_id).unwrap().1;
        assert_eq!(terminal.bytes, MAX_REPLAY_BYTES);
        assert_eq!(terminal.frames.back().unwrap().exit, Some(Some(0)));
        assert!(!terminal.frames.iter().take(terminal.frames.len() - 1).any(|frame| frame.exit.is_some()));
        let request = TermAttachRequest { term_id: opened.term_id.clone(), after_seq: 0, viewer_id: "retained".into(), stream: None, wait: Some(false) };
        let first = terms.replay("caller", &request, 1).unwrap();
        assert!(first.gap);
        assert!(!first.output.is_empty());
        assert!(first.output.iter().all(|frame| !frame.is_exit()));
        assert!(first.fits_response(1));
        let mut cursor = first.replayed;
        loop {
            let page = terms.replay("caller", &TermAttachRequest { after_seq: cursor, ..request.clone() }, 1).unwrap();
            assert!(page.fits_response(1));
            assert_eq!(page.replayed, page.output.last().map_or(cursor, |frame| frame.seq));
            cursor = page.replayed;
            if page.output.last().is_some_and(TermOutputFrame::is_exit) {
                assert_eq!(page.output.last().unwrap().code, Some(0));
                break;
            }
        }
        let last_seq = terms.records.get(&opened.term_id).unwrap().1.last_seq;
        assert_eq!(cursor, last_seq);
        terms.truncate_replay(&opened.term_id);
        let page = terms.replay("caller", &TermAttachRequest { after_seq: 0, ..request }, 1).unwrap();
        assert!(page.gap);
        assert_eq!(page.replayed, cursor);
        assert_eq!(page.output.len(), 1);
        assert!(page.output[0].is_exit());
        assert_eq!(page.output[0].code, Some(0));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_and_replaced_polls_release_only_their_generation() {
        let (terms, _, _, _) = fixture();
        let opened = open(&terms);
        let cancelled = tokio::spawn({ let terms = terms.clone(); let id = opened.term_id.clone(); async move { attach(&terms, &id) } }).await.unwrap();
        drop(cancelled);
        assert_eq!(terms.lock().unwrap().viewer_count(&opened.term_id, "viewer"), Some((0, Some(10_000))));

        let older = attach(&terms, &opened.term_id);
        let mut newer = attach(&terms, &opened.term_id);
        drop(older);
        assert_eq!(terms.lock().unwrap().viewer_count(&opened.term_id, "viewer"), Some((1, None)), "older completion detached the replacement");
        newer.live.close();
        drop(newer);
        terms.lock().unwrap().reap_at(10_000 + DETACHED_TTL_MS);
        assert!(terms.lock().unwrap().viewer_count(&opened.term_id, "viewer").is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn close_both_reaps_and_shutdown_forget_the_registry_and_output_task() {
        let (terms, registry, _, _) = fixture();
        let opened = open(&terms);
        let (_sender, mut receiver) = mpsc::channel::<()>(1);
        let task = tokio::spawn(async move { receiver.recv().await });
        terms.lock().unwrap().track_output(&opened.term_id, task.abort_handle());
        terms.lock().unwrap().close("caller", &TermIdRequest { term_id: opened.term_id.clone(), viewer_id: None }).unwrap();
        assert_eq!(registry.count_for_test(), 0);
        assert!(task.await.unwrap_err().is_cancelled(), "close did not cancel the shell output task");

        for _ in 0..12 {
            let opened = open(&terms);
            terms.lock().unwrap().close("caller", &TermIdRequest { term_id: opened.term_id, viewer_id: None }).unwrap();
        }
        assert_eq!(registry.count_for_test(), 0, "closed PTYs accumulate across repeats");

        let detached = open(&terms);
        let detached_job = tracked_job(&terms, &detached.term_id);
        tokio::task::yield_now().await;
        terms.lock().unwrap().reap_at(10_000 + DETACHED_TTL_MS);
        assert!(registry.get(&detached.term_id).is_none());
        assert!(detached_job.await.unwrap_err().is_cancelled(), "detached reap did not cancel output");
        let next = open(&terms);
        let shutdown_job = tracked_job(&terms, &next.term_id);
        tokio::task::yield_now().await;
        terms.lock().unwrap().reap();
        assert_eq!(registry.count_for_test(), 1, "young live shells survive the ordinary reap");
        terms.lock().unwrap().shutdown();
        assert_eq!(registry.count_for_test(), 0);
        assert!(shutdown_job.await.unwrap_err().is_cancelled(), "shutdown did not cancel output");
        assert_eq!(terms.lock().unwrap().records.len(), 0);
        assert!(registry.get(&next.term_id).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_duplicate_opens_create_one_pty_and_a_closed_receipt_stays_closed() {
        let (terms, registry, _, cwd) = fixture();
        let request = TermOpenRequest { cwd: cwd.to_string_lossy().into_owned(), cols: 80, rows: 24, client_request_id: Some("ordered-open-key".into()) };
        let mut attempts = Vec::new();
        for _ in 0..8 {
            let terms = terms.clone();
            let cwd = cwd.clone();
            let request = request.clone();
            attempts.push(tokio::spawn(async move { tokio::task::yield_now().await; terms.lock().unwrap().open("caller", cwd, &request, Some("/bin/sh".into()), None, Some(4)) }));
        }
        let opened = futures_join_all(attempts).await;
        let first = opened[0].as_ref().unwrap().term_id.clone();
        assert!(opened.iter().all(|response| response.as_ref().unwrap().term_id == first));
        assert_eq!(registry.count_for_test(), 1);
        terms.lock().unwrap().close("caller", &TermIdRequest { term_id: first, viewer_id: None }).unwrap();
        let error = terms.lock().unwrap().open("caller", cwd, &request, Some("/bin/sh".into()), None, Some(4)).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(registry.count_for_test(), 0);
    }

    fn tracked_job(terms: &SharedTerms, id: &str) -> tokio::task::JoinHandle<()> {
        let (_sender, receiver) = mpsc::channel::<()>(1);
        let task = tokio::spawn(async move { let _receiver = receiver; std::future::pending::<()>().await });
        terms.lock().unwrap().track_output(id, task.abort_handle());
        task
    }

    async fn futures_join_all(tasks: Vec<tokio::task::JoinHandle<Result<TermOpenResponse, LinkError>>>) -> Vec<Result<TermOpenResponse, LinkError>> {
        let mut answers = Vec::new();
        for task in tasks { answers.push(tokio::time::timeout(Duration::from_secs(5), task).await.unwrap().unwrap()); }
        answers
    }
}
