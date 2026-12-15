//! The guest-link calls against a local socket: the exact routes and bodies the
//! server's `/api/guests` (and pinned-page guest) routes accept. No real server.

use awui_client::Client;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

fn read_request(stream: &mut TcpStream) -> String {
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    let expected = loop {
        let count = stream.read(&mut buffer).unwrap();
        assert!(count > 0, "request ended before its declared body");
        bytes.extend_from_slice(&buffer[..count]);
        let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let headers = String::from_utf8_lossy(&bytes[..split]);
        let length = headers.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap())
        }).unwrap_or(0);
        break split + length;
    };
    while bytes.len() < expected {
        let count = stream.read(&mut buffer).unwrap();
        assert!(count > 0, "body ended before Content-Length");
        bytes.extend_from_slice(&buffer[..count]);
    }
    String::from_utf8(bytes).unwrap()
}

fn reply(stream: &mut TcpStream, body: &str) {
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

#[test]
fn guest_link_calls_hit_the_exact_routes_with_the_exact_bodies() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        // (request line, body the client must send, answer)
        let script: [(&str, Option<Value>, &str); 7] = [
            ("GET /api/guests/pi/native%2Fone HTTP/1.1", None, r#"{"guests":[{"id":"g1","expiresAt":99,"browserSession":"bound","pending":[]}]}"#),
            ("POST /api/guests/pi/native%2Fone HTTP/1.1", Some(json!({"workspaceId":"ws-1"})), r#"{"guest":{"id":"g1"},"url":"/guest/tok.en-1"}"#),
            ("POST /api/guests/g1/messages/m1/send HTTP/1.1", Some(json!({})), r#"{"ok":true}"#),
            ("POST /api/guests/g1/messages/m2/dismiss HTTP/1.1", Some(json!({})), r#"{"ok":true}"#),
            ("DELETE /api/guests/g1 HTTP/1.1", None, r#"{"ok":true}"#),
            ("POST /api/pages/bot/bot-1/rend123/guests HTTP/1.1", Some(json!({})), r#"{"guest":{"id":"pg1"},"url":"/page-guest/tok.en-2"}"#),
            ("DELETE /api/pages/bot/bot-1/rend123/guests/pg1 HTTP/1.1", None, r#"{"ok":true}"#),
        ];
        for (line, body, answer) in script {
            let (mut socket, _) = listener.accept().unwrap();
            let request = read_request(&mut socket);
            assert!(request.starts_with(&format!("{line}\r\n")), "actual route: {request}");
            match body {
                Some(expected_body) => {
                    let split = request.find("\r\n\r\n").unwrap() + 4;
                    let sent: Value = serde_json::from_str(&request[split..]).unwrap();
                    assert_eq!(sent, expected_body, "request: {request}");
                }
                None => assert!(!request.to_ascii_lowercase().contains("content-length: 0\r\ncontent-type"), "a bodyless call sends no JSON body: {request}"),
            }
            reply(&mut socket, answer);
        }
    });
    let client = Client::new(&base).unwrap();
    let links = client.guest_links("pi", "native/one").unwrap();
    assert_eq!(links["guests"][0]["id"], "g1");
    let created = client.create_guest_link("pi", "native/one", "ws-1").unwrap();
    assert_eq!(created["url"], "/guest/tok.en-1");
    client.send_guest_message("g1", "m1").unwrap();
    client.dismiss_guest_message("g1", "m2").unwrap();
    client.revoke_guest_link("g1").unwrap();
    let page = client.create_page_guest_link("bot", "bot-1", "rend123").unwrap();
    assert_eq!(page["url"], "/page-guest/tok.en-2");
    client.revoke_page_guest_link("bot", "bot-1", "rend123", "pg1").unwrap();
    server.join().unwrap();
}
