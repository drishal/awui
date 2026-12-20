//! Loopback proof for the rotation route's explicit empty body and its fresh-session snapshot.
//! No real harness is started; this checks only the native HTTP contract.
use awui_client::Client;
use std::io::{Read, Write};
use std::net::TcpListener;

#[test]
fn rotation_posts_an_empty_json_body_and_decodes_the_fresh_snapshot() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut socket, _) = server.accept().unwrap();
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut input = Vec::new();
        let mut bytes = [0u8;8192];
        let split = loop {
            let count = socket.read(&mut bytes).expect("request bytes");
            assert!(count > 0, "the request includes its empty body");
            input.extend_from_slice(&bytes[..count]);
            if let Some(at) = input.windows(4).position(|piece| piece == b"\r\n\r\n") {
                if input.len() >= at + 6 { break at + 4; }
            }
        };
        let request = String::from_utf8_lossy(&input[..split]);
        assert!(request.starts_with("POST /api/chats/child/work/rotate HTTP/1.1") || request.starts_with("POST /api/chats/child%2Fwork/rotate HTTP/1.1"), "{request}");
        assert!(request.to_ascii_lowercase().contains("content-length: 2"), "{request}");
        assert!(request.to_ascii_lowercase().contains("idempotency-key:"), "one explicit retry shares its receipt: {request}");
        assert_eq!(&input[split..], b"{}");
        let body = serde_json::json!({"snapshot":{
            "chatId":"fresh","sessionId":"fake:fresh","harnessId":"fake","status":"idle","title":"Fresh",
            "items":[],"pending":[],"capabilities":{},"config":{},"workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}
        }});
        let response = serde_json::to_string(&body).unwrap();
        write!(socket,"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).unwrap();
    });
    let client = Client::new(&base).unwrap();
    let answer = client.rotate("child/work").unwrap();
    assert_eq!(answer["snapshot"]["chatId"],"fresh");
    assert_eq!(answer["snapshot"]["sessionId"],"fake:fresh");
    worker.join().unwrap();
}
