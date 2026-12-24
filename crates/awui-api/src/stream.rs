//! Chat stream replay and retry decisions. The server sends a snapshot on a replay gap;
//! this core never infers that itself. A frame's cursor advances only after valid JSON.
use crate::http::{ApiError, Req, path_segment};
use crate::sse::{FrameParser, ParseOutcome};
use crate::types::{ChatEvent, ChatSnapshot};
use std::time::Duration;

pub const HEARTBEAT_DEAD_MS: u64 = 45_000;
const INITIAL_RETRY_MS: u64 = 500;
const MAX_RETRY_MS: u64 = 10_000;

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    Connected { reconnected: bool },
    Snapshot { id: Option<u64>, snapshot: Box<ChatSnapshot> },
    Event { id: Option<u64>, event: Box<ChatEvent> },
    Heartbeat,
    Reconnecting { delay: Duration },
    Error(ApiError),
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamRequest {
    pub request: Req,
    pub last_event_id: Option<u64>,
    pub reconnected: bool,
}

#[derive(Debug)]
pub struct Reconnect {
    chat_id: String,
    cursor: Option<u64>,
    parser: FrameParser,
    pending: VecDeque<Result<StreamEvent, ApiError>>,
    retry_ms: u64,
    opened: bool,
    disposed: bool,
}
use std::collections::VecDeque;

impl Reconnect {
    pub fn new(chat_id: impl Into<String>, last_event_id: Option<u64>) -> Self {
        Self { chat_id: chat_id.into(), cursor: last_event_id, parser: FrameParser::new(), pending: VecDeque::new(), retry_ms: INITIAL_RETRY_MS, opened: false, disposed: false }
    }

    /// A browser can use the query cursor if it cannot set Last-Event-ID. Both name the
    /// same replay request; a stale gap is resolved by the server's snapshot.
    pub fn request(&self) -> StreamRequest {
        let mut request = Req::get(format!("/api/chats/{}/events", path_segment(&self.chat_id)));
        if let Some(cursor) = self.cursor { request = request.with_query("lastEventId", cursor.to_string()); }
        StreamRequest { request, last_event_id: self.cursor, reconnected: self.opened }
    }

    /// Header application belongs to a transport; this core does not hold credentials.
    pub fn opened(&mut self) {
        self.retry_ms = INITIAL_RETRY_MS;
        let reconnected = self.opened;
        self.opened = true;
        self.pending.push_back(Ok(StreamEvent::Connected { reconnected }));
        self.parser.reset();
    }

    pub fn last_event_id(&self) -> Option<u64> { self.cursor }
    /// Advance the replay cursor, never backwards: a stale or reordered frame id cannot move it
    /// behind a frame already seen (a snapshot may reset it).
    fn advance_cursor(&mut self, id: u64) {
        if self.cursor.is_none_or(|current| id > current) { self.cursor = Some(id); }
    }
    pub fn disposed(&self) -> bool { self.disposed }
    pub fn stop(&mut self) { self.disposed = true; self.parser.reset(); }
    pub fn bytes_remaining(&self) -> usize { self.parser.bytes_remaining() }
    pub fn has_pending(&self) -> bool { !self.pending.is_empty() }
    pub fn heartbeat_expired(&self, idle_ms: u64) -> bool { idle_ms > HEARTBEAT_DEAD_MS }

    /// Parser errors preserve the prefix event queue, so an incomplete frame's declared id
    /// can never become a valid replay cursor.
    pub fn push(&mut self, bytes: &[u8]) {
        match self.parser.push(bytes) {
            Ok(()) => {}
            Err(error) => self.pending.push_back(Err(error)),
        }
        loop {
            match self.parser.next() {
                Ok(ParseOutcome::Frame(frame)) => {
                    let id = match frame.id.as_deref().map(str::parse::<u64>).transpose() {
                        Ok(id) => id,
                        Err(_) => { self.pending.push_back(Err(ApiError::Decode("SSE id is not a nonnegative integer".into()))); break; }
                    };
                    if frame.event == "heartbeat" || (frame.event == "message" && frame.data.is_empty()) {
                        self.pending.push_back(Ok(StreamEvent::Heartbeat));
                        continue;
                    }
                    if frame.event != "chat" {
                        if let Some(id) = id { self.advance_cursor(id); }
                        self.pending.push_back(Ok(StreamEvent::Event { id, event: Box::new(ChatEvent::Other(serde_json::json!({ "event": frame.event, "data": frame.data }))) }));
                        continue;
                    }
                    match serde_json::from_str::<ChatEvent>(&frame.data) {
                        Ok(ChatEvent::Snapshot { snapshot }) => {
                            // A snapshot is the server's coherent cursor and may reset it; events only move forward.
                            // A snapshot kept in the log carries the cursor before its own frame: the frame's id is the newer one.
                            self.cursor = Some(id.unwrap_or(snapshot.last_event_id));
                            self.pending.push_back(Ok(StreamEvent::Snapshot { id, snapshot }));
                        }
                        Ok(event) => {
                            if let Some(id) = id { self.advance_cursor(id); }
                            if matches!(&event, ChatEvent::Disposed { .. }) { self.disposed = true; }
                            self.pending.push_back(Ok(StreamEvent::Event { id, event: Box::new(event) }));
                        }
                        Err(error) => self.pending.push_back(Err(ApiError::Decode(format!("chat SSE JSON: {error}")))),
                    }
                }
                Ok(ParseOutcome::None) => break,
                Err(error) => { self.pending.push_back(Err(error)); break; }
            }
        }
    }

    pub fn next(&mut self) -> Result<Option<StreamEvent>, ApiError> {
        if let Some(event) = self.pending.pop_front() { return event.map(Some); }
        if self.disposed { return Ok(Some(StreamEvent::Finished)); }
        Ok(None)
    }

    /// EOF never discards a complete final frame. The caller must drain `next` before retrying.
    pub fn end_of_stream(&mut self) {
        if !self.parser.is_empty() { self.pending.push_back(Err(ApiError::Decode("SSE frame ended before its blank line".into()))); }
        self.parser.reset();
    }

    /// Existing browser policy: 50–100% jitter over 0.5s, 1s, 2s, 4s, 8s then 10s.
    pub fn reconnect(&mut self, random: f64) -> StreamEvent {
        self.parser.reset();
        let jitter = if random.is_finite() { random.clamp(0.0, 1.0) } else { 0.5 };
        let delay = (self.retry_ms as f64 * (0.5 + jitter * 0.5)).round() as u64;
        self.retry_ms = self.retry_ms.saturating_mul(2).min(MAX_RETRY_MS);
        StreamEvent::Reconnecting { delay: Duration::from_millis(delay) }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(id: u64) -> Vec<u8> { format!("id: {id}\nevent: chat\ndata: {{\"type\":\"title\",\"title\":\"title-{id}\",\"sessionId\":null}}\n\n").into_bytes() }

    #[test]
    fn cursor_advances_only_for_valid_json() {
        let mut core = Reconnect::new("a/b", None);
        core.push(&title(1));
        assert!(matches!(core.next(), Ok(Some(StreamEvent::Event { .. }))));
        core.push(b"id: 999\nevent: chat\ndata: not-json\n\n");
        assert!(core.next().is_err());
        assert_eq!(core.request().last_event_id, Some(1));
        assert_eq!(core.request().request.path, "/api/chats/a%2Fb/events");
    }

    #[test]
    fn injected_jitter_bounds_all_retry_tiers() {
        for (random, expected) in [(0.0, [250, 500, 1000, 2000, 4000, 5000, 5000]), (1.0, [500, 1000, 2000, 4000, 8000, 10000, 10000])] {
            let mut core = Reconnect::new("chat", None);
            for expected in expected {
                assert_eq!(core.reconnect(random), StreamEvent::Reconnecting { delay: Duration::from_millis(expected) });
            }
        }
    }

    #[test]
    fn snapshots_and_disposals_keep_their_cursor_and_terminal_state() {
        let mut core = Reconnect::new("chat", Some(10));
        core.push(&[include_bytes!("../tests/fixtures/stale-snapshot-frame.txt").as_slice(), b"\n\n"].concat());
        assert!(matches!(core.next(), Ok(Some(StreamEvent::Heartbeat))));
        assert!(matches!(core.next(), Ok(Some(StreamEvent::Snapshot { .. }))));
        assert_eq!(core.last_event_id(), Some(43));
        core.push(b"id: 42\nevent: chat\ndata: {\"type\":\"disposed\",\"reason\":\"closed\"}\n\n");
        core.next().unwrap();
        assert_eq!(core.next().unwrap(), Some(StreamEvent::Finished));
    }

    #[test]
    fn incomplete_frame_does_not_claim_its_id_and_heartbeat_is_injected() {
        let mut core = Reconnect::new("chat", None);
        core.push(b"id: 999\nevent: chat\ndata: unfinished");
        core.end_of_stream();
        assert!(core.next().is_err());
        assert_eq!(core.last_event_id(), None);
        assert!(!core.heartbeat_expired(45_000));
        assert!(core.heartbeat_expired(45_001));
    }

    #[test]
    fn an_out_of_order_event_id_cannot_move_the_cursor_back() {
        let mut core = Reconnect::new("chat", Some(5));
        core.push(&title(9));
        assert!(matches!(core.next(), Ok(Some(StreamEvent::Event { .. }))));
        assert_eq!(core.last_event_id(), Some(9));
        // A stale, reordered frame: apply it, but never resume behind a frame already seen.
        core.push(&title(4));
        assert!(matches!(core.next(), Ok(Some(StreamEvent::Event { .. }))));
        assert_eq!(core.last_event_id(), Some(9));
    }
}
