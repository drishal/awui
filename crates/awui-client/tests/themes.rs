//! The theme library writes against a local socket: the exact POST/PUT/DELETE/GET-file
//! requests `ThemeLibrary.tsx` sends, and the typed answers they return. No real server.

use awui_client::{Client, ThemePolarity, ThemeSchemeInput};
use serde_json::{Value, json};
use std::collections::BTreeMap;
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

fn reply(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

fn entry_json(id: &str, name: &str) -> String {
    json!({"id":id,"name":name,"polarity":"dark","palette":{"base00":"#2b303b"},"vars":{"--bg":"#2b303b"},"themeColor":"#2b303b","fonts":{},"readOnly":false}).to_string()
}

fn body_of(request: &str) -> Value {
    let split = request.find("\r\n\r\n").unwrap() + 4;
    serde_json::from_str(&request[split..]).unwrap()
}

#[test]
fn theme_library_writes_send_the_exact_web_requests() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let yaml = "system: \"base16\"\nname: \"Ocean\"\n";
    let palette: BTreeMap<String, String> = [("base00", "#2b303b"), ("base0D", "#8fa1b3")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let scheme = ThemeSchemeInput { name: "Ocean copy".into(), variant: ThemePolarity::Dark, palette: palette.clone(), fonts: Default::default() };
    let server = std::thread::spawn(move || {
        // Upload, with Undo's id restore.
        let (mut socket, _) = listener.accept().unwrap();
        let text = read_request(&mut socket);
        assert!(text.starts_with("POST /api/themes "), "upload route: {text}");
        assert_eq!(body_of(&text), json!({"yaml": yaml, "id": "ocean"}));
        reply(&mut socket, "201 Created", "application/json", &entry_json("ocean", "Ocean"));
        // Duplicate: a built scheme, no fonts key when none are set.
        let (mut socket, _) = listener.accept().unwrap();
        let text = read_request(&mut socket);
        assert!(text.starts_with("POST /api/themes "), "duplicate route: {text}");
        assert_eq!(body_of(&text), json!({"name":"Ocean copy","variant":"dark","palette":palette}));
        reply(&mut socket, "201 Created", "application/json", &entry_json("ocean-copy", "Ocean copy"));
        // Update keeps the id in the path.
        let (mut socket, _) = listener.accept().unwrap();
        let text = read_request(&mut socket);
        assert!(text.starts_with("PUT /api/themes/ocean "), "update route: {text}");
        assert_eq!(body_of(&text), json!({"name":"Ocean copy","variant":"dark","palette":palette}));
        reply(&mut socket, "200 OK", "application/json", &entry_json("ocean", "Ocean copy"));
        // Delete answers the YAML Undo needs.
        let (mut socket, _) = listener.accept().unwrap();
        let text = read_request(&mut socket);
        assert!(text.starts_with("DELETE /api/themes/ocean "), "delete route: {text}");
        reply(&mut socket, "200 OK", "application/json", &json!({"id":"ocean","yaml":yaml}).to_string());
        // Export file text.
        let (mut socket, _) = listener.accept().unwrap();
        let text = read_request(&mut socket);
        assert!(text.starts_with("GET /api/themes/ocean/file "), "export route: {text}");
        reply(&mut socket, "200 OK", "text/yaml; charset=utf-8", yaml);
    });
    let client = Client::new(base).unwrap();
    let made = client.create_theme_yaml(yaml, Some("ocean")).unwrap();
    assert_eq!(made.id.as_deref(), Some("ocean"));
    assert_eq!(made.name, "Ocean");
    let copy = client.create_theme_scheme(&scheme, None).unwrap();
    assert_eq!(copy.id.as_deref(), Some("ocean-copy"));
    let updated = client.update_theme("ocean", &scheme).unwrap();
    assert_eq!(updated.name, "Ocean copy");
    let gone = client.delete_theme("ocean").unwrap();
    assert_eq!(gone.id, "ocean");
    assert_eq!(gone.yaml, yaml);
    assert_eq!(client.theme_file("ocean").unwrap(), yaml);
    server.join().unwrap();
}
