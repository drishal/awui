//! The one view that reads a real awui server: `--live <url>` fills the sidebar from
//! `/api/sessions` instead of the invented 300-row inbox.
//!
//! This is the first step of Phase 3, deliberately small: a hand-written HTTP/1.1 GET (the
//! crate takes no HTTP client) and a JSON read of the fields a row draws. Everything else in
//! the demo stays synthetic until the rest of the views are backed the same way.
//!
//! The response parsing is a pure function over bytes so it is testable without a server,
//! and the fetch itself is bounded: one connect, one request, one read to EOF, a hard byte
//! cap, and no redirects, retries or chunked bodies it cannot read. A server that answers
//! something else is an error with its own words, never a half-drawn list.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::feed::{Message, Part, Row, RowState};

/// A sidebar listing is small; anything larger is not the answer to this request.
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);
/// How many times a lost stream is reopened before the demo stops following it.
const RECONNECT_TRIES: u32 = 20;
const RECONNECT_DELAY: Duration = Duration::from_millis(750);

/// A fetch that failed, in words a person can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveError(pub String);

impl std::fmt::Display for LiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn fail(message: impl Into<String>) -> LiveError {
    LiveError(message.into())
}

/// One `host:port` and the path a base URL names.
pub fn split_base(base: &str) -> Result<(String, u16, String), LiveError> {
    let rest = base
        .strip_prefix("http://")
        .ok_or_else(|| fail(format!("{base}: only http:// addresses are read here")))?;
    let (authority, prefix) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(fail(format!("{base}: no host")));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host.to_string(),
            port.parse::<u16>()
                .map_err(|_| fail(format!("{base}: {port} is not a port")))?,
        ),
        None => (authority.to_string(), 80),
    };
    Ok((host, port, prefix.trim_end_matches('/').to_string()))
}

/// The body of an HTTP/1.1 response, or the reason there is none.
///
/// Only what this demo sends is read back: `Content-Length` or a connection that closes at
/// the end, no chunking, no compression. A status other than 200 is an error, not a body.
pub fn read_response(bytes: &[u8]) -> Result<Vec<u8>, LiveError> {
    let split = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| fail("the server's answer had no header end"))?;
    let head = String::from_utf8_lossy(&bytes[..split]).to_string();
    let body = &bytes[split + 4..];
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| fail("the server's answer had no status line"))?;
    // Any 2xx is a body: a send answers 202, a create answers 201.
    if !(200..300).contains(&status) {
        return Err(fail(format!("the server answered {status}")));
    }
    let length = head
        .split("\r\n")
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        });
    match length {
        Some(length) if body.len() < length => Err(fail(format!(
            "the server promised {length} bytes and sent {}",
            body.len()
        ))),
        Some(length) => Ok(body[..length].to_vec()),
        // No length: a `Connection: close` answer ends at EOF, which is what was read.
        None => Ok(body.to_vec()),
    }
}

/// `GET {path}` on `base`, with the answer's body.
pub fn get(base: &str, path: &str) -> Result<Vec<u8>, LiveError> {
    let (host, port, prefix) = split_base(base)?;
    let address = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|error| fail(format!("{host}:{port}: {error}")))?
        .next()
        .ok_or_else(|| fail(format!("{host}:{port}: no address")))?;
    let mut stream =
        TcpStream::connect_timeout(&address, TIMEOUT).map_err(|error| fail(format!("{address}: {error}")))?;
    let _ = stream.set_read_timeout(Some(TIMEOUT));
    let _ = stream.set_write_timeout(Some(TIMEOUT));
    let request = format!(
        "GET {prefix}{path} HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| fail(format!("{address}: {error}")))?;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                bytes.extend_from_slice(&chunk[..read]);
                if bytes.len() > MAX_BODY_BYTES {
                    return Err(fail(format!("the answer is larger than {MAX_BODY_BYTES} bytes")));
                }
            }
            Err(error) => return Err(fail(format!("{address}: {error}"))),
        }
    }
    read_response(&bytes)
}

/// `POST {path}` with a JSON body, and the answer's body.
///
/// Same bounds as `get`: one connect, one request, one read, no redirects. The body is small
/// and known, so the request carries its own `Content-Length`.
pub fn post_json(base: &str, path: &str, body: &str) -> Result<Vec<u8>, LiveError> {
    let (host, port, prefix) = split_base(base)?;
    let address = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|error| fail(format!("{host}:{port}: {error}")))?
        .next()
        .ok_or_else(|| fail(format!("{host}:{port}: no address")))?;
    let mut stream =
        TcpStream::connect_timeout(&address, TIMEOUT).map_err(|error| fail(format!("{address}: {error}")))?;
    let _ = stream.set_read_timeout(Some(TIMEOUT));
    let _ = stream.set_write_timeout(Some(TIMEOUT));
    let request = format!(
        "POST {prefix}{path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| fail(format!("{address}: {error}")))?;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                bytes.extend_from_slice(&chunk[..read]);
                if bytes.len() > MAX_BODY_BYTES {
                    return Err(fail(format!("the answer is larger than {MAX_BODY_BYTES} bytes")));
                }
            }
            Err(error) => return Err(fail(format!("{address}: {error}"))),
        }
    }
    read_response(&bytes)
}

// ---------------------------------------------------------------- the live stream

/// One chat's event stream, read on its own thread and drained by the frame loop.
///
/// The demo draws `Vec<Message>`, but the server streams `ChatEvent`s against item ids, so the
/// thread keeps the newest value of every item and the frame loop rebuilds the transcript from
/// them at most once a frame. That is a deliberate simplification: a real client would apply a
/// single item, not 400. Bounded — 400 items, the same cap the transcript uses.
pub struct Stream {
    state: Arc<Mutex<StreamState>>,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct StreamState {
    items: Vec<serde_json::Value>,
    /// Set by the reader, cleared by the frame loop: the transcript is out of date.
    dirty: bool,
    /// The stream ended (the server closed it, or the read failed). Said once, never hidden.
    ended: Option<String>,
}

impl Stream {
    /// Open `GET /api/chats/{id}/events` and read it on a thread.
    pub fn open(base: &str, chat_id: &str, items: Vec<serde_json::Value>) -> Result<Stream, LiveError> {
        // Connect once here, so a refused connection is the caller's error and not a silent
        // retry loop, then hand the socket to the follower.
        let socket = connect_stream(base, chat_id, 0)?;
        // Start from the record the caller already read: a stream's first `item` frame merges
        // into it, and an empty start would drop everything fetched before the stream opened.
        let state = Arc::new(Mutex::new(StreamState { items, dirty: false, ended: None }));
        let stop = Arc::new(AtomicBool::new(false));
        let reader_state = Arc::clone(&state);
        let reader_stop = Arc::clone(&stop);
        let (base, chat_id) = (base.to_string(), chat_id.to_string());
        std::thread::spawn(move || follow(base, chat_id, socket, reader_state, reader_stop));
        Ok(Stream { state, stop })
    }

    /// The record the stream describes, when it has changed since the last drain.
    pub fn drain(&self) -> Option<Vec<serde_json::Value>> {
        let mut state = self.state.lock().ok()?;
        if !state.dirty {
            return None;
        }
        state.dirty = false;
        Some(state.items.clone())
    }

    /// Why the stream ended, once, if it did.
    pub fn ended(&self) -> Option<String> {
        self.state.lock().ok().and_then(|state| state.ended.clone())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// One connection to a chat's event stream, resuming after `last_id` when it is not 0.
fn connect_stream(base: &str, chat_id: &str, last_id: u64) -> Result<TcpStream, LiveError> {
    let (host, port, prefix) = split_base(base)?;
    let address = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|error| fail(format!("{host}:{port}: {error}")))?
        .next()
        .ok_or_else(|| fail(format!("{host}:{port}: no address")))?;
    let mut stream =
        TcpStream::connect_timeout(&address, TIMEOUT).map_err(|error| fail(format!("{address}: {error}")))?;
    // `Last-Event-ID` is what the server resumes from: the last id this demo actually drew,
    // so a reconnection never repeats a frame it already has nor skips one it does not.
    let resume = if last_id > 0 {
        format!("Last-Event-ID: {last_id}\r\n")
    } else {
        String::new()
    };
    let request = format!(
        "GET {prefix}/api/chats/{chat_id}/events HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n{resume}\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| fail(format!("{address}: {error}")))?;
    Ok(stream)
}

/// Follow one chat's stream: read it, and reopen it after it ends, resuming from the last id
/// drawn, until the demo lets go or `RECONNECT_TRIES` runs out.
fn follow(base: String, chat_id: String, mut socket: TcpStream, state: Arc<Mutex<StreamState>>, stop: Arc<AtomicBool>) {
    let mut tries = 0;
    loop {
        let last_id = read_stream(socket, &state, &stop);
        if stop.load(Ordering::Relaxed) {
            return;
        }
        tries += 1;
        if tries > RECONNECT_TRIES {
            if let Ok(mut held) = state.lock() {
                if held.ended.is_none() {
                    held.ended = Some(format!("the stream ended {tries} times; giving up"));
                }
            }
            return;
        }
        // Say it, but do not stop: a restart of the server is the common case.
        eprintln!("awui: stream: reopening (try {tries}) from id {last_id}");
        std::thread::sleep(RECONNECT_DELAY);
        match connect_stream(&base, &chat_id, last_id) {
            Ok(next) => socket = next,
            Err(error) => {
                if let Ok(mut held) = state.lock() {
                    held.ended = Some(format!("the stream could not reopen: {error}"));
                }
                return;
            }
        }
    }
}

/// Read SSE frames off one socket until it ends or the demo lets go, and answer the last id
/// this socket delivered.
fn read_stream(mut socket: TcpStream, state: &Arc<Mutex<StreamState>>, stop: &Arc<AtomicBool>) -> u64 {
    let _ = socket.set_read_timeout(Some(Duration::from_secs(1)));
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut body_at: Option<usize> = None;
    let mut last_id = 0u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            return last_id;
        }
        match socket.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => pending.extend_from_slice(&chunk[..read]),
            // A read timeout is not an end: the server heartbeats every 20 s and may be quiet.
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock || error.kind() == std::io::ErrorKind::TimedOut => continue,
            // A failed read ends this connection; the follower decides whether to reopen.
            Err(_) => return last_id,
        }
        // The first answer's headers end at a blank line; everything after it is frames.
        if body_at.is_none() {
            if let Some(at) = find_subslice(&pending, b"\r\n\r\n") {
                body_at = Some(at + 4);
                pending.drain(..at + 4);
            } else {
                continue;
            }
        }
        // Frames are separated by a blank line.
        while let Some(at) = find_subslice(&pending, b"\n\n") {
            let frame: Vec<u8> = pending.drain(..at + 2).collect();
            if let Some(id) = frame_event_id(&frame) {
                last_id = id;
            }
            apply_frame(&frame, state);
        }
        if pending.len() > MAX_BODY_BYTES {
            if let Ok(mut state) = state.lock() {
                state.ended = Some(format!("the stream ran past {MAX_BODY_BYTES} bytes"));
            }
            return last_id;
        }
    }
    last_id
}

/// A frame's `id:` line, which is what a reconnection resumes from.
fn frame_event_id(frame: &[u8]) -> Option<u64> {
    String::from_utf8_lossy(frame)
        .lines()
        .find_map(|line| line.strip_prefix("id:").and_then(|rest| rest.trim().parse().ok()))
}

/// One frame's `event:` name and `data:` payload into the item list.
fn apply_frame(frame: &[u8], state: &Arc<Mutex<StreamState>>) {
    let text = String::from_utf8_lossy(frame);
    let mut name = "";
    let mut data = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("event:") {
            name = rest.trim();
        } else if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.trim_start());
        }
    }
    if data.is_empty() || name == "heartbeat" {
        return;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&data) else {
        return;
    };
    let Ok(mut state) = state.lock() else { return };
    match value.get("type").and_then(|kind| kind.as_str()).unwrap_or("") {
        // The whole record: the items it carries replace what was there.
        "snapshot" => {
            if let Some(items) = value.get("items").and_then(|items| items.as_array()) {
                state.items = items.iter().take(400).cloned().collect();
                state.dirty = true;
            }
        }
        // One item, by id: replaced where it exists, appended when it is new.
        "item" => {
            let Some(item) = value.get("item") else { return };
            let id = item.get("id").and_then(|id| id.as_str()).unwrap_or("").to_string();
            if let Some(at) = state
                .items
                .iter()
                .position(|existing| existing.get("id").and_then(|id| id.as_str()) == Some(id.as_str()))
            {
                state.items[at] = item.clone();
            } else if state.items.len() < 400 {
                state.items.push(item.clone());
            }
            state.dirty = true;
        }
        _ => {}
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

/// The sidebar rows a `/api/sessions` answer describes, newest first as the server sent them.
pub fn rows_from_sessions(json: &str) -> Result<Vec<Row>, LiveError> {
    Ok(listing(json)?.0)
}

/// The rows a listing describes, and the first live chat among them: the transcript reads that
/// one, because a session on disk has no chat this process can open.
/// "now", "5m", "3h", "2d" for an ISO-8601 UTC time (`2026-12-08T05:12:14.023Z`), as the web's sidebar words an
/// age; anything unreadable is empty rather than a raw timestamp.
pub fn age_words(iso: &str, now_secs: i64) -> String {
    let n = |a: usize, b: usize| iso.get(a..b).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(sec)) = (n(0, 4), n(5, 7), n(8, 10), n(11, 13), n(14, 16), n(17, 19)) else {
        return String::new();
    };
    // Days since 1970-01-01 (Howard Hinnant's civil-from-days, inverted).
    let (y2, m2) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let then = days * 86_400 + h * 3600 + mi * 60 + sec;
    let age = (now_secs - then).max(0);
    match age {
        0..=59 => "now".to_string(),
        60..=3599 => format!("{}m", age / 60),
        3600..=86_399 => format!("{}h", age / 3600),
        _ => format!("{}d", age / 86_400),
    }
}

pub fn listing(json: &str) -> Result<(Vec<Row>, Option<String>), LiveError> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| fail(format!("the listing is not JSON: {error}")))?;
    let sessions = value
        .get("sessions")
        .and_then(|sessions| sessions.as_array())
        .ok_or_else(|| fail("the listing has no sessions"))?;
    let mut rows = Vec::new();
    let mut live_chat = None;
    let now_secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let names: std::collections::HashMap<&str, &str> = value
        .get("workspaces")
        .and_then(|w| w.as_array())
        .map(|list| list.iter().filter_map(|w| Some((w.get("id")?.as_str()?, w.get("name")?.as_str()?))).collect())
        .unwrap_or_default();
    for session in sessions.iter().take(300) {
        let Some(title) = session.get("title").and_then(|title| title.as_str()) else {
            continue;
        };
        let harness = session.get("harnessId").and_then(|id| id.as_str()).unwrap_or("");
        let state = match session.get("status").and_then(|status| status.as_str()) {
            Some("running") => RowState::Working,
            // The demo has no failure mark of its own; an errored session reads as done.
            Some("error") => RowState::Done,
            _ if session.get("asking").and_then(|asking| asking.as_bool()) == Some(true) => RowState::Asking,
            _ => RowState::Idle,
        };
        if live_chat.is_none() {
            live_chat = session
                .get("liveChatId")
                .and_then(|id| id.as_str())
                .map(str::to_string);
        }
        rows.push(Row {
            title: title.to_string(),
            subtitle: {
                let id = session.get("workspaceId").and_then(|id| id.as_str()).unwrap_or("");
                names.get(id).copied().unwrap_or(id).to_string()
            },
            time: age_words(session.get("updatedAt").and_then(|at| at.as_str()).unwrap_or(""), now_secs),
            state,
            harness: harness_name(harness),
            id: session.get("id").and_then(|id| id.as_str()).unwrap_or("").to_string(),
            harness_id: harness.to_string(),
            workspace: session.get("workspaceId").and_then(|id| id.as_str()).unwrap_or("").to_string(),
            live_chat: session.get("liveChatId").and_then(|id| id.as_str()).map(str::to_string),
        });
    }
    if rows.is_empty() {
        return Err(fail("the server lists no sessions"));
    }
    Ok((rows, live_chat))
}

/// A chat's transcript as the demo's messages: a prompt is a user message, an answer is its
/// Markdown, and a tool call is one line naming what it ran. Notices are left out — this view
/// draws the conversation, and the rest of the demo does not draw notices yet.
pub fn messages_from_chat(json: &str) -> Result<Vec<Message>, LiveError> {
    let items = chat_items(json)?;
    let mut messages: Vec<Message> = Vec::new();
    for item in items.iter() {
        let kind = item.get("kind").and_then(|kind| kind.as_str()).unwrap_or("");
        let text = item.get("text").and_then(|text| text.as_str()).unwrap_or("");
        match kind {
            "user" if !text.is_empty() => messages.push(Message::new(true, vec![Part::Markdown(text.to_string())])),
            "assistant" if !text.is_empty() => {
                messages.push(Message::new(false, vec![Part::Markdown(text.to_string())]))
            }
            "tool" => {
                let name = item.get("name").and_then(|name| name.as_str()).unwrap_or("tool");
                let summary = item.get("summary").and_then(|summary| summary.as_str()).unwrap_or("");
                let line = if summary.is_empty() {
                    format!("· `{name}`")
                } else {
                    format!("· `{name}` {summary}")
                };
                messages.push(Message::new(false, vec![Part::Markdown(line)]));
            }
            _ => {}
        }
    }
    // A chat that has said nothing yet is an empty transcript, not a failure: the screen draws
    // its start state, and the demo's invented messages never stand in for a real empty chat.
    Ok(messages)
}

/// A harness id as the sidebar's short mark: the demo draws five names, and an unknown one
/// reads as itself only when it is one of them.
pub fn harness_name(id: &str) -> &'static str {
    match id {
        "pi" => "pi",
        "omp" => "omp",
        "claude" => "claude",
        "codex" => "codex",
        "opencode" => "opencode",
        _ => "fake",
    }
}

/// `--live <url>`: the rows a running server lists and its first live chat, or why neither
/// could be read.
pub fn sessions(base: &str) -> Result<(Vec<Row>, Option<String>), LiveError> {
    let body = get(base, "/api/sessions")?;
    let text = String::from_utf8(body).map_err(|_| fail("the listing is not UTF-8"))?;
    listing(&text)
}

/// Send a prompt to a live chat: the server accepts it and streams the answer, which this
/// demo does not yet subscribe to, so the transcript shows the prompt and the answer arrives
/// on the next `--live` open.
pub fn send_prompt(base: &str, chat_id: &str, text: &str) -> Result<(), LiveError> {
    let body = serde_json::json!({ "text": text }).to_string();
    let answer = post_json(base, &format!("/api/chats/{chat_id}/messages"), &body)?;
    let text = String::from_utf8_lossy(&answer).to_string();
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| fail("the server did not answer a send with JSON"))?;
    if value.get("accepted").and_then(|accepted| accepted.as_bool()) == Some(true) {
        return Ok(());
    }
    Err(fail(format!("the server refused the prompt: {text}")))
}

/// The messages a chat's items draw. Split out so the stream can rebuild the transcript
/// without re-reading a whole chat answer.
pub fn messages_from_items(items: &[serde_json::Value]) -> Vec<Message> {
    let body = serde_json::json!({ "items": items }).to_string();
    messages_from_chat(&body).unwrap_or_default()
}

/// One open request, as the approval card needs it: what it asks, and the two bodies the
/// buttons post.
pub struct LiveApproval {
    pub request_id: String,
    pub title: String,
    pub detail: String,
    pub approve: String,
    pub deny: String,
}

/// The open requests an item list holds, as approvals.
///
/// Only what `shared/approval.ts` calls an approval: a `confirm`, or a two-option select whose
/// options are Approve and Deny. Anything else (a form, a free-text input) is not drawn as an
/// Approve/Deny card, because approving it blindly would answer a question nobody read.
pub fn approvals(items: &[serde_json::Value]) -> Vec<LiveApproval> {
    let mut open = Vec::new();
    for item in items {
        if item.get("kind").and_then(|kind| kind.as_str()) != Some("request") {
            continue;
        }
        if item.get("outcome").and_then(|outcome| outcome.as_str()).is_some() {
            continue;
        }
        let Some(request) = item.get("request") else { continue };
        let Some(request_id) = request.get("id").and_then(|id| id.as_str()) else { continue };
        let kind = request.get("kind").and_then(|kind| kind.as_str()).unwrap_or("");
        let options: Vec<String> = request
            .get("options")
            .and_then(|options| options.as_array())
            .map(|options| options.iter().filter_map(|o| o.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let lowered: Vec<String> = options.iter().map(|o| o.to_lowercase()).collect();
        let (approve, deny) = if kind == "confirm" {
            (
                serde_json::json!({ "answer": { "kind": "confirm", "confirmed": true } }).to_string(),
                serde_json::json!({ "answer": { "kind": "confirm", "confirmed": false } }).to_string(),
            )
        } else if kind == "select" && lowered.len() == 2 && lowered.contains(&"approve".to_string()) && lowered.contains(&"deny".to_string()) {
            let pick = |want: &str| {
                options
                    .iter()
                    .find(|o| o.to_lowercase() == want)
                    .cloned()
                    .unwrap_or_else(|| want.to_string())
            };
            (
                serde_json::json!({ "answer": { "kind": "select", "value": pick("approve") } }).to_string(),
                serde_json::json!({ "answer": { "kind": "select", "value": pick("deny") } }).to_string(),
            )
        } else {
            continue;
        };
        let title = request
            .get("title")
            .and_then(|title| title.as_str())
            .unwrap_or("Approval")
            .to_string();
        let detail = request
            .get("description")
            .and_then(|detail| detail.as_str())
            .or_else(|| item.get("text").and_then(|text| text.as_str()))
            .unwrap_or("")
            .chars()
            .take(160)
            .collect();
        open.push(LiveApproval { request_id: request_id.to_string(), title, detail, approve, deny });
    }
    open
}

/// Answer one request with a body `approvals` built.
pub fn answer(base: &str, chat_id: &str, request_id: &str, body: &str) -> Result<(), LiveError> {
    let answer = post_json(base, &format!("/api/chats/{chat_id}/requests/{request_id}"), body)?;
    let text = String::from_utf8_lossy(&answer).to_string();
    if serde_json::from_str::<serde_json::Value>(&text).is_ok() {
        return Ok(());
    }
    Err(fail(format!("the server did not answer with JSON: {text}")))
}

/// One chat's transcript, as the demo draws it.
pub fn transcript(base: &str, chat_id: &str) -> Result<(Vec<serde_json::Value>, Vec<Message>), LiveError> {
    let body = get(base, &format!("/api/chats/{chat_id}"))?;
    let text = String::from_utf8(body).map_err(|_| fail("the chat is not UTF-8"))?;
    let items = chat_items(&text)?;
    let drawn = messages_from_chat(&text)?;
    Ok((items, drawn))
}

/// The `items` an answer to `GET /api/chats/{id}` carries.
pub fn chat_items(json: &str) -> Result<Vec<serde_json::Value>, LiveError> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| fail(format!("the chat is not JSON: {error}")))?;
    let items = value
        .get("items")
        .and_then(|items| items.as_array())
        .ok_or_else(|| fail("the chat has no items"))?;
    Ok(items.iter().take(400).cloned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_url_names_a_host_a_port_and_a_prefix() {
        assert_eq!(
            split_base("http://127.0.0.1:4783").unwrap(),
            ("127.0.0.1".to_string(), 4783, String::new())
        );
        assert_eq!(
            split_base("http://example.test/awui").unwrap(),
            ("example.test".to_string(), 80, "/awui".to_string())
        );
        assert!(split_base("https://127.0.0.1").is_err(), "only http is read");
        assert!(split_base("http://127.0.0.1:no").is_err());
    }

    #[test]
    fn a_response_is_read_by_its_own_length_or_to_its_end() {
        assert_eq!(
            read_response(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi").unwrap(),
            b"hi".to_vec()
        );
        // No length: the body runs to the end of what was read.
        assert_eq!(read_response(b"HTTP/1.1 200 OK\r\n\r\nhello").unwrap(), b"hello".to_vec());
        // A short body is an error, never half a listing.
        assert!(read_response(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhi").is_err());
        // A refusal is not a body.
        let err = read_response(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n").unwrap_err();
        assert_eq!(err.0, "the server answered 401");
        assert!(read_response(b"not http").is_err());
    }

    #[test]
    fn only_a_confirm_or_an_approve_and_deny_choice_is_an_approval() {
        let items: Vec<serde_json::Value> = serde_json::from_str(
            r#"[
              {"id":"r1","kind":"request","request":{"id":"q1","kind":"confirm","title":"Run the tests?","description":"1 212 tests"}},
              {"id":"r2","kind":"request","request":{"id":"q2","kind":"select","title":"Pick","options":["Deny","Approve"]}},
              {"id":"r3","kind":"request","outcome":"approved","request":{"id":"q3","kind":"confirm","title":"Already answered"}},
              {"id":"r4","kind":"request","request":{"id":"q4","kind":"select","title":"Three","options":["a","b","c"]}},
              {"id":"r5","kind":"request","request":{"id":"q5","kind":"form","title":"A form"}},
              {"id":"u1","kind":"user","text":"not a request"}
            ]"#,
        )
        .unwrap();
        let open = approvals(&items);
        assert_eq!(open.len(), 2, "a settled request, three options and a form are not approvals");
        assert_eq!(open[0].title, "Run the tests?");
        assert_eq!(open[0].detail, "1 212 tests");
        // A confirm answers with the boolean, exactly as shared/approval.ts sends it.
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&open[0].approve).unwrap(),
            serde_json::json!({ "answer": { "kind": "confirm", "confirmed": true } })
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&open[0].deny).unwrap(),
            serde_json::json!({ "answer": { "kind": "confirm", "confirmed": false } })
        );
        // A two-option select answers with the option as the server spells it.
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&open[1].approve).unwrap(),
            serde_json::json!({ "answer": { "kind": "select", "value": "Approve" } })
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&open[1].deny).unwrap(),
            serde_json::json!({ "answer": { "kind": "select", "value": "Deny" } })
        );
    }

    #[test]
    fn an_answer_posts_its_body_to_the_requests_own_route() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(Mutex::new(String::new()));
        let recorder = std::sync::Arc::clone(&seen);
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let read = socket.read(&mut buf).unwrap_or(0);
                *recorder.lock().unwrap() = String::from_utf8_lossy(&buf[..read]).to_string();
                let body = br#"{"outcome":"approved"}"#;
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = socket.write_all(head.as_bytes());
                let _ = socket.write_all(body);
            }
        });
        let base = format!("http://127.0.0.1:{port}");
        answer(&base, "chat-1", "q1", r#"{"answer":{"kind":"confirm","confirmed":true}}"#).unwrap();
        let request = seen.lock().unwrap().clone();
        assert!(request.starts_with("POST /api/chats/chat-1/requests/q1 HTTP/1.1"), "line was {request:?}");
        assert!(request.contains(r#""confirmed":true"#), "body was {request:?}");
    }

    #[test]
    fn a_snapshot_replaces_the_items_and_one_item_merges_by_id() {
        use std::sync::{Arc, Mutex};
        let state = Arc::new(Mutex::new(StreamState::default()));
        // A snapshot carries the whole record.
        apply_frame(
            br#"event: chat
data: {"type":"snapshot","items":[{"id":"a","kind":"user","text":"one"},{"id":"b","kind":"assistant","text":"two"}]}"#,
            &state,
        );
        {
            let held = state.lock().unwrap();
            assert_eq!(held.items.len(), 2);
            assert!(held.dirty, "the frame loop must be told to redraw");
        }
        // One item replaces its own id, and does not duplicate it.
        apply_frame(
            br#"event: chat
data: {"type":"item","item":{"id":"b","kind":"assistant","text":"two, longer"}}"#,
            &state,
        );
        // A new id is appended.
        apply_frame(
            br#"event: chat
data: {"type":"item","item":{"id":"c","kind":"user","text":"three"}}"#,
            &state,
        );
        let held = state.lock().unwrap();
        assert_eq!(held.items.len(), 3);
        assert_eq!(held.items[1].get("text").and_then(|t| t.as_str()), Some("two, longer"));
        assert_eq!(held.items[2].get("id").and_then(|t| t.as_str()), Some("c"));
    }

    #[test]
    fn a_heartbeat_and_a_junk_frame_change_nothing() {
        use std::sync::{Arc, Mutex};
        let state = Arc::new(Mutex::new(StreamState::default()));
        apply_frame(b"event: heartbeat\ndata: {}", &state);
        apply_frame(b"event: chat\ndata: not json", &state);
        let held = state.lock().unwrap();
        assert!(held.items.is_empty());
        assert!(!held.dirty);
    }

    #[test]
    fn a_refused_post_is_an_error_with_its_reason() {
        // The reader is the same one GET uses: a 401 is not a body.
        assert!(read_response(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n").is_err());
        // A 202 with the accepted flag is a send that landed.
        let body = br#"{"accepted":true,"mode":"normal"}"#;
        let mut answer =
            format!("HTTP/1.1 202 Accepted\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        answer.extend_from_slice(body);
        let parsed = read_response(&answer).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&parsed).unwrap();
        assert_eq!(value.get("accepted").and_then(|a| a.as_bool()), Some(true));
    }

    #[test]
    fn a_listing_becomes_rows_and_an_empty_one_is_an_error() {
        let json = r#"{"sessions":[
            {"title":"fix the header","harnessId":"claude","workspaceId":"w1","updatedAt":"2026-12-07T00:00:00.000Z","status":"running"},
            {"title":"older","harnessId":"pi","workspaceId":"w2","updatedAt":"2026-12-06T00:00:00.000Z","status":"idle","asking":true}
        ]}"#;
        let rows = rows_from_sessions(json).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "fix the header");
        assert_eq!(rows[0].state, RowState::Working);
        assert_eq!(rows[0].harness, "claude");
        assert_eq!(rows[1].state, RowState::Asking, "asking wins over idle");
        // The newest live chat is what the transcript reads.
        let json = r#"{"sessions":[
            {"title":"a","harnessId":"fake","liveChatId":"chat-1","status":"idle"},
            {"title":"b","harnessId":"fake","liveChatId":"chat-2","status":"idle"}
        ]}"#;
        assert_eq!(listing(json).unwrap().1.as_deref(), Some("chat-1"));
        assert!(rows_from_sessions(r#"{"sessions":[]}"#).is_err(), "an empty list is not a listing");
        assert!(rows_from_sessions("not json").is_err());
        assert!(rows_from_sessions(r#"{"nope":1}"#).is_err());
    }
}

#[cfg(test)]
mod age_tests {
    use super::age_words;

    #[test]
    fn ages_read_like_the_web_sidebar() {
        // 2026-12-08T05:12:14Z is 1_796_706_734 seconds after the epoch.
        let at = 1_796_706_734;
        assert_eq!(age_words("2026-12-08T05:12:14.023Z", at + 20), "now");
        assert_eq!(age_words("2026-12-08T05:12:14.023Z", at + 5 * 60 + 3), "5m");
        assert_eq!(age_words("2026-12-08T05:12:14.023Z", at + 3 * 3600), "3h");
        assert_eq!(age_words("2026-12-08T05:12:14.023Z", at + 2 * 86_400), "2d");
        assert_eq!(age_words("junk", at), "");
    }
}
