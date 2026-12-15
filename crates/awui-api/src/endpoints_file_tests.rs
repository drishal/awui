//! Request-shape tests for the file viewer: list, confined read, media bytes and raw upload.
use crate::{FileList, FileUpload, FileView, Method, endpoints};

#[test]
fn file_routes_keep_ids_paths_and_names_in_their_own_route_and_query() {
    let list = endpoints::project_files("proj/one", "a&b");
    assert_eq!((list.method, list.path.as_str()), (Method::Get, "/api/workspaces/proj%2Fone/files"));
    assert_eq!(list.query, [("q".into(), "a&b".into())]);
    assert!(list.body.is_none());

    let file = endpoints::project_file("proj/one", "src/a&b.txt");
    assert_eq!((file.method, file.path.as_str()), (Method::Get, "/api/workspaces/proj%2Fone/file"));
    assert_eq!(file.query, [("path".into(), "src/a&b.txt".into())]);

    let media = endpoints::project_media("proj/one", "assets/shot #1.png");
    assert_eq!((media.method, media.path.as_str()), (Method::Get, "/api/workspaces/proj%2Fone/media"));
    assert_eq!(media.query, [("path".into(), "assets/shot #1.png".into())]);

    let upload = endpoints::project_upload("proj/one", "new #1.bin", "image/png", b"\x00\x89\xff").expect("raw request");
    assert_eq!(upload.method, Method::Post);
    assert_eq!(upload.path, "/api/workspaces/proj%2Fone/upload");
    assert_eq!(upload.query, [("name".into(), "new #1.bin".into())]);
    assert_eq!(upload.content_type, "image/png");
    assert_eq!(upload.body, b"\x00\x89\xff");

    let fallback = endpoints::project_upload("w", "a.txt", "", b"hi").expect("typed raw body");
    assert_eq!(fallback.content_type, "application/octet-stream");
    assert_eq!(fallback.body, b"hi");
}

#[test]
fn upload_refuses_oversize_and_bad_header_before_any_wire_bytes() {
    let over = vec![0u8; endpoints::MAX_UPLOAD_BYTES + 1];
    let error = endpoints::project_upload("w", "big.bin", "application/octet-stream", &over).unwrap_err();
    assert!(error.to_string().contains("8 MiB"), "{error}");
    let exact = endpoints::project_upload("w", "big.bin", "application/octet-stream", &over[..endpoints::MAX_UPLOAD_BYTES]).expect("the limit itself is allowed");
    assert_eq!(exact.body.len(), endpoints::MAX_UPLOAD_BYTES);
    let bad = endpoints::project_upload("w", "a.txt", "text/plain\r\nX-Evil: 1", b"hi").unwrap_err();
    assert!(bad.to_string().contains("invalid"), "{bad}");
}

#[test]
fn recorded_file_shapes_decode_without_losing_truncation_or_binary_state() {
    let list: FileList = crate::decode(crate::Response { status: 200, body: br#"{"files":["README.md","src/a&b.txt","assets/shot #1.png"]}"#.to_vec() }).expect("list envelope");
    assert_eq!(list.files, ["README.md", "src/a&b.txt", "assets/shot #1.png"]);
    let view: FileView = crate::decode(crate::Response { status: 200, body: br##"{"path":"big.md","binary":false,"text":"# first\n","truncated":true,"size":90000,"lines":1}"##.to_vec() }).expect("file envelope");
    assert!(view.truncated);
    assert!(!view.binary);
    assert_eq!((view.size, view.lines), (90000, 1));
    assert_eq!(view.text.as_deref(), Some("# first\n"));
    let binary: FileView = crate::decode(crate::Response { status: 200, body: br#"{"path":"blob.bin","binary":true,"text":null,"size":32,"truncated":false,"lines":0}"#.to_vec() }).expect("binary envelope");
    assert_eq!(binary.text, None);
    assert!(binary.binary);
    assert_eq!((binary.size, binary.lines, binary.truncated), (32, 0, false));
    let uploaded: FileUpload = crate::decode(crate::Response { status: 201, body: br#"{"path":"new #1.bin","bytes":3}"#.to_vec() }).expect("upload envelope");
    assert_eq!((uploaded.path.as_str(), uploaded.bytes), ("new #1.bin", 3));
    let refusal = crate::decode::<FileView>(crate::Response { status: 404, body: br#"{"code":"not_listed","error":"Only the project's own files open here"}"#.to_vec() }).unwrap_err();
    assert!(matches!(refusal, crate::ApiError::Http { status: 404, code: _, message } if message == "Only the project's own files open here"));
}
