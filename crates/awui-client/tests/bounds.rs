//! Local socket bounds and cancellation tests, separate from real-server fixtures.
//! These cases test the transport only: an oversized response, a partial SSE frame,
//! and the stop signal do not need or purport to test the server's chat reducer.
use awui_client::{Client, ClientError, StreamEvent, spawn_chat_stream};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let count = stream.read(&mut buffer).unwrap();
        bytes.extend_from_slice(&buffer[..count]);
        if count == 0 || bytes.windows(4).any(|window| window == b"\r\n\r\n") {
            return bytes;
        }
    }
}

fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (listener, base)
}

#[test]
fn workspace_open_is_a_json_post_with_the_server_owned_identity() {
    let (listener, base) = listener();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buffer = [0; 512];
        loop {
            let count = socket.read(&mut buffer).unwrap();
            if count == 0 { break; }
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&bytes[..split]);
                if let Some(length) = head.to_ascii_lowercase().lines().find_map(|line| line.strip_prefix("content-length:")).and_then(|value| value.trim().parse::<usize>().ok())
                    && bytes.len() >= split + 4 + length { break; }
            }
        }
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("POST /api/workspaces/open HTTP/1.1\r\n"));
        assert!(text.to_ascii_lowercase().contains("content-type: application/json"));
        assert!(text.ends_with(r#"{"path":"/tmp/project"}"#));
        let body = r#"{"id":"project-id","path":"/tmp/project","name":"project"}"#;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let workspace = Client::new(&base).unwrap().open_workspace("/tmp/project").unwrap();
    assert_eq!(workspace.id, "project-id");
    server.join().unwrap();
}

#[test]
fn oversized_response_is_refused_without_decoding() {
    let (listener, base) = listener();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        read_request(&mut socket);
        let declared = awui_client::MAX_BODY_BYTES + 1;
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(header.as_bytes()).unwrap();
        // Send only part of the promised body. The bound closes the connection without
        // storing the still larger Content-Length or allocating it.
        socket.write_all(&vec![b'x'; 64 * 1024]).unwrap();
    });
    let error = Client::builder(base)
        .with_timeout(Duration::from_secs(5))
        .build()
        .unwrap()
        .sessions()
        .unwrap_err();
    assert!(
        matches!(error, ClientError::Transport(ref message) if message.contains("16 MiB")),
        "{error}"
    );
    server.join().unwrap();
}

#[test]
fn stop_interrupts_an_unfinished_frame_and_closes_the_worker() {
    let (listener, base) = listener();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        read_request(&mut socket);
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nid: 1\nevent: chat\ndata: ").unwrap();
        // Never finish this frame: the worker must not consider a partial JSON payload valid.
        std::thread::sleep(Duration::from_millis(1100));
        drop(socket);
    });
    let (events, stop) = spawn_chat_stream(base, "chat", None);
    let before = Instant::now();
    stop.stop();
    assert!(
        before.elapsed() < Duration::from_secs(2),
        "stop should interrupt an idle SSE read"
    );
    loop {
        match events.recv_timeout(Duration::from_secs(2)).unwrap() {
            StreamEvent::Finished => break,
            StreamEvent::Error(error) => panic!("unexpected stop-path failure: {error}"),
            _ => {}
        }
    }
    server.join().unwrap();
}

#[test]
fn malformed_first_frame_requests_a_fresh_snapshot_without_claiming_its_id() {
    let (listener, base) = listener();
    let (headers_tx, headers_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        for connection in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            let request = String::from_utf8(read_request(&mut socket)).unwrap();
            headers_tx.send(request).unwrap();
            let frame = if connection == 0 {
                b"id: 999\nevent: chat\ndata: not-json\n\n".to_vec()
            } else {
                [
                    include_bytes!("../../awui-api/tests/fixtures/snapshot-frame.txt").as_slice(),
                    b"\n",
                ]
                .concat()
            };
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
            socket.write_all(&frame).unwrap();
        }
    });
    let (events, stop) = spawn_chat_stream(base, "chat", None);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut decoded = false;
    let mut fresh = false;
    while Instant::now() < deadline && !fresh {
        match events.recv_timeout(Duration::from_secs(1)).unwrap() {
            StreamEvent::Error(ClientError::Decode(_)) => decoded = true,
            StreamEvent::Error(ClientError::Transport(_)) => {
                // Both synthetic responses are finite. Ignore the later refused reconnect.
            }

            StreamEvent::Snapshot { .. } => fresh = true,
            StreamEvent::Finished => panic!("worker ended before the fresh snapshot"),
            _ => {}
        }
    }
    stop.stop();
    server.join().unwrap();
    assert!(decoded, "malformed JSON must be a Decode error");
    assert!(fresh, "a malformed first frame must yield a fresh snapshot");
    assert!(
        !headers_rx
            .recv()
            .unwrap()
            .to_ascii_lowercase()
            .contains("last-event-id:")
    );
    assert!(
        !headers_rx
            .recv()
            .unwrap()
            .to_ascii_lowercase()
            .contains("last-event-id: 999\r\n")
    );
}

#[test]
fn incomplete_frame_above_the_cap_is_refused() {
    let (listener, base) = listener();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        read_request(&mut socket);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            awui_client::MAX_FRAME_BYTES + 1
        );
        socket.write_all(header.as_bytes()).unwrap();
        socket.write_all(b"data: ").unwrap();
        let block = vec![b'x'; 4 * 1024];
        // Termination is deliberately omitted. More than 4 MiB must not be retained or decoded.
        for _ in 0..=(awui_client::MAX_FRAME_BYTES / block.len()) {
            if socket.write_all(&block).is_err() {
                break;
            }
        }
    });
    let (events, stop) = spawn_chat_stream(base, "chat", None);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut too_large = false;
    while Instant::now() < deadline && !too_large {
        let incoming = events.recv_timeout(Duration::from_secs(1)).unwrap();

        match incoming {
            StreamEvent::Error(ClientError::Decode(message)) => {
                too_large = message.contains("4 MiB")
            }
            StreamEvent::Error(error) => panic!("unexpected transport failure: {error}"),
            StreamEvent::Finished => panic!("stopped before observing the size bound"),
            _ => {}
        }
    }
    stop.stop();
    server.join().unwrap();
    assert!(too_large, "an unterminated oversized frame must be refused");
}
