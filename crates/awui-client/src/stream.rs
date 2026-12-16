//! Thread-owned blocking chat transport over `awui-api::Reconnect`.
//! This module owns socket reads, heartbeat time, jitter, stop handles and no framing.
pub use awui_api::StreamEvent;
use awui_api::{MAX_FRAME_BYTES, Reconnect};
use crate::client::{Client, ClientError, ExtraHeader};
use std::io::{self, Read};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// One native chat connection, supplied by the ordinary spawn helpers.
pub struct ChatStream {
    base: String,
    header: Option<ExtraHeader>,
    agent: ureq::Agent,
    core: Reconnect,
    reader: Option<ureq::BodyReader<'static>>,
    last_alive: Instant,
    eof: bool,
}

impl ChatStream {
    /// Connect with an optional prior cursor. None asks the server for its full snapshot.
    pub fn connect(client: &Client, chat_id: &str, last_event_id: Option<u64>) -> Result<Self, ClientError> {
        let config = client.stream_config();
        let mut stream = Self { base: config.base, header: config.header, agent: config.agent, core: Reconnect::new(chat_id, last_event_id), reader: None, last_alive: Instant::now(), eof: false };
        stream.open()?;
        Ok(stream)
    }

    /// `Ok(None)` is a bounded idle poll, not a disconnected stream.
    pub fn next_event(&mut self) -> Result<Option<StreamEvent>, ClientError> {
        if let Some(event) = self.core.next()? {
            self.last_alive = Instant::now();
            return Ok(Some(event));
        }
        if self.eof { return Ok(None); }
        if self.reader.is_none() { return Ok(None); }
        if self.core.heartbeat_expired(self.last_alive.elapsed().as_millis() as u64) {
            return Err(ClientError::Transport("chat SSE heartbeat timed out".into()));
        }
        let mut block = [0_u8; 128 * 1024];
        match self.reader.as_mut().unwrap().read(&mut block) {
            Ok(0) => {
                self.reader = None;
                self.eof = true;
                self.core.end_of_stream();
                self.core.next()
            }
            Ok(count) => {
                self.last_alive = Instant::now();
                self.core.push(&block[..count]);
                self.core.next()
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(None),
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(None),
            Err(error) => {
                self.reader = None;
                self.eof = true;
                Err(ClientError::Transport(error.to_string()))
            }
        }
    }

    /// Run reconnection and retry waiting on a caller-owned thread. A timeout is not an EOF.
    pub fn run(mut self, tx: &mpsc::Sender<StreamEvent>, stopped: &AtomicBool) {
        while !stopped.load(Ordering::Relaxed) && !self.core.disposed() {
            match self.next_event() {
                Ok(Some(event)) => {
                    if tx.send(event).is_err() { break; }
                }
                Ok(None) if self.eof => self.reconnect(tx, stopped, None),
                Ok(None) => {}
                Err(error) => self.reconnect(tx, stopped, Some(error)),
            }
        }
        let _ = tx.send(StreamEvent::Finished);
    }

    fn open(&mut self) -> Result<(), ClientError> {
        let request = self.core.request();
        let mut outgoing = self.agent.get(format!("{}{}", self.base, request.request.path)).header("Accept", "text/event-stream");
        if let Some(header) = &self.header { outgoing = outgoing.header(&header.name, &header.value); }
        if let Some(cursor) = request.last_event_id { outgoing = outgoing.header("Last-Event-ID", cursor.to_string()); }
        let response = outgoing.call().map_err(|error| ClientError::Transport(error.to_string()))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let bytes = awui_api::read_bounded(response.into_body().into_reader(), awui_api::MAX_BODY_BYTES)?;
            return Err(awui_api::server_error(status, &bytes));
        }
        if !response.headers().get("content-type").and_then(|value| value.to_str().ok()).unwrap_or("").starts_with("text/event-stream") {
            return Err(ClientError::Decode("chat stream is not text/event-stream".into()));
        }
        self.reader = Some(response.into_body().into_with_config().limit((MAX_FRAME_BYTES * 4) as u64).reader());
        self.eof = false;
        self.last_alive = Instant::now();
        self.core.opened();
        Ok(())
    }

    fn reconnect(&mut self, tx: &mpsc::Sender<StreamEvent>, stopped: &AtomicBool, error: Option<ClientError>) {
        self.reader = None;
        // Until a reopen succeeds this stream is ended, so `run` backs off and retries. Left false
        // after a failed reopen (a decode error or a dead heartbeat, then the server unreachable),
        // `next_event` answered an idle `Ok(None)` forever: a busy thread and a chat that never came back.
        self.eof = true;
        if stopped.load(Ordering::Relaxed) { return; }
        if let Some(error) = error && tx.send(StreamEvent::Error(error)).is_err() { return; }
        let StreamEvent::Reconnecting { delay } = self.core.reconnect(rand::random()) else { unreachable!() };
        if tx.send(StreamEvent::Reconnecting { delay }).is_err() { return; }
        let until = Instant::now() + delay;
        while !stopped.load(Ordering::Relaxed) && Instant::now() < until { thread::park_timeout(Duration::from_millis(25)); }
        if stopped.load(Ordering::Relaxed) { return; }
        if let Err(error) = self.open() { let _ = tx.send(StreamEvent::Error(error)); }
    }
}

/// A stop signal that also wakes a thread parked for reconnect backoff.
pub struct StopHandle {
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    shutdown: Option<Box<dyn FnOnce() + Send>>,
}

impl StopHandle {
    pub fn stop(mut self) { self.shutdown(); self.join_inner(); }
    pub fn shutdown(&mut self) {
        self.signal();
        if let Some(shutdown) = self.shutdown.take() { shutdown(); }
    }
    pub fn signal(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(thread) = &self.thread { thread.thread().unpark(); }
    }
    fn join_inner(&mut self) {
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

impl Drop for StopHandle {
    fn drop(&mut self) {
        self.shutdown();
        // Never join from a UI destructor: the blocked read is allowed to finish independently.
    }
}

/// Spawn reconnecting chat SSE on a plain thread with no authentication or extra header.
pub fn spawn_chat_stream(base: impl Into<String>, chat_id: impl Into<String>, last_event_id: Option<u64>) -> (mpsc::Receiver<StreamEvent>, StopHandle) {
    spawn_chat_stream_with_client(Client::builder(base), chat_id.into(), last_event_id)
}

/// The same stream with a builder's extra header shared across every reconnect.
pub fn spawn_chat_stream_with_client(builder: crate::client::ClientBuilder, chat_id: String, last_event_id: Option<u64>) -> (mpsc::Receiver<StreamEvent>, StopHandle) {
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
    let shutdown = ready_rx.recv_timeout(Duration::from_secs(10)).ok().flatten().map(|shutdown| Box::new(shutdown) as Box<dyn FnOnce() + Send>);
    (rx, StopHandle { stopped, thread: Some(thread), shutdown })
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_api::ChatEvent;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn final_snapshot_precedes_eof() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut header = [0; 4096];
            let _ = socket.read(&mut header).unwrap();
            let mut body = b"retry: 2000\n\n".to_vec();
            body.extend_from_slice(include_bytes!("../../awui-api/tests/fixtures/snapshot-frame.txt"));
            body.push(b'\n');
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).unwrap();
            socket.write_all(&body).unwrap();
        });
        let mut stream = ChatStream::connect(&Client::new(format!("http://{address}")).unwrap(), "chat", None).unwrap();
        loop {
            match stream.next_event() {
                Ok(Some(StreamEvent::Snapshot { id, snapshot })) => {
                    assert_eq!(id, Some(0));
                    assert_eq!(snapshot.last_event_id, 0);
                    break;
                }
                Ok(Some(_)) | Ok(None) => {}
                Err(error) => panic!("final snapshot failed: {error}"),
            }
        }
        worker.join().unwrap();
    }

    #[test]
    fn recorded_frames_decode_in_order() {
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
            body.extend_from_slice(include_bytes!("../../awui-api/tests/fixtures/snapshot-frame.txt"));
            body.extend_from_slice(b"\n");
            body.extend_from_slice(include_bytes!("../../awui-api/tests/fixtures/item-frame.txt"));
            body.extend_from_slice(b"\n");
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).unwrap();
            socket.write_all(&body).unwrap();
        });
        let (events, stop) = spawn_chat_stream(format!("http://{address}"), "chat", None);
        let mut decoded = Vec::new();
        while decoded.len() < 2 {
            match events.recv_timeout(Duration::from_secs(3)).unwrap() {
                StreamEvent::Snapshot { .. } => decoded.push("snapshot"),
                StreamEvent::Event { event, .. } if matches!(event.as_ref(), ChatEvent::Item { .. }) => decoded.push("item"),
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
    fn a_failed_reopen_backs_off_and_retries_instead_of_spinning() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (hold_tx, hold_rx) = mpsc::channel::<std::net::TcpStream>();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut header = [0; 4096];
            let _ = socket.read(&mut header).unwrap();
            // A frame the decoder refuses, on a connection that stays open: the reconnect starts from an error, not an EOF.
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nid: 1\nevent: chat\ndata: not-json\n\n").unwrap();
            hold_tx.send(socket).unwrap();
            // The listener goes with this thread, so every reopen is refused.
        });
        let (events, stop) = spawn_chat_stream(format!("http://{address}"), "chat", None);
        worker.join().unwrap();
        let _held = hold_rx.recv().unwrap();
        let mut reconnecting = 0;
        while reconnecting < 3 {
            match events.recv_timeout(Duration::from_secs(5)) {
                Ok(StreamEvent::Reconnecting { .. }) => reconnecting += 1,
                Ok(StreamEvent::Finished) => panic!("the stream gave up"),
                Ok(_) => {}
                Err(_) => panic!("the stream went quiet after {reconnecting} reconnect(s): a failed reopen must retry"),
            }
        }
        stop.stop();
    }

    #[test]
    fn eof_reconnects_with_last_decoded_id() {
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
                    if request.windows(4).any(|window| window == b"\r\n\r\n") { break; }
                }
                seen_tx.send(String::from_utf8(request).unwrap()).unwrap();
                let id = connection + 1;
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nid: {id}\nevent: chat\ndata: {{\"type\":\"title\",\"title\":\"title-{id}\",\"sessionId\":null}}\n\n");
                socket.write_all(response.as_bytes()).unwrap();
            }
        });
        let (events, stop) = spawn_chat_stream(format!("http://{address}"), "chat", None);
        for expected in ["title-1", "title-2"] {
            loop {
                match events.recv_timeout(Duration::from_secs(5)).unwrap() {
                    StreamEvent::Event { event, .. } if matches!(event.as_ref(), ChatEvent::Title { .. }) => {
                        let ChatEvent::Title { title, .. } = *event else { unreachable!() };
                        assert_eq!(title, expected);
                        break;
                    }
                    StreamEvent::Error(error) => panic!("stream: {error}"),
                    StreamEvent::Finished => panic!("stream ended too early"),
                    _ => {}
                }
            }
        }
        stop.stop();
        worker.join().unwrap();
        assert!(!seen_rx.recv().unwrap().to_ascii_lowercase().contains("last-event-id:"));
        assert!(seen_rx.recv().unwrap().to_ascii_lowercase().contains("last-event-id: 1\r\n"));
    }
}
