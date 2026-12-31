//! One awui terminal over authenticated HTTP plus SSE, on two blocking workers: one sends, one reads.
//! They are apart so a key never waits for a read that is parked on a quiet shell, nor output for a key's
//! round trip. The writer is alone on its channel, so writes and resizes reach the server in order.
//! Events use bounded backpressure rather than dropping VT sequences or reading a whole stream.
//! No WebSocket /start messages exist in awui's current TS or Rust server contract.
use awui_client::{Client, SseFrame, TerminalStream, TerminalStreamStop};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::thread;
use std::time::Duration;

/// Output applies backpressure at the server's replay size. Never discard part of an escape sequence.
pub const MAX_PENDING_OUTPUT: usize = 1024 * 1024;
/// Bytes accepted by the server's bounded UTF-8 JSON write schema. Keep this below its 16 K char cap.
/// Public so a paste splits itself into writes this route accepts (`terminal-shell.ts`'s `writePieces`
/// does the same on the web with TERMINAL_WRITE_MAX).
pub const INPUT_MAX: usize = 16 * 1024;


fn check_grid(cols: u16, rows: u16) -> Result<(), String> {
    if (10..=400).contains(&cols) && (4..=120).contains(&rows) { Ok(()) } else { Err("terminal grid must be 10-400 columns and 4-120 rows".into()) }
}

/// Events preserve the exact distinction the server sends: Replay can repeat already-seen output
/// after reconnect, so the painter must reset and must not forward terminal replies while feeding it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermEvent {
    Output(Vec<u8>),
    Replay(Vec<u8>),
    Exit(i32),
    Error(String),
}

impl TermEvent {
    /// Every text payload consumes pending capacity. Exit is control only and occupies no output bytes.
    fn output_len(&self) -> usize {
        match self { Self::Output(bytes) | Self::Replay(bytes) => bytes.len(), Self::Error(text) => text.len(), Self::Exit(_) => 0 }
    }
}

#[derive(Debug)]
enum Command {
    Input(String),
    Resize(u16, u16),
}

/// The terminal's public control and event channels. `close` owns the terminal lifecycle: it sends
/// DELETE, stops the read and does not reconnect. Dropping the handle performs the same cleanup.
pub struct TermHandle {
    /// Dropped to end the writer, which first sends what it already accepted.
    commands: Option<SyncSender<Command>>,
    events: Receiver<TermEvent>,
    pending: Arc<AtomicUsize>,
    detached: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    /// The reader replaces this when it attaches a new stream: shutdown must never target the lost socket.
    stop: Arc<std::sync::Mutex<TerminalStreamStop>>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl TermHandle {
    /// Create a project PTY, then subscribe without starting a harness or supplying a command.
    /// The dimensions are the painter's measured grid, not a default chosen after the shell starts.
    /// `wake` is called when an event is ready, so the window draws it at once instead of polling for it.
    pub fn open(client: Client, workspace_id: impl Into<String>, cols: u16, rows: u16, wake: Option<rune::Waker>) -> Result<Self, String> {
        check_grid(cols, rows)?;
        let workspace = workspace_id.into();
        let created = client.terminal_create(&workspace, cols, rows).map_err(|error| error.to_string())?;
        Self::open_created(client, workspace, created, wake)
    }

    /// Create a PTY on a linked computer, then subscribe exactly as `open` does: the same create
    /// route with the computer, its folder and this tab's stable open id, so a retry reuses the
    /// shell instead of starting another. The target computer's grant decides the folder.
    pub fn open_remote(client: Client, workspace_id: impl Into<String>, target: &awui_api::RemoteTerminalTarget, cols: u16, rows: u16, wake: Option<rune::Waker>) -> Result<Self, String> {
        check_grid(cols, rows)?;
        let workspace = workspace_id.into();
        let created = client.terminal_create_remote(&workspace, target, cols, rows).map_err(|error| error.to_string())?;
        Self::open_created(client, workspace, created, wake)
    }

    fn open_created(client: Client, workspace: String, created: awui_client::TerminalCreated, wake: Option<rune::Waker>) -> Result<Self, String> {
        let (stream, stop) = match TerminalStream::open(&client, &workspace, &created.id) {
            Ok(opened) => opened,
            Err(error) => {
                let _ = client.terminal_close(&workspace, &created.id);
                return Err(error.to_string());
            }
        };
        let pending = Arc::new(AtomicUsize::new(0));
        let detached = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let (commands, command_rx) = mpsc::sync_channel::<Command>(256);
        let (events, event_rx) = mpsc::sync_channel::<TermEvent>(256);
        let stop = Arc::new(std::sync::Mutex::new(stop));
        let out = Events { tx: events, pending: Arc::clone(&pending), wake };
        let mut handle = Self { commands: Some(commands), events: event_rx, pending, detached: Arc::clone(&detached), closed: Arc::clone(&closed), stop: Arc::clone(&stop), workers: Vec::new() };
        let spawn = |name: &str, work: Box<dyn FnOnce() + Send>| thread::Builder::new().name(format!("awui-terminal-{name}-{}", created.id)).spawn(work).map_err(|error| error.to_string());
        // The writer first: if the reader cannot start, dropping the handle still sends the DELETE.
        handle.workers.push(spawn("write", {
            let (client, workspace, id, out) = (client.clone(), workspace.clone(), created.id.clone(), out.clone());
            Box::new(move || write(&client, &workspace, &id, &command_rx, &out, &detached))
        })?);
        handle.workers.push(spawn("read", {
            let id = created.id.clone();
            Box::new(move || read(&client, stream, &stop, &workspace, &id, &out, &closed))
        })?);
        Ok(handle)
    }

    /// Queue UTF-8 user input in call order. Invalid bytes are rejected because the server's JSON
    /// protocol is text, not an arbitrary-byte WebSocket; legacy mouse encodings must use SGR text.
    pub fn send_input(&self, bytes: impl AsRef<[u8]>) -> Result<(), String> {
        let bytes = bytes.as_ref();
        if bytes.len() > INPUT_MAX { return Err(format!("terminal input exceeds {INPUT_MAX} bytes")); }
        let text = std::str::from_utf8(bytes).map_err(|_| "terminal input must be UTF-8 text".to_string())?;
        if text.contains('\0') { return Err("terminal input must not contain NUL".into()); }
        self.send(Command::Input(text.to_string()))
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        check_grid(cols, rows)?;
        self.send(Command::Resize(cols, rows))
    }

    fn send(&self, command: Command) -> Result<(), String> {
        if self.closed.load(Ordering::Acquire) { return Err("terminal is closed".into()); }
        let Some(commands) = &self.commands else { return Err("terminal is closed".into()) };
        commands.try_send(command).map_err(|error| match error {
            TrySendError::Full(_) => "terminal command queue is full".into(),
            TrySendError::Disconnected(_) => "terminal is closed".into(),
        })
    }

    /// Poll without blocking the frame loop. Backpressure applies to output, never to small input commands.
    pub fn try_recv(&self) -> Option<TermEvent> {
        match self.events.try_recv() {
            Ok(event) => {
                self.pending.fetch_sub(event.output_len(), Ordering::AcqRel);
                Some(event)
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => None,
        }
    }

    /// Blocking alternative for a headless consumer. A bounded timeout is not needed: channel EOF
    /// follows worker exit, and `close` interrupts its socket instead of joining a stalled read.
    #[cfg(test)]
    pub fn recv(&self) -> Option<TermEvent> {
        let event = self.events.recv().ok()?;
        self.pending.fetch_sub(event.output_len(), Ordering::AcqRel);
        Some(event)
    }

    /// The shell ended by itself (`exit`, Ctrl+D): stop without the DELETE an explicit close sends, so the
    /// server's exit cleanup owns any processes the shell left behind, the web terminal's rule. The workers
    /// are not joined: a write still in flight must not stall the frame that saw the exit.
    pub fn detach(mut self) {
        self.detached.store(true, Ordering::Release);
        self.workers.clear();
    }

    /// Explicit close terminates this PTY and joins both workers. The server
    /// owns its process-tree cleanup; no client-side shell, command or process signal is involved.
    #[cfg(test)]
    pub fn close(self) {}
}

impl Drop for TermHandle {
    fn drop(&mut self) {
        // The flag precedes the interrupt, so the reader takes its broken socket for a close and not a lost stream.
        self.closed.store(true, Ordering::Release);
        self.stop.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shutdown();
        self.commands = None;
        for worker in self.workers.drain(..) { let _ = worker.join(); }
    }
}

/// A dedicated buffer per pending event makes the byte limit inexpensive and preserves frame boundaries.
#[derive(Clone)]
struct Events {
    tx: SyncSender<TermEvent>,
    pending: Arc<AtomicUsize>,
    wake: Option<rune::Waker>,
}

/// No output is admitted beyond one mebibyte, even with saturating arithmetic near usize::MAX.
fn has_output_room(pending: usize, event_bytes: usize) -> bool { pending.saturating_add(event_bytes) <= MAX_PENDING_OUTPUT }

impl Events {
    /// Output bytes are counted before the channel takes the event, or the frame loop could subtract them
    /// first; a refusal gives them back.
    fn send(&self, event: TermEvent) -> Result<(), TermEvent> {
        let size = event.output_len();
        if size > 0 && !has_output_room(self.pending.load(Ordering::Acquire), size) { return Err(event); }
        self.pending.fetch_add(size, Ordering::AcqRel);
        match self.tx.try_send(event) {
            Ok(()) => { if let Some(wake) = &self.wake { wake(); } Ok(()) }
            Err(TrySendError::Full(event)) => { self.pending.fetch_sub(size, Ordering::AcqRel); Err(event) }
            Err(TrySendError::Disconnected(_)) => Ok(()),
        }
    }
}

/// Send accepted commands in order until the handle drops its sender, then DELETE, unless the shell ended itself.
fn write(client: &Client, workspace: &str, id: &str, commands: &Receiver<Command>, out: &Events, detached: &AtomicBool) {
    // The channel hands over everything it accepted before it reports the sender gone, so neither a close nor the shell's own exit jumps over a queued key.
    while let Ok(command) = commands.recv() {
        let sent = match command {
            Command::Input(data) => client.terminal_write(workspace, id, &data),
            Command::Resize(cols, rows) => client.terminal_resize(workspace, id, cols, rows),
        };
        if let Err(error) = sent { report(out, TermEvent::Error(error.to_string())); }
    }
    if !detached.load(Ordering::Acquire) { let _ = client.terminal_close(workspace, id); }
}

/// Read until the shell exits, the handle closes, or a second stream is lost. The same terminal id survives
/// one retry: a lost stream is an Error event before recovery, an exit or a close is not a failure.
fn read(client: &Client, mut stream: TerminalStream, stop: &std::sync::Mutex<TerminalStreamStop>, workspace: &str, id: &str, out: &Events, closed: &AtomicBool) {
    let mut retried = false;
    while !closed.load(Ordering::Acquire) {
        let event = match stream.next_frame().map_err(|error| error.to_string()).and_then(|frame| frame.map_or(Ok(None), |frame| event_of(&frame))) {
            Ok(Some(event)) => event,
            Ok(None) => continue,
            Err(_) if closed.load(Ordering::Acquire) => return,
            Err(error) => {
                report(out, TermEvent::Error(format!("terminal stream: {error}")));
                if retried { return; }
                retried = true;
                match TerminalStream::open(client, workspace, id) {
                    Ok((next, replacement)) => {
                        stream = next;
                        *stop.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = replacement;
                    }
                    Err(error) => { report(out, TermEvent::Error(format!("terminal reconnect: {error}"))); return; }
                }
                continue;
            }
        };
        let exited = matches!(event, TermEvent::Exit(_));
        // No room is backpressure on the server, never a dropped piece of an escape sequence. The window empties
        // the queue once a frame, so look again well inside one.
        let mut waiting = out.send(event);
        while let Err(event) = waiting {
            if closed.load(Ordering::Acquire) { return; }
            thread::sleep(Duration::from_millis(2));
            waiting = out.send(event);
        }
        if exited { return; }
    }
}

/// A malformed event does not block reading subsequent output, but is never silently accepted.
fn report(events: &Events, event: TermEvent) { let _ = events.send(event); }
/// One complete SSE payload, validated before any bytes enter the VT engine. Heartbeats are read
/// only as liveness and have no output; an absent numeric exit code is a failure, not an invented 0.
fn event_of(frame: &SseFrame) -> Result<Option<TermEvent>, String> {
    match frame.event.as_str() {
        "terminal" | "replay" => {
            let body: Value = serde_json::from_str(&frame.data).map_err(|error| format!("invalid terminal {} frame: {error}", frame.event))?;
            let text = body.get("text").and_then(Value::as_str).ok_or_else(|| format!("terminal {} frame has no text", frame.event))?;
            if text.len() > MAX_PENDING_OUTPUT { return Err("terminal event exceeds 1 MiB".into()); }
            Ok(Some(if frame.event == "replay" { TermEvent::Replay(text.as_bytes().to_vec()) } else { TermEvent::Output(text.as_bytes().to_vec()) }))
        }
        "exit" => {
            let body: Value = serde_json::from_str(&frame.data).map_err(|error| format!("invalid terminal exit frame: {error}"))?;
            let code = body.get("code").and_then(Value::as_i64).and_then(|code| i32::try_from(code).ok()).ok_or_else(|| "terminal exit has no i32 code".to_string())?;
            Ok(Some(TermEvent::Exit(code)))
        }
        "heartbeat" => Ok(None),
        // Both servers open every stream with a bare `retry:` frame; the parser surfaces it as an
        // unnamed frame with no data. That is framing, not an event (the chat stream reads it the
        // same way), so it is liveness only. An unnamed frame carrying data stays an error.
        "message" if frame.data.is_empty() => Ok(None),
        other => Err(format!("unknown terminal event {other:?}")),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;

    #[derive(Debug, Clone)]
    pub(crate) struct Request { pub(crate) method: String, pub(crate) path: String, pub(crate) body: String }

    /// A real local HTTP/SSE server, not an invented terminal WebSocket protocol. It answers create,
    /// ordered writes, resize, two event attachments and the explicit DELETE used by close.
    pub(crate) struct StandIn {
        pub(crate) base: String,
        requests: Arc<Mutex<Vec<Request>>>,
        worker: Option<thread::JoinHandle<()>>,
    }

    impl StandIn {
        pub(crate) fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            // Never let a retained keep-alive make the fixture's join an unbounded accept.
            listener.set_nonblocking(true).expect("stand-in listener timeout mode");
            let base = format!("http://{}", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::<Request>::new()));
            let captured = Arc::clone(&requests);
            let worker = thread::spawn(move || {
                let mut events = 0_u8;
                let started = std::time::Instant::now();
                for incoming in listener.incoming() {
                    // An exited output stream does not finish the HTTP test protocol: the client may
                    // still be draining accepted input and close its PTY. Stay bounded but listening.
                    if started.elapsed() > Duration::from_secs(15) { break; }
                    let mut socket = match incoming {
                        Ok(socket) => socket,
                        Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                            // Idling a parked stdout stream is fine; idle header reads are not HTTP EOF.
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                        Err(_) => break,
                    };
                    let _ = socket.set_read_timeout(Some(Duration::from_millis(750)));
                    let request = read_request(&mut socket);
                    // A reattach the client abandons before it writes anything (the handle is dropped mid-connect) is an empty read, not a request.
                    if request.trim().is_empty() { continue; }
                    let method = request.split_whitespace().next().unwrap().to_string();
                    let path = request.split_whitespace().nth(1).unwrap().to_string();
                    let body = String::from_utf8_lossy(request.split_once("\r\n\r\n").map(|(_, body)| body.as_bytes()).unwrap_or_default()).into_owned();
                    captured.lock().unwrap().push(Request { method: method.clone(), path: path.clone(), body });
                    if method == "POST" && path == "/api/workspaces/project/terminal" {
                        respond(&mut socket, 201, r#"{"id":"term","createdAt":1}"#);
                    } else if method == "DELETE" {
                        respond(&mut socket, 200, r#"{"ok":true}"#);
                        break;
                    } else if method == "POST" && path.ends_with("/write") {
                        respond(&mut socket, 200, r#"{"ok":true}"#);
                    } else if method == "POST" && path.ends_with("/resize") {
                        respond(&mut socket, 200, r#"{"ok":true}"#);
                    } else if method == "GET" && path.ends_with("/events") {
                        events += 1;
                        // The client may drop its handle mid-stream (a test that has seen enough); a write to it then fails, which is not the stand-in's bug.
                        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
                        if events == 1 {
                            // Every real stream opens with the bare retry frame.
                            let _ = socket.write_all(b"retry: 2000\n\n");
                            // A shell asks a cursor-position query as it starts: the first connection's
                            // replay must answer it (the replay guard), the reconnect's must not.
                            let _ = socket.write_all(b"event: replay\ndata: {\"text\":\"start\\r\\n\\u001b[6n\"}\n\n");
                            let _ = socket.write_all(b"event: terminal\ndata: {\"text\":\"before\"}\n\n");
                            // Dropping an idle live stream triggers exactly one reattachment.
                            let _ = socket.shutdown(std::net::Shutdown::Both);
                        } else {
                            let _ = socket.write_all(b"retry: 2000\n\n");
                            let _ = socket.write_all(b"event: replay\ndata: {\"text\":\"start\\r\\nbeforeagain\\u001b[6n\"}\n\n");
                            let _ = socket.write_all(b"event: terminal\ndata: {\"text\":\"after\"}\n\n");
                            let _ = socket.write_all(b"event: exit\ndata: {\"code\":7}\n\n");
                            // Once all recorded events have been delivered, the tear-down may interrupt either
                            // socket. An idle read is not a production handshake, so keep it time-bounded.
                            let _ = socket.set_read_timeout(Some(Duration::from_secs(1)));
                            loop {
                                let mut byte = [0_u8; 1];
                                match socket.read(&mut byte) {
                                    Ok(0) => break,
                                    Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::ConnectionReset) => break,
                                    Err(_) => break,
                                    Ok(_) => {}
                                }
                            }
                        }
                    } else {
                        respond(&mut socket, 404, r#"{"error":"wrong route"}"#);
                    }
                }
            });
            Self { base, requests, worker: Some(worker) }
        }

        pub(crate) fn finish(mut self) -> Vec<Request> {
            let handle = self.worker.take().unwrap();
            handle.join().unwrap();
            Arc::try_unwrap(self.requests).unwrap().into_inner().unwrap()
        }
    }


    fn read_request(socket: &mut TcpStream) -> String {
        socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 4096];
        let mut expected = None;
        loop {
            let n = socket.read(&mut chunk).unwrap_or(0);
            if n == 0 { break; }
            bytes.extend_from_slice(&chunk[..n]);
            if expected.is_none() {
                if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..end]);
                    let length = head.lines().find_map(|line| line.strip_prefix("content-length:").or_else(|| line.strip_prefix("Content-Length:"))).and_then(|n| n.trim().parse::<usize>().ok()).unwrap_or(0);
                    expected = Some(end + 4 + length);
                }
            }
            if expected.is_some_and(|length| bytes.len() >= length) { break; }
        }
        String::from_utf8(bytes).unwrap()
    }

    fn respond(socket: &mut TcpStream, status: u16, body: &str) {
        let _ = socket.write_all(format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
    }

    #[test]
    fn the_real_http_sse_contract_is_ordered_and_reconnects_once() {
        let server = StandIn::start();
        assert!(TermHandle::open(Client::new(&server.base).unwrap(), "project", 9, 30, None).is_err());
        let client = Client::builder(&server.base).with_header("Cookie", "awui=private").build().unwrap();
        let handle = TermHandle::open(client, "project", 100, 30, None).unwrap();
        handle.send_input(b"first\n").unwrap();
        handle.resize(120, 40).unwrap();
        handle.send_input(b"second\n").unwrap();
        let mut exit = None;
        let mut output = Vec::new();
        let mut replay = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while output.len() < 2 || replay.len() < 2 || exit.is_none() {
            assert!(std::time::Instant::now() < deadline, "did not receive replay, live output and one retry");
            if let Some(event) = handle.try_recv() {
                eprintln!("transport-test event: {event:?} (live {}, replay {})", output.len(), replay.len());
                match event {
                    TermEvent::Output(bytes) => output.push(String::from_utf8(bytes).unwrap()),
                    TermEvent::Replay(bytes) => replay.push(String::from_utf8(bytes).unwrap()),
                    TermEvent::Exit(code) => exit = Some(code),
                    // The first EOF is an observable loss of the live connection, before recovery.
                    TermEvent::Error(error) if error.contains("terminal stream") || error.contains("terminal event") => {}
                    TermEvent::Error(error) => panic!("request failed: {error}"),
                }
            }
        }
        handle.close();
        let requests = server.finish();
        assert_eq!(exit, Some(7));
        assert_eq!(output, ["before", "after"]);
        assert_eq!(replay, ["start\r\n\u{1b}[6n", "start\r\nbeforeagain\u{1b}[6n"]);
        let writes: Vec<_> = requests.iter().filter(|request| request.path.ends_with("/write")).map(|request| request.body.as_str()).collect();
        assert_eq!(writes, [r#"{"data":"first\n"}"#, r#"{"data":"second\n"}"#]);
        assert!(requests.iter().any(|request| request.method == "POST" && request.path.ends_with("/resize") && request.body == r#"{"cols":120,"rows":40}"#));
        assert!(requests.iter().any(|request| request.method == "DELETE" && request.path.ends_with("/term")), "actual terminal HTTP journal: {requests:?}");
        assert_eq!(requests.iter().filter(|request| request.path.ends_with("/events")).count(), 2);
        assert_eq!(requests.iter().filter(|request| request.path == "/api/workspaces/project/terminal").count(), 1);
        assert!(requests.iter().all(|request| request.path.starts_with("/api/workspaces/project/terminal")));
    }

    /// The jitter this split fixed: with one worker for both directions a key waited for the quiet stream's
    /// 250 ms read timeout, and nothing told the window its echo had arrived.
    #[test]
    fn a_key_typed_at_a_quiet_shell_goes_out_at_once_and_output_wakes_the_window() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (wrote, written) = mpsc::channel();
        let server = thread::spawn(move || {
            let mut quiet = None;
            for socket in listener.incoming() {
                let mut socket = socket.unwrap();
                let request = read_request(&mut socket);
                if request.starts_with("DELETE") { respond(&mut socket, 200, r#"{"ok":true}"#); return; }
                if request.starts_with("GET") {
                    let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nretry: 2000\n\nevent: replay\ndata: {\"text\":\"$ \"}\n\n");
                    quiet = Some(socket);
                } else if request.contains("/write ") {
                    wrote.send(std::time::Instant::now()).unwrap();
                    respond(&mut socket, 200, r#"{"ok":true}"#);
                } else {
                    respond(&mut socket, 201, r#"{"id":"term","createdAt":1}"#);
                }
            }
            drop(quiet);
        });
        let (woke, wakes) = mpsc::channel();
        let wake: rune::Waker = Arc::new(move || { let _ = woke.send(()); });
        let handle = TermHandle::open(Client::new(&base).unwrap(), "project", 100, 30, Some(wake)).unwrap();
        wakes.recv_timeout(Duration::from_secs(5)).expect("the replay wakes the window");
        assert_eq!(handle.try_recv(), Some(TermEvent::Replay(b"$ ".to_vec())));
        // The quickest of ten: a loaded machine can hold any one key back, the parked read held back nearly all of them.
        let quickest = (0..10).map(|_| {
            thread::sleep(Duration::from_millis(20));
            let typed = std::time::Instant::now();
            handle.send_input(b"x").unwrap();
            written.recv_timeout(Duration::from_secs(5)).expect("the key arrives").duration_since(typed)
        }).min().unwrap();
        handle.close();
        server.join().unwrap();
        assert!(quickest < Duration::from_millis(100), "a key waited {quickest:?}");
    }

    #[test]
    fn terminal_event_shapes_validate_exit_without_inventing_an_exit_code() {
        let frame = SseFrame { id: None, event: "terminal".into(), data: r#"{"text":"x"}"#.into(), retry_ms: None };
        assert_eq!(event_of(&frame).unwrap(), Some(TermEvent::Output(b"x".to_vec())));
        assert!(event_of(&SseFrame { event: "exit".into(), data: r#"{"code":null}"#.into(), ..frame.clone() }).is_err());
        let frame = SseFrame { id: None, event: "terminal".into(), data: r#"{"text":"x"}"#.into(), retry_ms: None };
        assert_eq!(event_of(&frame).unwrap(), Some(TermEvent::Output(b"x".to_vec())));
        assert!(event_of(&SseFrame { event: "exit".into(), data: r#"{"code":null}"#.into(), ..frame.clone() }).is_err());
        // The bare `retry:` frame every stream opens with parses as unnamed and empty: liveness,
        // never an error. Unnamed data is still refused.
        assert_eq!(event_of(&SseFrame { event: "message".into(), data: String::new(), ..frame.clone() }).unwrap(), None);
        assert!(event_of(&SseFrame { event: "message".into(), data: r#"{"text":"x"}"#.into(), ..frame.clone() }).is_err());
        assert_eq!(event_of(&SseFrame { event: "heartbeat".into(), ..frame }).unwrap(), None);
    }

    #[test]
    fn detach_after_a_natural_exit_sends_no_delete() {
        let server = StandIn::start();
        let client = Client::builder(&server.base).with_header("Cookie", "awui=private").build().unwrap();
        let handle = TermHandle::open(client.clone(), "project", 100, 30, None).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut exit = None;
        while exit.is_none() {
            assert!(std::time::Instant::now() < deadline, "the shell exit never arrived");
            match handle.try_recv() {
                Some(TermEvent::Exit(code)) => exit = Some(code),
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        assert_eq!(exit, Some(7));
        // The shell ended itself: detach stops the reader without the DELETE an explicit
        // close sends, leaving the server's exit cleanup to own what the shell left behind.
        handle.detach();
        std::thread::sleep(Duration::from_millis(500));
        client.terminal_close("project", "term").unwrap();
        let requests = server.finish();
        assert_eq!(requests.iter().filter(|request| request.method == "DELETE").count(), 1, "only the manual cleanup deletes: {requests:?}");
    }

    #[test]
    fn the_event_queue_accounts_for_bytes_not_only_message_count() {
        assert!(!has_output_room(MAX_PENDING_OUTPUT, 1));
        assert!(has_output_room(MAX_PENDING_OUTPUT - 1, 1));
        assert!(!has_output_room(MAX_PENDING_OUTPUT, MAX_PENDING_OUTPUT + 1));
        assert!(has_output_room(0, MAX_PENDING_OUTPUT));
    }
}
