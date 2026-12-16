//! The pinned-page calls against a local socket: the exact routes and bodies the
//! server's `/api/team-pages` and `/api/pages` routes accept. No real server.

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

const REN: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn pinned_page_calls_hit_the_exact_routes_with_the_exact_bodies() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let listed = format!(r#"{{"pages":[{{"owner":{{"kind":"bot","id":"bot/1"}},"renderId":"{REN}","title":"Team report","versions":[{{"id":"{REN}","title":"Team report","height":520,"at":1,"source":"chat"}}],"createdAt":1,"updatedAt":2,"guests":[{{"id":"pg1","expiresAt":99,"claimed":false}}]}}]}}"#);
        let pinned = format!(r#"{{"owner":{{"kind":"room","id":"room-1"}},"renderId":"{REN}","title":"Team report","versions":[{{"id":"{REN}","title":"Team report","height":520,"at":1,"source":"chat"}}],"createdAt":1,"updatedAt":2,"guests":[]}}"#);
        // (request line, body the client must send, answer)
        let script: Vec<(&str, Option<Value>, String)> = vec![
            ("GET /api/team-pages/bot/bot%2F1 HTTP/1.1", None, listed),
            ("POST /api/pages HTTP/1.1", Some(json!({"owner": {"kind": "room", "id": "room-1"}, "chatId": "chat-1", "renderId": REN})), pinned),
            ("DELETE /api/pages/bot/bot%2F1/0123456789abcdef0123456789abcdef HTTP/1.1", None, r#"{"ok":true}"#.into()),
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
            reply(&mut socket, &answer);
        }
    });
    let client = Client::new(&base).unwrap();
    let pages = client.team_pages("bot", "bot/1").unwrap();
    assert_eq!(pages["pages"][0]["title"], "Team report");
    assert_eq!(pages["pages"][0]["guests"][0]["id"], "pg1");
    let pinned = client.pin_page("room", "room-1", "chat-1", REN).unwrap();
    assert_eq!(pinned["owner"]["kind"], "room");
    assert_eq!(pinned["versions"].as_array().unwrap().len(), 1);
    client.unpin_page("bot", "bot/1", REN).unwrap();
    server.join().unwrap();
}

#[test]
fn an_unknown_owner_kind_is_refused_before_any_request() {
    let client = Client::new("http://127.0.0.1:1").unwrap();
    assert!(client.team_pages("team", "x").is_err());
    assert!(client.unpin_page("team", "x", REN).is_err());
}
