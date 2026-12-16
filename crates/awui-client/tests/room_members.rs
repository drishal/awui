//! The room-member and room-export calls against a local socket: the exact routes
//! and bodies the server's `/api/rooms/:id/members*` and `/export` routes accept.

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

fn reply(stream: &mut TcpStream, body: &str, content_type: &str) {
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

#[test]
fn room_member_calls_hit_the_exact_routes_with_the_exact_bodies() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let script: [(&str, Option<Value>, &str, &str); 4] = [
            ("POST /api/rooms/r%2F1/members HTTP/1.1", Some(json!({"botId":"scout","handle":"scout","rank":2,"canLead":true,"consultable":true,"consultants":[]})), r#"{"id":"r/1"}"#, "application/json"),
            ("DELETE /api/rooms/r%2F1/members/m%2F1 HTTP/1.1", None, r#"{"id":"r/1"}"#, "application/json"),
            ("POST /api/rooms/r%2F1/members/m%2F1/reset HTTP/1.1", Some(json!({})), r#"{"id":"r/1"}"#, "application/json"),
            ("GET /api/rooms/r%2F1/export HTTP/1.1", None, "# Release room\n\nhi\n", "text/markdown"),
        ];
        for (line, body, answer, content_type) in script {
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
            reply(&mut socket, answer, content_type);
        }
    });
    let client = Client::new(&base).unwrap();
    assert_eq!(client.add_member("r/1", &json!({"botId":"scout","handle":"scout","rank":2,"canLead":true,"consultable":true,"consultants":[]})).unwrap()["id"], "r/1");
    assert_eq!(client.remove_member("r/1", "m/1").unwrap()["id"], "r/1");
    assert_eq!(client.reset_member("r/1", "m/1").unwrap()["id"], "r/1");
    assert_eq!(client.room_export("r/1").unwrap(), "# Release room\n\nhi\n");
    server.join().unwrap();
}
