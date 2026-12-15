//! The Usage dialog's reads, asserted at the wire: the plain report, the refreshed report (`refresh=1`), and the
//! plan limits read the Refresh button also makes. Loopback only; the exact request lines are the contract.
use awui_client::Client;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

fn read_head(stream: &mut TcpStream) -> String {
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let count = stream.read(&mut buffer).unwrap();
        bytes.extend_from_slice(&buffer[..count]);
        if count == 0 || bytes.windows(4).any(|w| w == b"\r\n\r\n") {
            return String::from_utf8_lossy(&bytes).into_owned();
        }
    }
}

fn serve_once(body: &str) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let body = body.to_string();
    let handle = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let head = read_head(&mut socket);
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        head
    });
    (base, handle)
}

#[test]
fn the_plain_report_asks_for_the_range_only() {
    let (base, server) = serve_once(r#"{"byDay":[],"byHarness":[]}"#);
    Client::new(&base).unwrap().usage_report(30).unwrap();
    let head = server.join().unwrap();
    assert!(head.starts_with("GET /api/usage?days=30 HTTP/1.1"), "{head}");
}

#[test]
fn the_refreshed_report_asks_the_server_to_reread() {
    let (base, server) = serve_once(r#"{"byDay":[],"byHarness":[]}"#);
    Client::new(&base).unwrap().usage_report_refreshed(7, true).unwrap();
    let head = server.join().unwrap();
    assert!(head.starts_with("GET /api/usage?days=7&refresh=1 HTTP/1.1"), "{head}");
}

#[test]
fn the_limits_read_is_a_plain_get() {
    let (base, server) = serve_once(r#"{"accounts":[],"errors":[]}"#);
    let limits = Client::new(&base).unwrap().limits().unwrap();
    assert_eq!(limits["accounts"], serde_json::json!([]));
    let head = server.join().unwrap();
    assert!(head.starts_with("GET /api/limits HTTP/1.1"), "{head}");
}
