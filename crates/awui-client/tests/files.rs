//! Loopback proof for the file viewer's client routes: exact request lines, raw media bytes,
//! raw upload bytes, typed envelopes and the client-side response size bound.
use awui_client::{ApiError, Client};
use std::io::{Read, Write};
use std::net::TcpListener;

fn read_request(stream: &mut std::net::TcpStream) -> Vec<u8> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    let end = loop {
        let count = stream.read(&mut buffer).expect("request read");
        assert!(count > 0, "request ended before its declared body");
        bytes.extend_from_slice(&buffer[..count]);
        let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let head = String::from_utf8_lossy(&bytes[..split]);
        let length = head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap_or(0))
        }).unwrap_or(0);
        if bytes.len() >= split + length { break split + length; }
    };
    bytes[..end].to_vec()
}

fn line(request: &[u8]) -> String {
    String::from_utf8_lossy(&request[..request.windows(2).position(|w| w == b"\r\n").unwrap_or(request.len())]).into_owned()
}

fn find(request: &[u8], needle: &[u8]) -> bool {
    request.windows(needle.len()).any(|window| window == needle)
}

fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (listener, base)
}

#[test]
fn file_list_view_media_errors_and_upload_send_exact_routes_and_raw_bytes() {
    let (server, base) = listener();
    let receive = std::thread::spawn(move || {
        // 1. The ranked file list.
        let (mut socket, _) = server.accept().unwrap();
        let request = read_request(&mut socket);
        assert_eq!(line(&request), "GET /api/workspaces/proj%2Fone/files?q=a%26b HTTP/1.1");
        let body = r#"{"files":["README.md","src/a&b.txt"]}"#;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();

        // 2. A bounded text view, truncated at a line.
        let (mut socket, _) = server.accept().unwrap();
        let request = read_request(&mut socket);
        assert_eq!(line(&request), "GET /api/workspaces/proj%2Fone/file?path=docs%2Fguide.md HTTP/1.1");
        let body = r##"{"path":"docs/guide.md","size":90000,"text":"# bounded\n","binary":false,"truncated":true,"lines":1}"##;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();

        // 3. A binary view keeps null text and says binary.
        let (mut socket, _) = server.accept().unwrap();
        let request = read_request(&mut socket);
        assert_eq!(line(&request), "GET /api/workspaces/proj%2Fone/file?path=blob.bin HTTP/1.1");
        let body = r#"{"path":"blob.bin","size":32,"text":null,"binary":true,"truncated":false,"lines":0}"#;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();

        // 4. Media bytes come back untouched, including NUL and high bytes.
        let (mut socket, _) = server.accept().unwrap();
        let request = read_request(&mut socket);
        assert_eq!(line(&request), "GET /api/workspaces/w/media?path=shot%20%231.png HTTP/1.1");
        let bytes = b"\x89PNG\r\n\x1a\n\x00\xff";
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Disposition: inline\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
        socket.write_all(bytes).unwrap();

        // 5. A refused image keeps its server error words and code.
        let (mut socket, _) = server.accept().unwrap();
        let request = read_request(&mut socket);
        assert_eq!(line(&request), "GET /api/workspaces/w/media?path=page.svg HTTP/1.1");
        let body = r#"{"code":"not_an_image","error":"Only PNG, JPEG, GIF, and WebP images preview here"}"#;
        write!(socket, "HTTP/1.1 415 Unsupported Media Type\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();

        // 6. The raw upload posts the exact bytes with the supplied content type and name query.
        let (mut socket, _) = server.accept().unwrap();
        let request = read_request(&mut socket);
        assert_eq!(line(&request), "POST /api/workspaces/w/upload?name=new%20%231.bin HTTP/1.1");
        assert!(find(&request, b"content-type: image/png\r\n") || find(&request, b"Content-Type: image/png\r\n"), "{}", String::from_utf8_lossy(&request));
        let split = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        assert_eq!(&request[split..], b"\x00\x89\xff\x00");
        let body = r#"{"path":"new #1.bin","bytes":4}"#;
        write!(socket, "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();

        // 7. An upload without a type falls back to application/octet-stream.
        let (mut socket, _) = server.accept().unwrap();
        let request = read_request(&mut socket);
        assert_eq!(line(&request), "POST /api/workspaces/w/upload?name=plain.txt HTTP/1.1");
        assert!(find(&request, b"content-type: application/octet-stream\r\n") || find(&request, b"Content-Type: application/octet-stream\r\n"), "{}", String::from_utf8_lossy(&request));
        let split = request.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        assert_eq!(&request[split..], b"hi");
        let body = r#"{"path":"plain.txt","bytes":2}"#;
        write!(socket, "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });

    let client = Client::new(&base).unwrap();
    let list = client.project_file_list("proj/one", "a&b").expect("list");
    assert_eq!(list.files, ["README.md", "src/a&b.txt"]);
    let view = client.project_file_view("proj/one", "docs/guide.md").expect("view");
    assert!(view.truncated);
    assert_eq!((view.size, view.lines), (90000, 1));
    assert_eq!(view.text.as_deref(), Some("# bounded\n"));
    let binary = client.project_file_view("proj/one", "blob.bin").expect("binary");
    assert!(binary.binary && binary.text.is_none());
    assert_eq!(client.project_media("w", "shot #1.png").expect("media"), b"\x89PNG\r\n\x1a\n\x00\xff");
    let refusal = client.project_media("w", "page.svg").unwrap_err();
    assert!(matches!(refusal, ApiError::Http { status: 415, ref code, ref message } if code == "not_an_image" && message.contains("Only PNG")), "{refusal}");
    let uploaded = client.project_upload("w", "new #1.bin", b"\x00\x89\xff\x00", "image/png").expect("upload");
    assert_eq!((uploaded.path.as_str(), uploaded.bytes), ("new #1.bin", 4));
    let fallback = client.project_upload("w", "plain.txt", b"hi", "").expect("fallback upload");
    assert_eq!((fallback.path.as_str(), fallback.bytes), ("plain.txt", 2));
    receive.join().expect("exact file requests checked");
}

#[test]
fn media_response_over_the_20_mib_bound_is_refused_without_sending_a_big_body() {
    let (server, base) = listener();
    let receive = std::thread::spawn(move || {
        let (mut socket, _) = server.accept().unwrap();
        let request = read_request(&mut socket);
        assert_eq!(line(&request), "GET /api/workspaces/w/media?path=huge.png HTTP/1.1");
        let header = format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", awui_client::endpoints::MAX_MEDIA_BYTES + 1);
        socket.write_all(header.as_bytes()).unwrap();
        socket.write_all(&vec![0xAB; 64 * 1024]).unwrap();
    });
    let error = Client::builder(&base).with_timeout(std::time::Duration::from_secs(5)).build().unwrap().project_media("w", "huge.png").unwrap_err();
    assert!(matches!(error, ApiError::Transport(ref message) if message.contains("20 MiB")), "{error}");
    receive.join().unwrap();
}

#[test]
fn upload_over_8_mib_is_refused_before_a_connection() {
    let bytes = vec![0u8; awui_client::endpoints::MAX_UPLOAD_BYTES + 1];
    let error = Client::new("http://127.0.0.1:1").unwrap().project_upload("w", "big.bin", &bytes, "application/octet-stream").unwrap_err();
    assert!(error.to_string().contains("8 MiB"), "{error}");
    assert!(!matches!(error, ApiError::Transport(_)), "no socket was opened: {error}");
}
