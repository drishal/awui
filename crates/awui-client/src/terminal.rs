//! One bounded, interruptible terminal SSE connection.
//! Terminal output is byte-oriented content carried as JSON strings. It is not the chat stream's
//! item projection, and the current TypeScript and Rust servers have no terminal WebSocket route.
use awui_api::{self as api, FrameParser, ParseOutcome, SseFrame};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::time::Duration;
use crate::client::{Client, ClientError};

/// One replay event is 64 Ki chars on the server. A 1 MiB frame cap allows a larger legacy chunk
/// but refuses an unbounded message before its bytes accumulate in the output channel.
const TERMINAL_FRAME_MAX: usize = 1024 * 1024;
/// Even if an OS delays shutdown delivery, a blocking read cannot strand the worker indefinitely.
const READ_TIMEOUT: Duration = Duration::from_millis(250);

/// A clone of the connected socket interrupts its active read without stopping the HTTP agent.
pub struct TerminalStreamStop { socket: TcpStream }

impl TerminalStreamStop {
    pub fn shutdown(&self) { let _ = self.socket.shutdown(Shutdown::Both); }
}

/// A blocking reader owned by one terminal worker. Reconnection is terminal policy, not a chat cursor.
pub struct TerminalStream {
    parser: FrameParser,
    body: Body,
    /// A bounded view of one actual response cursor. No second reader or second socket is involved.
    chunk: io::Take<BufReader<TcpStream>>,
    /// A framing line the server has not finished writing yet. A chunked SSE response pauses between
    /// chunks (heartbeats are seconds apart); the reader's timeout during that pause is an idle poll,
    /// and any bytes of the next chunk header already read stay here for the next poll.
    pending: Vec<u8>,
    /// The CRLF after the chunk currently in `chunk` still has to be read. A poll can land between
    /// the chunk data and its terminator, so this state survives the idle return.
    terminator_pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Body { Eof, Chunks }

impl TerminalStream {
    /// Client validates the origin and its credential syntax before this byte-framed stream opens.
    /// This native build rejects https instead of discarding the socket's TLS requirement.
    pub fn open(client: &Client, workspace_id: &str, terminal_id: &str) -> Result<(Self, TerminalStreamStop), ClientError> {
        let (auth, (host, port, authority)) = client.terminal_config()?;
        let path = api::endpoints::terminal_events(workspace_id, terminal_id).path;
        let address = (host.as_str(), port).to_socket_addrs().map_err(|error| ClientError::Transport(format!("cannot resolve terminal origin: {error}")))?.next()
            .ok_or_else(|| ClientError::Transport("terminal origin has no address".into()))?;
        let socket = TcpStream::connect_timeout(&address, Duration::from_secs(10)).map_err(|error| ClientError::Transport(format!("terminal connection failed: {error}")))?;
        socket.set_read_timeout(Some(READ_TIMEOUT)).map_err(|error| ClientError::Transport(error.to_string()))?;
        socket.set_write_timeout(Some(Duration::from_secs(10))).map_err(|error| ClientError::Transport(error.to_string()))?;
        socket.set_nodelay(true).map_err(|error| ClientError::Transport(error.to_string()))?;
        let stop = TerminalStreamStop { socket: socket.try_clone().map_err(|error| ClientError::Transport(error.to_string()))? };
        let reader = BufReader::with_capacity(64 * 1024, socket);
        let mut request = format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nAccept: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n");
        if let Some((name, value)) = auth { request.push_str(&format!("{name}: {value}\r\n")); }
        request.push_str("\r\n");
        let mut stream = Self { parser: FrameParser::with_limit(TERMINAL_FRAME_MAX), body: Body::Eof, chunk: Read::take(reader, u64::MAX), pending: Vec::new(), terminator_pending: false };
        stream.chunk.get_mut().get_mut().write_all(request.as_bytes()).map_err(|error| ClientError::Transport(error.to_string()))?;
        stream.start()?;
        Ok((stream, stop))
    }

    /// Headers share the actual response cursor, including any bytes BufReader already buffered. A
    /// header line must arrive within the read timeout: there is no framing pause before one.
    fn line(&mut self) -> Result<String, ClientError> {
        self.poll_line()?.ok_or_else(|| ClientError::Transport("terminal response timed out in a header".into()))
    }

    /// One response line, or `None` while the socket has no complete line. Framing lines are read
    /// past the chunk's byte limit (a chunk's CRLF and the next size line are not its content), and
    /// a timeout keeps a partial line for the next poll instead of ending a healthy stream.
    fn poll_line(&mut self) -> Result<Option<String>, ClientError> {
        loop {
            let available = match self.chunk.get_mut().fill_buf() {
                Ok(buffer) => buffer,
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(None),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(ClientError::Transport(error.to_string())),
            };
            if available.is_empty() { return Err(ClientError::Transport("terminal response ended in a header".into())); }
            // Take only this line, never the chunk data after it; a partial line stays buffered.
            let take = available.iter().position(|byte| *byte == b'\n').map_or(available.len(), |position| position + 1);
            self.pending.extend_from_slice(&available[..take]);
            self.chunk.get_mut().consume(take);
            if self.pending.len() > 64 * 1024 { return Err(ClientError::Decode("terminal response header exceeds 64 KiB".into())); }
            if self.pending.last() == Some(&b'\n') {
                let line = std::mem::take(&mut self.pending);
                let text = String::from_utf8(line).map_err(|error| ClientError::Decode(error.to_string()))?;
                return Ok(Some(text.trim_end_matches(['\r', '\n']).to_string()));
            }
        }
    }

    fn start(&mut self) -> Result<(), ClientError> {
        let status = self.line()?.strip_prefix("HTTP/1.").and_then(|rest| rest.get(2..)).and_then(|rest| rest.split_whitespace().next()).and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| ClientError::Decode("terminal stream has no HTTP status".into()))?;
        let mut chunked = false;
        let mut content_type = false;
        loop {
            let line = self.line()?;
            if line.is_empty() { break; }
            let Some((name, value)) = line.split_once(':') else { return Err(ClientError::Decode("terminal stream has a malformed header".into())); };
            if name.eq_ignore_ascii_case("content-type") { content_type = value.trim_start().starts_with("text/event-stream"); }
            if name.eq_ignore_ascii_case("transfer-encoding") { chunked = value.trim().eq_ignore_ascii_case("chunked"); }
        }
        if !(200..300).contains(&status) {
            let error = api::server_error(status, &read_error_body(self.chunk.get_mut())?);
            return Err(error);
        }
        if !content_type { return Err(ClientError::Decode("terminal stream is not text/event-stream".into())); }
        if chunked {
            self.body = Body::Chunks;
            if !self.start_chunk()? { return Err(ClientError::Transport("terminal stream has no chunk framing".into())); }
        }
        Ok(())
    }

    /// Chunk framing is transport metadata, not terminal content. The Take keeps exactly the
    /// declared bytes readable while BufReader may already hold the next frame in its internal buffer.
    /// Read the next chunk's size. `Ok(false)` means the size line has not arrived yet: a chunked
    /// response is allowed to pause between chunks, and the caller returns an idle poll.
    fn start_chunk(&mut self) -> Result<bool, ClientError> {
        let Some(line) = self.poll_line()? else { return Ok(false); };
        let size = line.split(';').next().and_then(|size| usize::from_str_radix(size.trim(), 16).ok())
            .ok_or_else(|| ClientError::Decode("invalid terminal chunk size".into()))?;
        if size > TERMINAL_FRAME_MAX { return Err(ClientError::Decode("terminal chunk exceeds 1 MiB".into())); }
        if size == 0 {
            loop {
                match self.poll_line()? {
                    Some(line) if line.is_empty() => return Err(ClientError::Transport("terminal stream ended".into())),
                    Some(_) => continue,
                    None => return Ok(false),
                }
            }
        }
        self.chunk.set_limit(size as u64);
        self.terminator_pending = true;
        Ok(true)
    }

    /// `Ok(None)` is a bounded idle poll, allowing its worker to process ordered input. A broken
    /// stream is an error, not an EOF that could look like a reusable healthy reader.
    pub fn next_frame(&mut self) -> Result<Option<SseFrame>, ClientError> {
        loop {
            if let ParseOutcome::Frame(frame) = self.parser.next()? { return Ok(Some(frame)); }
            let mut chunk = [0_u8; 64 * 1024];
            let count = if self.body == Body::Chunks {
                match self.chunk.read(&mut chunk) {
                    Ok(0) => {
                        if self.terminator_pending {
                            match self.poll_line()? {
                                Some(line) if line.is_empty() => self.terminator_pending = false,
                                Some(_) => return Err(ClientError::Decode("terminal chunk has no terminator".into())),
                                None => return Ok(None),
                            }
                        }
                        if !self.start_chunk()? { return Ok(None); }
                        continue;
                    }
                    Ok(count) => count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(None),
                    Err(error) => return Err(ClientError::Transport(error.to_string())),
                }
            } else {
                match self.chunk.read(&mut chunk) {
                    Ok(0) => return Err(ClientError::Transport("terminal stream ended".into())),
                    Ok(count) => count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(None),
                    Err(error) => return Err(ClientError::Transport(error.to_string())),
                }
            };
            self.parser.push(&chunk[..count])?;
        }
    }
}

/// A refusal is a finite JSON body, not an SSE subscription. The 64 KiB cap keeps it from becoming an unbounded stream.
fn read_error_body(reader: &mut impl Read) -> Result<Vec<u8>, ClientError> {
    let mut body = Vec::with_capacity(4096);
    for byte in reader.bytes() {
        let byte = match byte { Ok(byte) => byte, Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => break, Err(error) => return Err(ClientError::Transport(error.to_string())) };
        body.push(byte);
        if body.len() > 64 * 1024 { return Err(ClientError::Decode("terminal error body exceeds 64 KiB".into())); }
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn a_stream_keeps_one_frame_cap_and_shares_the_credential_header() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            loop {
                let read = socket.read(&mut buffer).unwrap();
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|bytes| bytes == b"\r\n\r\n") { break; }
            }
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with("GET /api/workspaces/work%2Fspace/terminal/term%2Fid/events HTTP/1.1\r\n"), "{request}");
            assert!(request.to_ascii_lowercase().contains("cookie: awui=private\r\n"), "the same configured auth must reach SSE");
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\nevent: replay\ndata: {\"text\":\"before\\r\\nafter\"}\n\n").unwrap();
            // An over-cap unfinished frame is refused without reading the whole connection to EOF.
            socket.write_all(b"event: terminal\ndata: \"").unwrap();
            socket.write_all(&vec![b'x'; TERMINAL_FRAME_MAX + 1]).unwrap();
        });
        let client = Client::builder(format!("http://{address}")).with_header("Cookie", "awui=private").build().unwrap();
        let (mut stream, _stop) = TerminalStream::open(&client, "work/space", "term/id").unwrap();
        assert_eq!(stream.next_frame().unwrap().unwrap().data, r#"{"text":"before\r\nafter"}"#);
        let error = stream.next_frame().unwrap_err();
        assert!(error.to_string().contains("SSE frame exceeds"), "{error}");
        worker.join().unwrap();
    }

    #[test]
    fn shutdown_interrupts_an_idle_reader() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request).unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n").unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(());
                let mut byte = [0_u8; 1];
                let _ = socket.read(&mut byte);
            });
            // The handle's shutdown must close this accepted connection without an arbitrary delay.
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(()));
        });
        let client = Client::new(format!("http://{address}")).unwrap();
        let (mut stream, stop) = TerminalStream::open(&client, "w", "t").unwrap();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let reader = thread::spawn(move || { done_tx.send(stream.next_frame()).unwrap(); });
        // Waiting for an accepted request is a real readiness signal, not a sleep-based race.
        worker.join().unwrap();
        stop.shutdown();
        match done_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(None) | Err(_)) => {}
            other => panic!("an idle read did not stop: {other:?}"),
        }
        reader.join().unwrap();
    }
    #[test]
    fn a_pause_between_chunks_is_an_idle_poll_not_a_stream_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request).unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            let first = b"event: replay\ndata: {\"text\":\"before\"}\n\n";
            socket.write_all(format!("{:x}\r\n", first.len()).as_bytes()).unwrap();
            socket.write_all(first).unwrap();
            socket.write_all(b"\r\n").unwrap();
            socket.flush().unwrap();
            // The server's next write (live output or a heartbeat) may be later than the reader's
            // timeout. That gap is an idle poll, never a broken connection.
            thread::sleep(Duration::from_millis(600));
            let second = b"event: terminal\ndata: {\"text\":\"live\"}\n\n";
            socket.write_all(format!("{:x}\r\n", second.len()).as_bytes()).unwrap();
            socket.write_all(second).unwrap();
            socket.write_all(b"\r\n").unwrap();
        });
        let client = Client::new(format!("http://{address}")).unwrap();
        let (mut stream, _stop) = TerminalStream::open(&client, "w", "t").unwrap();
        assert_eq!(stream.next_frame().unwrap().unwrap().data, r#"{"text":"before"}"#);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut idle = false;
        let frame = loop {
            match stream.next_frame() {
                Ok(Some(frame)) => break frame,
                Ok(None) => idle = true,
                Err(error) => panic!("a pause between chunks ended the stream: {error}"),
            }
            assert!(std::time::Instant::now() < deadline, "the second frame never arrived");
        };
        assert!(idle, "the reader polled through the pause");
        assert_eq!(frame.data, r#"{"text":"live"}"#);
        worker.join().unwrap();
    }

    #[test]
    fn chunked_sse_never_leaks_framing_into_terminal_text() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request).unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            for body in [&b"event: replay\ndata: {\"text\":\"before\"}\n\n"[..], &b"event: terminal\ndata: {\"text\":\"live\"}\n\n"[..], &b"event: exit\ndata: {\"code\":0}\n\n"[..]] {
                socket.write_all(format!("{:x}\r\n", body.len()).as_bytes()).unwrap();
                socket.write_all(body).unwrap();
                socket.write_all(b"\r\n").unwrap();
            }
            socket.write_all(b"0\r\n\r\n").unwrap();
        });
        let client = Client::new(format!("http://{address}")).unwrap();
        let (mut stream, _stop) = TerminalStream::open(&client, "w", "t").unwrap();
        let events: Vec<_> = (0..3).map(|_| stream.next_frame().unwrap().unwrap()).collect();
        assert_eq!(events[0].data, r#"{"text":"before"}"#);
        assert_eq!(events[1].data, r#"{"text":"live"}"#);
        assert_eq!(events[2].data, r#"{"code":0}"#);
        assert!(stream.next_frame().is_err());
        worker.join().unwrap();
    }

    #[test]
    fn terminal_requests_are_validated_before_opening_a_socket() {
        let client = Client::new("http://127.0.0.1:1").unwrap();
        assert!(client.terminal_create("w", 9, 24).is_err());
        assert!(client.terminal_resize("w", "t", 80, 121).is_err());
        assert!(client.terminal_write("w", "t", &"x".repeat(16_385)).is_err());
        assert!(client.terminal_write("w", "t", "before\0after").is_err());
        assert!(client.terminal_config().is_ok());
        assert!(Client::new("https://example.test").unwrap().terminal_config().is_err());
    }
}
