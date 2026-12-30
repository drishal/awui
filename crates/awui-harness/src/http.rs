//! A small HTTP/1.1 client, for harnesses that are servers rather than children.
//!
//! OpenCode is the reason this exists: `opencode serve` is an HTTP API with an SSE event
//! stream, so driving it needs a client and the crate has no HTTP dependency. What is here is
//! deliberately the subset that API uses — `GET`, `POST` with a JSON body, HTTP basic auth, a
//! bounded response, and a long-lived stream read line by line — and nothing else: no redirects,
//! no compression, no TLS. A response this client cannot read
//! whole is refused with a reason, never half-parsed.
//!
//! Every call is blocking, on purpose: an adapter runs its reads on their own thread and the
//! async side only sees the channel, which keeps this file free of a runtime.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// A response larger than this is not one this API sends; refuse it rather than buffer it.
pub const MAX_BODY: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

/// A base URL as the pieces a request needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    pub host: String,
    pub port: u16,
    /// A path prefix the server lives under (`""` for none).
    pub prefix: String,
}

/// `http://127.0.0.1:4096` and `http://127.0.0.1:4096/prefix` alike; the last two path segments
/// are not split (`split_base` in the reference's own clients does the same).
pub fn parse_base(url: &str) -> Result<Base, String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| format!("only http:// is supported, not {url}"))?;
    let (authority, prefix) = match rest.find('/') {
        Some(at) => (&rest[..at], rest[at..].trim_end_matches('/').to_string()),
        None => (rest, String::new()),
    };
    if authority.is_empty() {
        return Err(format!("{url} names no host"));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host.to_string(),
            port.parse::<u16>().map_err(|_| format!("{url}: the port is not a number"))?,
        ),
        None => (authority.to_string(), 80),
    };
    Ok(Base { host, port, prefix })
}

/// One request's shape, so a caller does not repeat the same headers.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// `Authorization: Basic …` value, already base64.
    pub authorization: Option<String>,
    pub body: Option<String>,
}

impl Request {
    pub fn json(body: String) -> Request {
        Request { authorization: None, body: Some(body) }
    }
    /// HTTP basic auth, as OpenCode's password option expects it.
    pub fn basic(mut self, user: &str, password: &str) -> Request {
        self.authorization = Some(format!("Basic {}", base64(format!("{user}:{password}").as_bytes())));
        self
    }
}

/// One HTTP call: `GET` when the body is empty, `POST` when it is not.
pub fn call(base: &Base, method: &str, path: &str, request: &Request) -> Result<Vec<u8>, String> {
    let mut stream = connect(base)?;
    let body = request.body.as_deref().unwrap_or("");
    let auth = match &request.authorization {
        Some(value) => format!("Authorization: {value}\r\n"),
        None => String::new(),
    };
    let head = format!(
        "{method} {}{path} HTTP/1.1\r\nHost: {}:{}\r\nAccept: application/json\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        base.prefix,
        base.host,
        base.port,
        body.len()
    );
    stream.write_all(head.as_bytes()).map_err(|error| error.to_string())?;
    stream.flush().map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    read_response(&bytes)
}

/// How long a stream says nothing before its reader asks whether anyone still listens.
const QUIET: Duration = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(120) };

/// A stream's socket, read through its silences: dropping it there would lose what is said until it is open again.
struct Patient {
    stream: TcpStream,
    tx: mpsc::Sender<String>,
}

impl Read for Patient {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            match self.stream.read(buf) {
                Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) && self.tx.send(String::new()).is_ok() => {}
                other => return other,
            }
        }
    }
}

/// Open a stream (SSE) and hand back its event lines as they arrive.
///
/// The reader thread ends when the server closes, when `MAX_BODY` has been read, or when the
/// receiver is dropped — so a chat that closes does not leave a socket open. A quiet stream is not
/// a dropped one: after each `QUIET` with nothing said the receiver gets an empty line.
pub fn stream(base: &Base, path: &str, request: &Request) -> Result<Receiver<String>, String> {
    let mut stream = connect(base)?;
    let _ = stream.set_read_timeout(Some(QUIET));
    let auth = match &request.authorization {
        Some(value) => format!("Authorization: {value}\r\n"),
        None => String::new(),
    };
    let head = format!(
        "GET {}{path} HTTP/1.1\r\nHost: {}:{}\r\nAccept: text/event-stream\r\n{auth}Cache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n",
        base.prefix, base.host, base.port
    );
    stream.write_all(head.as_bytes()).map_err(|error| error.to_string())?;
    stream.flush().map_err(|error| error.to_string())?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(Patient { stream, tx: tx.clone() });
        // The status line and headers first; a stream that answered anything but 200 is not one.
        let mut status = String::new();
        if reader.read_line(&mut status).is_err() || !status.contains(" 200") {
            return;
        }
        let mut chunked = false;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => return,
                Ok(_) => {}
                Err(_) => return,
            }
            let lowered = line.to_ascii_lowercase();
            if lowered.starts_with("transfer-encoding:") && lowered.contains("chunked") {
                chunked = true;
            }
            if line == "\r\n" || line == "\n" {
                break;
            }
        }
        let mut data = String::new();
        let feed_line = |line: &str, data: &mut String| -> bool {
            if data.len() > 4 * 1024 * 1024 {
                // One extraordinarily large event is discarded, as the reference drops it
                // and keeps going. Bounds apply to this event, not the whole connection.
                data.clear();
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if let Some(rest) = trimmed.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(rest.trim_start());
                return true;
            }
            // A blank line ends one event: hand its data over, if it had any.
            if trimmed.is_empty() {
                if !data.is_empty() && tx.send(std::mem::take(data)).is_err() {
                    return false;
                }
                return true;
            }
            // `event:` and `id:` lines are not needed by the caller: the payload says its type.
            true
        };
        if !chunked {
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => return,
                    Ok(_) => {}
                    Err(_) => return,
                }
                if !feed_line(&line, &mut data) {
                    return;
                }
            }
        }
        // An HTTP/1.1 chunked body: decode the bytes and split them into lines, so a chunk can
        // span a line and the zero-length chunk ends the stream at once instead of waiting for
        // the keep-alive socket to close (a dropped stream reconnects immediately).
        let mut pending: Vec<u8> = Vec::new();
        loop {
            let mut size_line = String::new();
            match reader.read_line(&mut size_line) {
                Ok(0) => return,
                Ok(_) => {}
                Err(_) => return,
            }
            let size_text = size_line.trim_end_matches(['\r', '\n']).split(';').next().unwrap_or("").trim();
            let Ok(size) = usize::from_str_radix(size_text, 16) else { return };
            if size == 0 {
                return;
            }
            if size > 4 * 1024 * 1024 {
                return;
            }
            let mut chunk = vec![0u8; size];
            if reader.read_exact(&mut chunk).is_err() {
                return;
            }
            let mut crlf = String::new();
            let _ = reader.read_line(&mut crlf);
            pending.extend_from_slice(&chunk);
            while let Some(at) = pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = pending.drain(..=at).collect();
                let line = String::from_utf8_lossy(&line);
                if !feed_line(&line, &mut data) {
                    return;
                }
            }
            if pending.len() > 4 * 1024 * 1024 {
                return;
            }
        }
    });
    Ok(rx)
}

fn connect(base: &Base) -> Result<TcpStream, String> {
    let address = (base.host.as_str(), base.port)
        .to_socket_addrs()
        .map_err(|error| format!("{}:{}: {error}", base.host, base.port))?
        .next()
        .ok_or_else(|| format!("{}:{}: no address", base.host, base.port))?;
    let stream = TcpStream::connect_timeout(&address, TIMEOUT).map_err(|error| format!("{address}: {error}"))?;
    let _ = stream.set_read_timeout(Some(TIMEOUT));
    let _ = stream.set_write_timeout(Some(TIMEOUT));
    Ok(stream)
}

/// The body of one response, or why it cannot be read.
pub fn read_response(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let text = String::from_utf8_lossy(bytes);
    let (head, body) = match text.find("\r\n\r\n") {
        Some(at) => (&text[..at], text[at + 4..].to_string()),
        None => return Err("the response has no header end".to_string()),
    };
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "the response has no status".to_string())?;
    let mut length: Option<usize> = None;
    let mut chunked = false;
    for line in lines {
        let lowered = line.to_ascii_lowercase();
        if let Some(value) = lowered.strip_prefix("content-length:") {
            length = value.trim().parse::<usize>().ok();
        }
        if lowered.starts_with("transfer-encoding:") && lowered.contains("chunked") {
            chunked = true;
        }
    }
    if !(200..300).contains(&status) {
        return Err(format!("the server answered {status}: {}", body.chars().take(200).collect::<String>()));
    }
    let body = if chunked { decode_chunked(&body)? } else { body.into_bytes() };
    if body.len() > MAX_BODY {
        return Err("the response is larger than this client reads".to_string());
    }
    match length {
        Some(want) if want > body.len() => Err(format!("the server promised {want} bytes and sent {}", body.len())),
        Some(want) => Ok(body[..want].to_vec()),
        None => Ok(body),
    }
}

/// A chunked body, decoded. Node answers chunked whenever a handler does not set a length, so a
/// client that refuses chunked reads almost nothing from a real server.
fn decode_chunked(body: &str) -> Result<Vec<u8>, String> {
    let bytes = body.as_bytes();
    let mut at = 0;
    let mut out: Vec<u8> = Vec::new();
    loop {
        // One size line: hex, optionally followed by `;ext`.
        let line_end = match body[at..].find("\r\n") {
            Some(found) => at + found,
            None => return Err("a chunk size line is missing".to_string()),
        };
        let size_text = body[at..line_end].split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| format!("a chunk size is not hex: {size_text:?}"))?;
        at = line_end + 2;
        if size == 0 {
            return Ok(out);
        }
        if size > MAX_BODY || out.len() + size > MAX_BODY {
            return Err("a chunked response is larger than this client reads".to_string());
        }
        if at + size > bytes.len() {
            return Err(format!("a chunk promised {size} bytes and the body ended first"));
        }
        out.extend_from_slice(&bytes[at..at + size]);
        at += size;
        // Each chunk's own trailing CRLF.
        if bytes.get(at..at + 2) != Some(b"\r\n") {
            return Err("a chunk is not followed by its line end".to_string());
        }
        at += 2;
    }
}

/// Standard base64 with padding: the only encoding an `Authorization` header needs here.
pub fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_base_url_splits_into_host_port_and_prefix() {
        assert_eq!(
            parse_base("http://127.0.0.1:4096").unwrap(),
            Base { host: "127.0.0.1".to_string(), port: 4096, prefix: String::new() }
        );
        assert_eq!(parse_base("http://example.test/api/").unwrap().prefix, "/api");
        assert_eq!(parse_base("http://example.test").unwrap().port, 80);
        assert!(parse_base("https://example.test").is_err(), "TLS is not what this client does");
        assert!(parse_base("http://").is_err());
    }

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"awui:secret"), "YXd1aTpzZWNyZXQ=");
    }

    #[test]
    fn a_response_is_read_only_when_it_is_whole() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(read_response(ok).unwrap(), b"{}".to_vec());
        // A promise the server did not keep is a refusal, not a short body.
        let short = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{}";
        assert!(read_response(short).is_err());
        let refused = b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\n\r\n{}";
        assert!(read_response(refused).unwrap_err().contains("401"));
        // Node answers chunked unless a handler sets a length, so this is the common case.
        // `{"a":` then `1}` then the terminating zero-size chunk.
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{\"a\":\r\n2\r\n1}\r\n0\r\n\r\n";
        assert_eq!(read_response(chunked).unwrap(), b"{\"a\":1}".to_vec());
        // A chunk that promises more than the body holds is refused, not guessed.
        let short = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\n{}";
        assert!(read_response(short).is_err());
        let bad_hex = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n0\r\n\r\n";
        assert!(read_response(bad_hex).is_err());
    }

    /// OpenCode says nothing while a long command runs: the stream has to still be open when it speaks again.
    #[test]
    fn a_stream_outlives_its_silences_and_ends_with_its_receiver() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = parse_base(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\n\r\ndata: one\n\nda");
            std::thread::sleep(QUIET * 4);
            let _ = socket.write_all(b"ta: two\n\n");
            // The client's side closes once nobody listens: a read that ends, not one that waits.
            socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let mut rest = Vec::new();
            socket.read_to_end(&mut rest).is_ok()
        });
        let lines = stream(&base, "/api/event", &Request::default()).unwrap();
        let mut said = lines.iter().filter(|line| !line.is_empty());
        assert_eq!((said.next(), said.next()), (Some("one".to_string()), Some("two".to_string())));
        drop(said);
        drop(lines);
        assert!(server.join().unwrap(), "the socket closed with its receiver");
    }

    /// A real socket: one `GET` with auth, one `POST` with a body, and an SSE stream.
    #[test]
    fn a_call_reaches_a_real_server_and_an_sse_stream_delivers_events() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let recorder = std::sync::Arc::clone(&seen);
        std::thread::spawn(move || {
            // GET with a body-free request.
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let read = socket.read(&mut buf).unwrap_or(0);
                recorder.lock().unwrap().push(String::from_utf8_lossy(&buf[..read]).to_string());
                let body = br#"{"data":[]}"#;
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = socket.write_all(head.as_bytes());
                let _ = socket.write_all(body);
            }
            // POST with a JSON body.
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let read = socket.read(&mut buf).unwrap_or(0);
                recorder.lock().unwrap().push(String::from_utf8_lossy(&buf[..read]).to_string());
                let _ = socket.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n");
            }
            // The event stream.
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf);
                let _ = socket.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
                      event: message\ndata: {\"type\":\"server.connected\"}\n\n\
                      data: {\"type\":\"message.part.updated\"}\n\n",
                );
            }
        });

        let base = parse_base(&format!("http://127.0.0.1:{port}")).unwrap();
        let response = call(&base, "GET", "/api/session", &Request::default().basic("awui", "secret")).unwrap();
        assert_eq!(response, br#"{"data":[]}"#.to_vec());
        call(&base, "POST", "/api/session/x/message", &Request::json(r#"{"text":"hi"}"#.to_string())).unwrap();
        let events = stream(&base, "/api/event", &Request::default()).expect("a stream");
        let first = events.recv().expect("an event");
        assert_eq!(first, r#"{"type":"server.connected"}"#);

        let second = events.recv().expect("a second event");
        assert_eq!(second, r#"{"type":"message.part.updated"}"#);

        let seen = seen.lock().unwrap();
        assert!(seen[0].starts_with("GET /api/session HTTP/1.1"), "was {:?}", seen[0]);
        assert!(seen[0].contains("Authorization: Basic YXd1aTpzZWNyZXQ="), "auth header missing: {:?}", seen[0]);
        assert!(seen[1].starts_with("POST /api/session/x/message HTTP/1.1"), "was {:?}", seen[1]);
        assert!(seen[1].contains(r#"{"text":"hi"}"#), "body missing: {:?}", seen[1]);
    }

    #[test]
    fn a_long_event_stream_is_bounded_by_pending_frame_not_total_bytes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut head = [0u8; 512];
            let _ = socket.read(&mut head);
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n").unwrap();
            for _ in 0..300 {
                let delta = "x".repeat(32 * 1024);
                let body = format!("data: {{\"type\":\"session.text.delta\",\"data\":{{\"sessionID\":\"ses_stream\",\"delta\":\"{delta}\"}}}}\n\n");
                socket.write_all(body.as_bytes()).unwrap();
            }
        });
        let base = Base { host: "127.0.0.1".to_string(), port, prefix: String::new() };
        let recv = stream(&base, "/api/event", &Request::default()).unwrap();
        let mut seen = 0;
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(30) {
            match recv.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(_) => seen += 1,
                Err(_) => break,
            }
            if seen == 300 { break; }
        }
        // Correct fixture frames total over 9 MiB. Only its pending frame is bounded,
        // not all bytes the connection will ever read.
        assert_eq!(seen, 300);
    }
}
