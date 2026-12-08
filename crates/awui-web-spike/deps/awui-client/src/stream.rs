//! Incremental SSE decoding and a thread-owned reconnecting chat stream.
//! Bounded buffered reads preserve partial frames, suspend for StopHandle checks,
//! and cap each message at 4 MiB. Replay cursor advances only after valid JSON.
use crate::client::{Client, ClientError, ExtraHeader, path_segment, server_error};
use crate::types::{ChatEvent, ChatSnapshot};
use std::io::{self, Read};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Largest one SSE frame, including its id, event name, and payload (4 MiB).
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
const HEARTBEAT_DEAD: Duration = Duration::from_secs(45);

/// One native-facing notification. Chat events keep the SSE cursor for audit and reconnection.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    Connected {
        reconnected: bool,
    },
    Snapshot {
        id: Option<u64>,
        snapshot: Box<ChatSnapshot>,
    },
    Event {
        id: Option<u64>,
        event: Box<ChatEvent>,
    },
    Heartbeat,
    Reconnecting {
        delay: Duration,
    },
    /// Transient errors precede a reconnect. Cursor does not include a frame that failed to parse.
    Error(ClientError),
    Finished,
}

/// The outcome of one poll. A timeout is not a disconnect and must not cause a retry loop.
enum FrameRead {
    Frame(SseFrame),
    Timeout,
    Eof,
}

/// A complete size-bounded SSE message. Multiple data lines join with a newline per SSE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFrame {
    pub id: Option<String>,
    pub event: String,
    pub data: String,
}

/// One chat connection. Use `spawn_chat_stream` when the native UI should receive it on a channel.
pub struct ChatStream {
    base: String,
    header: Option<ExtraHeader>,
    agent: ureq::Agent,
    chat_id: String,
    cursor: Option<u64>,
    last_alive: Instant,
    connected: Option<bool>,
    replay_cursor: Option<u64>,
    buffered: Vec<u8>,
    scanned: usize,
    reader: Option<ureq::BodyReader<'static>>,
    first_connection: bool,
    retry: Duration,
    eof: bool,
    disposed: bool,
}

impl ChatStream {
    /// Connect with an optional prior cursor. None makes the server send its whole snapshot.
    pub fn connect(
        client: &Client,
        chat_id: &str,
        last_event_id: Option<u64>,
    ) -> Result<Self, ClientError> {
        let config = client.stream_config();
        let mut stream = Self {
            base: config.base,
            header: config.header,
            agent: config.agent,
            chat_id: chat_id.to_string(),
            cursor: last_event_id,
            last_alive: Instant::now(),
            replay_cursor: last_event_id,
            buffered: Vec::new(),
            scanned: 0,
            connected: None,
            reader: None,
            first_connection: true,
            retry: Duration::from_millis(500),
            eof: false,
            disposed: false,
        };
        stream.open()?;
        Ok(stream)
    }

    /// Read one event. `Ok(None)` is a bounded idle poll, not an ended connection.
    /// Call `next_event` again, or `run` to own reconnection on a worker thread.
    pub fn next_event(&mut self) -> Result<Option<StreamEvent>, ClientError> {
        if self.eof {
            // run() reconnects an ordinary EOF; manual consumers may call open again too.
            return Ok(None);
        }
        if self.disposed {
            return Ok(Some(StreamEvent::Finished));
        }
        if let Some(reconnected) = self.connected.take() {
            return Ok(Some(StreamEvent::Connected { reconnected }));
        }
        if self.reader.is_none() {
            // Reconnection belongs to run(), after it has observed the stream boundary.
            // Opening and draining a new connection inside one call can eat a closed replay.
            return Ok(None);
        }
        if self.last_alive.elapsed() > HEARTBEAT_DEAD {
            return Err(ClientError::Transport(
                "chat SSE heartbeat timed out".into(),
            ));
        }
        match self.read_frame()? {
            FrameRead::Frame(frame) => self.decode_frame(frame).map(Some),
            FrameRead::Timeout => Ok(None),
            FrameRead::Eof => {
                self.eof = true;
                Ok(None)
            }
        }
    }

    /// Drive the connection on one caller-owned thread. Only EOF, decode failure, network
    /// failure, or an expired heartbeat retries. Idle read timeouts just check the stop flag.
    pub fn run(mut self, tx: &mpsc::Sender<StreamEvent>, stopped: &AtomicBool) {
        while !stopped.load(Ordering::Relaxed) && !self.disposed {
            match self.next_event() {
                Ok(Some(event)) => {
                    if tx.send(event).is_err() {
                        break;
                    }
                }
                Ok(None) if self.eof && self.buffered.is_empty() => {
                    self.reconnect(tx, stopped, None)
                }
                Ok(None) => {}
                Err(error) => self.reconnect(tx, stopped, Some(error)),
            }
        }
        let _ = tx.send(StreamEvent::Finished);
    }

    fn open(&mut self) -> Result<(), ClientError> {
        let url = format!(
            "{}/api/chats/{}/events",
            self.base,
            path_segment(&self.chat_id)
        );
        let mut request = self.agent.get(&url).header("Accept", "text/event-stream");
        if let Some(header) = &self.header {
            request = request.header(&header.name, &header.value);
        }
        if let Some(cursor) = self.replay_cursor {
            request = request.header("Last-Event-ID", cursor.to_string());
        }

        let response = request
            .call()
            .map_err(|error| ClientError::Transport(error.to_string()))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let bytes = read_error_body(response.into_body().into_reader())?;
            return Err(server_error(status, &bytes));
        }
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        if !content_type.starts_with("text/event-stream") {
            return Err(ClientError::Decode(
                "chat stream is not text/event-stream".into(),
            ));
        }
        self.eof = false;
        self.reader = Some(
            response
                .into_body()
                .into_with_config()
                .limit((MAX_FRAME_BYTES * 4) as u64)
                .reader(),
        );
        self.last_alive = Instant::now();
        self.retry = Duration::from_millis(500);
        self.connected = Some(!self.first_connection);
        self.first_connection = false;
        Ok(())
    }

    fn read_frame(&mut self) -> Result<FrameRead, ClientError> {
        if let Some(length) = frame_end(&self.buffered) {
            let bytes = self.buffered.drain(..length).collect::<Vec<_>>();
            self.scanned = self.buffered.len();
            return Ok(FrameRead::Frame(parse_frame(&bytes)?));
        }
        let Some(reader) = self.reader.as_mut() else {
            return Ok(FrameRead::Timeout);
        };
        let mut block = [0_u8; 128 * 1024];

        loop {
            match reader.read(&mut block) {
                Ok(0) if self.buffered.is_empty() => {
                    self.reader = None;
                    return Ok(FrameRead::Eof);
                }
                Ok(0) => {
                    self.reader = None;
                    self.buffered.clear();
                    self.scanned = 0;
                    return Err(ClientError::Decode(
                        "SSE frame ended before its blank line".into(),
                    ));
                }
                Ok(count) => {
                    self.last_alive = Instant::now();

                    let remaining = MAX_FRAME_BYTES
                        .saturating_add(1)
                        .saturating_sub(self.buffered.len());

                    self.buffered
                        .extend_from_slice(&block[..count.min(remaining)]);
                    let prefix = self.scanned.saturating_sub(3);
                    if let Some(length) =
                        frame_end(&self.buffered[prefix..]).map(|length| prefix + length)
                    {
                        if length > MAX_FRAME_BYTES {
                            self.reader = None;
                            self.buffered.clear();
                            self.scanned = 0;
                            return Err(ClientError::Decode("SSE frame exceeds 4 MiB".into()));
                        }
                        let bytes = self.buffered.drain(..length).collect::<Vec<_>>();
                        self.scanned = self.buffered.len();
                        return Ok(FrameRead::Frame(parse_frame(&bytes)?));
                    }
                    self.scanned = self.buffered.len();
                    if self.buffered.len() > MAX_FRAME_BYTES {
                        self.reader = None;
                        self.buffered.clear();
                        self.scanned = 0;
                        return Err(ClientError::Decode("SSE frame exceeds 4 MiB".into()));
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(FrameRead::Timeout);
                }
                Err(error) => {
                    self.reader = None;
                    self.buffered.clear();
                    self.scanned = 0;
                    return Err(ClientError::Transport(error.to_string()));
                }
            }
        }
    }

    fn decode_frame(&mut self, frame: SseFrame) -> Result<StreamEvent, ClientError> {
        self.last_alive = Instant::now();
        if frame.event == "heartbeat" {
            return Ok(StreamEvent::Heartbeat);
        }
        if frame.event == "message" && frame.data.is_empty() {
            // `retry: 2000` and comments keep the connection alive; neither is a chat payload.
            return Ok(StreamEvent::Heartbeat);
        }
        let id = frame
            .id
            .as_deref()
            .map(str::parse::<u64>)
            .transpose()
            .map_err(|_| ClientError::Decode("SSE id is not a nonnegative integer".into()))?;
        if frame.event != "chat" {
            if let Some(id) = id {
                self.cursor = Some(id);
            }
            return Ok(StreamEvent::Event {
                id,
                event: Box::new(ChatEvent::Other(
                    serde_json::json!({ "event": frame.event, "data": frame.data }),
                )),
            });
        }

        let event: ChatEvent = serde_json::from_str(&frame.data)
            .map_err(|error| ClientError::Decode(format!("chat SSE JSON: {error}")))?;
        match event {
            ChatEvent::Snapshot { snapshot } => {
                // Snapshot construction may observe broadcast changes after the frame id. Cursor
                // must describe the state actually delivered, so always prefer its own log cursor.
                self.cursor = Some(snapshot.last_event_id);
                Ok(StreamEvent::Snapshot { id, snapshot })
            }
            event => {
                if let Some(id) = id {
                    self.cursor = Some(id);
                }
                if matches!(&event, ChatEvent::Disposed { .. }) {
                    self.disposed = true;
                }
                Ok(StreamEvent::Event {
                    id,
                    event: Box::new(event),
                })
            }
        }
    }

    fn reconnect(
        &mut self,
        tx: &mpsc::Sender<StreamEvent>,
        stopped: &AtomicBool,
        error: Option<ClientError>,
    ) {
        self.reader = None;
        self.buffered.clear();
        self.scanned = 0;
        self.replay_cursor = self.cursor;
        if stopped.load(Ordering::Relaxed) {
            return;
        }
        // EOF remains set through the retry wait, then resets on a successful open.
        if let Some(error) = error
            && tx.send(StreamEvent::Error(error)).is_err()
        {
            return;
        }
        if tx
            .send(StreamEvent::Reconnecting { delay: self.retry })
            .is_err()
        {
            return;
        }
        let until = Instant::now() + self.retry;
        self.retry = (self.retry * 2).min(Duration::from_secs(10));
        while !stopped.load(Ordering::Relaxed) && Instant::now() < until {
            thread::park_timeout(Duration::from_millis(25));
        }
        if stopped.load(Ordering::Relaxed) {
            return;
        }
        if let Err(error) = self.open() {
            let _ = tx.send(StreamEvent::Error(error));
        }
    }
}

/// A stop signal that also wakes a thread currently parked for reconnect backoff.
pub struct StopHandle {
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    shutdown: Option<Box<dyn FnOnce() + Send>>,
}

impl StopHandle {
    /// Stop the worker and wait for its final channel notification.
    pub fn stop(mut self) {
        self.shutdown();
        self.join_inner();
    }
    /// Stop immediately: shutdown interrupts the socket read as well as the retry wait.
    pub fn shutdown(&mut self) {
        self.signal();
        if let Some(shutdown) = self.shutdown.take() {
            shutdown();
        }
    }

    /// Signal without consuming the handle. Safe to call more than once.
    pub fn signal(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }

    fn join_inner(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for StopHandle {
    fn drop(&mut self) {
        self.shutdown();
        // Do not join from a UI destructor: bounded socket reads finish independently.
    }
}

/// Spawn reconnecting chat SSE on a plain thread with no authentication or extra header.
pub fn spawn_chat_stream(
    base: impl Into<String>,
    chat_id: impl Into<String>,
    last_event_id: Option<u64>,
) -> (mpsc::Receiver<StreamEvent>, StopHandle) {
    spawn_chat_stream_with_client(Client::builder(base), chat_id.into(), last_event_id)
}

/// The same stream with a builder's extra header shared across every reconnect.
pub fn spawn_chat_stream_with_client(
    builder: crate::client::ClientBuilder,
    chat_id: String,
    last_event_id: Option<u64>,
) -> (mpsc::Receiver<StreamEvent>, StopHandle) {
    let (tx, rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();
    let stopped = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stopped);
    let thread = thread::spawn(move || {
        let client = match builder.build() {
            Ok(client) => client,
            Err(error) => {
                let _ = ready_tx.send(None);
                let _ = tx.send(StreamEvent::Error(error));
                let _ = tx.send(StreamEvent::Finished);
                return;
            }
        };
        let agent = client.stream_config().agent;
        let _ = ready_tx.send(Some(move || agent.shutdown()));
        match ChatStream::connect(&client, &chat_id, last_event_id) {
            Ok(stream) => stream.run(&tx, &stop_flag),
            Err(error) => {
                let _ = tx.send(StreamEvent::Error(error));
                let _ = tx.send(StreamEvent::Finished);
            }
        }
    });
    let shutdown = ready_rx
        .recv_timeout(Duration::from_secs(10))
        .ok()
        .flatten()
        .map(|shutdown| Box::new(shutdown) as Box<dyn FnOnce() + Send>);
    (
        rx,
        StopHandle {
            stopped,
            thread: Some(thread),
            shutdown,
        },
    )
}

/// Find a whole SSE frame, allowing either LF or CRLF lines, never joining two messages.
fn frame_end(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(2)
        .position(|pair| pair == b"\n\n")
        .map(|index| index + 2)
        .or_else(|| {
            bytes
                .windows(4)
                .position(|window| window == b"\r\n\r\n")
                .map(|index| index + 4)
        })
}

fn parse_frame(bytes: &[u8]) -> Result<SseFrame, ClientError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| ClientError::Decode(format!("SSE is not UTF-8: {error}")))?;
    let mut id = None;
    let mut event = String::from("message");
    let mut data = Vec::new();
    for line in text.lines() {
        if line.starts_with(':') {
            continue;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "id" => id = Some(value.to_string()),
            "event" => event = value.to_string(),
            "data" => data.push(value),
            _ => {}
        }
    }
    Ok(SseFrame {
        id,
        event,
        data: data.join("\n"),
    })
}

fn read_error_body(reader: impl Read) -> Result<Vec<u8>, ClientError> {
    let mut reader = reader.take(crate::client::MAX_BODY_BYTES as u64 + 1);
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| ClientError::Transport(error.to_string()))?;
    if bytes.len() > crate::client::MAX_BODY_BYTES {
        return Err(ClientError::Decode("error response exceeds 16 MiB".into()));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn multiline_data_and_crlf_are_one_sse_frame() {
        let frame = parse_frame(b"id: 42\r\nevent: chat\r\ndata: {\"type\":\"title\",\r\ndata: \"title\":\"Hi\"}\r\n\r\n").unwrap();
        assert_eq!(frame.id.as_deref(), Some("42"));
        assert_eq!(frame.data, "{\"type\":\"title\",\n\"title\":\"Hi\"}");
    }

    #[test]
    fn comments_have_no_data_effect_and_no_false_frame() {
        let frame = parse_frame(b": keepalive\n\n").unwrap();
        assert_eq!(frame.event, "message");
        assert!(frame.data.is_empty());
        assert_eq!(frame_end(b"data: x\r\n\r\nrest"), Some(11));
        assert_eq!(frame_end(b"data: x\r\nmore"), None);
    }
    #[test]
    fn retry_control_is_not_a_second_json_document() {
        let client = Client::new("http://127.0.0.1:4783").unwrap();
        let config = client.stream_config();
        let mut stream = ChatStream {
            base: config.base,
            header: None,
            agent: config.agent,
            chat_id: "chat".into(),
            cursor: None,
            last_alive: Instant::now(),
            connected: None,
            replay_cursor: None,
            buffered: Vec::new(),
            scanned: 0,
            reader: None,
            first_connection: true,
            retry: Duration::from_millis(500),
            eof: false,
            disposed: false,
        };
        let parsed = parse_frame(b"retry: 2000\n\n").unwrap();
        assert!(matches!(
            stream.decode_frame(parsed),
            Ok(StreamEvent::Heartbeat)
        ));
    }

    /// A real socket ends after one valid event. The second connection must name id 1 and
    /// send only id 2; the assertion would fail if idle polling or a disconnect skipped it.
    #[test]
    fn fixture_json_text_is_complete() {
        let text = format!(
            "{{\"type\":\"snapshot\",\"snapshot\":{}}}",
            include_str!("../tests/fixtures/chat-empty.json")
        );
        let event: ChatEvent = serde_json::from_str(&text).unwrap();
        assert!(matches!(event, ChatEvent::Snapshot { .. }));
    }

    #[test]
    fn complete_final_snapshot_is_decoded_before_eof() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut header = [0; 4096];
            let _ = socket.read(&mut header).unwrap();
            let mut body = b"retry: 2000\n\n".to_vec();
            body.extend_from_slice(include_bytes!("../tests/fixtures/snapshot-frame.txt"));
            body.push(b'\n');
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).unwrap();
            socket.write_all(&body).unwrap();
        });
        let client = Client::new(format!("http://{address}")).unwrap();
        let mut stream = ChatStream::connect(&client, "chat", None).unwrap();
        let mut snapshots = 0;
        loop {
            match stream.next_event() {
                Ok(Some(StreamEvent::Snapshot { id, snapshot })) => {
                    assert_eq!(id, Some(0));
                    assert_eq!(snapshot.last_event_id, 0);
                    snapshots += 1;
                    break;
                }
                Ok(Some(_)) => {}
                Ok(None) => {}
                Err(error) => panic!("final snapshot failed: {error}"),
            }
        }
        assert_eq!(snapshots, 1);
        worker.join().unwrap();
    }

    #[test]
    fn real_retry_then_snapshot_then_item_keeps_frame_boundaries() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut header = Vec::new();
            let mut byte = [0; 1];
            while !header.ends_with(b"\r\n\r\n") {
                socket.read_exact(&mut byte).unwrap();
                header.push(byte[0]);
            }
            let mut body = b"retry: 2000\n\n".to_vec();
            body.extend_from_slice(include_bytes!("../tests/fixtures/snapshot-frame.txt"));
            body.extend_from_slice(b"\n");
            body.extend_from_slice(include_bytes!("../tests/fixtures/item-frame.txt"));
            body.extend_from_slice(b"\n");
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).unwrap();
            socket.write_all(&body).unwrap();
        });
        let (events, stop) = spawn_chat_stream(format!("http://{address}"), "chat", None);
        let mut decoded = Vec::new();
        while decoded.len() < 2 {
            match events.recv_timeout(Duration::from_secs(3)).unwrap() {
                StreamEvent::Snapshot { .. } => decoded.push("snapshot"),
                StreamEvent::Event { event, .. }
                    if matches!(event.as_ref(), ChatEvent::Item { .. }) =>
                {
                    decoded.push("item")
                }
                StreamEvent::Error(error) => panic!("recorded stream failed: {error}"),
                StreamEvent::Finished => panic!("ended after {decoded:?}"),
                _ => {}
            }
        }
        stop.stop();
        worker.join().unwrap();
        assert_eq!(decoded, ["snapshot", "item"]);
    }

    #[test]
    fn concatenated_fixture_frames_parse_one_at_a_time() {
        let mut bytes = b"retry: 2000\n\n".to_vec();
        bytes.extend_from_slice(include_bytes!("../tests/fixtures/snapshot-frame.txt"));
        bytes.extend_from_slice(b"\n");
        let first_end = frame_end(&bytes).unwrap();
        let retry = parse_frame(&bytes[..first_end]).unwrap();
        assert!(retry.data.is_empty());
        bytes.drain(..first_end);
        let second_end = frame_end(&bytes).unwrap();
        let snapshot = parse_frame(&bytes[..second_end]).unwrap();
        assert_eq!(snapshot.event, "chat");
        let event: ChatEvent = serde_json::from_str(&snapshot.data).unwrap();
        assert!(matches!(event, ChatEvent::Snapshot { .. }));
    }

    #[test]
    fn eof_reconnects_with_the_last_decoded_id() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (seen_tx, seen_rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            for connection in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                loop {
                    let count = socket.read(&mut buffer).unwrap();
                    request.extend_from_slice(&buffer[..count]);
                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                let request = String::from_utf8(request).unwrap();
                seen_tx.send(request).unwrap();
                let id = connection + 1;
                let title = format!("title-{id}");
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nid: {id}\nevent: chat\ndata: {{\"type\":\"title\",\"title\":\"{title}\",\"sessionId\":null}}\n\n"
                );
                socket.write_all(response.as_bytes()).unwrap();
            }
        });
        let (events, stop) = spawn_chat_stream(format!("http://{address}"), "chat", None);
        let mut titles = Vec::new();
        for _ in 0..2 {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match events.recv_timeout(Duration::from_secs(1)).unwrap() {
                    StreamEvent::Event { event, .. }
                        if matches!(event.as_ref(), ChatEvent::Title { .. }) =>
                    {
                        let ChatEvent::Title { title, .. } = *event else {
                            unreachable!("title was just matched")
                        };
                        titles.push(title);
                        break;
                    }
                    StreamEvent::Error(error) => panic!("stream: {error}"),
                    StreamEvent::Finished => panic!("stream ended too early"),
                    _ if Instant::now() > deadline => panic!("title did not arrive"),
                    _ => {}
                }
            }
        }
        stop.stop();
        worker.join().unwrap();
        assert_eq!(titles, ["title-1", "title-2"]);
        let first = seen_rx.recv().unwrap();
        let second = seen_rx.recv().unwrap();
        assert!(
            !first.to_ascii_lowercase().contains("last-event-id:"),
            "first header: {first}"
        );
        assert!(
            second.to_ascii_lowercase().contains("last-event-id: 1\r\n"),
            "second header: {second}"
        );
    }
}
