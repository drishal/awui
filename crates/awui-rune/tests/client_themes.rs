//! The theme-list HTTP contract used by Rune's Appearance chooser.
use awui_client::Client;
use std::io::{Read, Write};
use std::net::TcpListener;

#[test]
fn the_library_is_a_typed_read_only_get() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut request = [0u8; 2048];
        let count = socket.read(&mut request).unwrap();
        let text = String::from_utf8_lossy(&request[..count]);
        assert!(text.starts_with("GET /api/themes HTTP/1.1\r\n"), "{text}");
        let body = serde_json::json!({"themes":[{"id":"ocean","name":"Base16 Ocean","polarity":"dark","palette":{"base00":"#2b303b"},"vars":{"--bg":"#2b303b"},"themeColor":"#2b303b","fonts":{},"readOnly":true}],"selected":"ocean","writable":false,"max":64}).to_string();
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let list = Client::new(base).unwrap().themes().unwrap();
    assert_eq!(list.themes[0].id.as_deref(), Some("ocean"));
    assert_eq!(list.themes[0].vars.get("--bg").map(String::as_str), Some("#2b303b"));
    assert!(list.themes[0].read_only);
    assert_eq!(list.selected.as_deref(), Some("ocean"));
    worker.join().unwrap();
}
