//! The bot-memory calls against a local socket: the exact routes and bodies the
//! server's `/api/bots/:id/memory*` and `/api/bot-memory/about` routes accept.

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
fn bot_memory_calls_hit_the_exact_routes_with_the_exact_bodies() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let script: [(&str, Option<Value>, &str); 7] = [
            ("DELETE /api/bots/bot%2F1 HTTP/1.1", None, r#"{"ok":true}"#),
            ("GET /api/bots/bot%2F1/memory HTTP/1.1", None, r#"{"rules":["Be brief"],"preferences":[],"worklog":[]}"#),
            ("POST /api/bots/bot%2F1/memory/rows HTTP/1.1", Some(json!({"op":"add","kind":"rule","text":"Be brief"})), r#"{"memory":{"rules":["Be brief"],"preferences":[],"worklog":[]},"change":{"id":"c1","kind":"add","rowKind":"rule","text":"Be brief","prevText":null,"fromKind":null,"fromIndex":null,"added":null,"undone":false,"index":0,"at":1}}"#),
            ("GET /api/bots/bot%2F1/memory/changes HTTP/1.1", None, r#"{"changes":[]}"#),
            ("POST /api/bots/bot%2F1/memory/changes/c%2F1/undo HTTP/1.1", Some(json!({})), r#"{"rules":[],"preferences":[],"worklog":[]}"#),
            ("GET /api/bot-memory/about HTTP/1.1", None, r#"{"name":"Drishal","timezone":"Europe/Berlin","languages":"en"}"#),
            ("PUT /api/bot-memory/about HTTP/1.1", Some(json!({"name":"Drishal","timezone":"Europe/Berlin","languages":"en, de"})), r#"{"name":"Drishal","timezone":"Europe/Berlin","languages":"en, de"}"#),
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
    assert_eq!(client.delete_bot("bot/1").unwrap()["ok"], true);
    assert_eq!(client.bot_memory("bot/1").unwrap()["rules"][0], "Be brief");
    let applied = client.bot_memory_row("bot/1", json!({"op":"add","kind":"rule","text":"Be brief"})).unwrap();
    assert_eq!(applied["change"]["id"], "c1");
    assert_eq!(client.bot_memory_changes("bot/1").unwrap()["changes"], json!([]));
    assert_eq!(client.undo_bot_memory_change("bot/1", "c/1").unwrap()["rules"], json!([]));
    assert_eq!(client.about_you().unwrap()["name"], "Drishal");
    assert_eq!(client.save_about_you(json!({"name":"Drishal","timezone":"Europe/Berlin","languages":"en, de"})).unwrap()["languages"], "en, de");
    server.join().unwrap();
}
