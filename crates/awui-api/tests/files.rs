//! File viewer contract fixtures and request shapes: the golden envelopes match
//! `src/server/file-view.ts` and `src/server/project-upload.ts`; the bounds are the
//! server's own (512 KB view, 20 MB media, 8 MB upload).
use awui_api::endpoints::{self, MAX_MEDIA_BYTES, MAX_UPLOAD_BYTES, VIEW_BYTES};
use awui_api::{FileList, FileUpload, FileView, Method};

fn fixture(name: &str) -> &'static str {
    match name {
        "list" => include_str!("fixtures/files-list.json"),
        "truncated" => include_str!("fixtures/files-view-truncated.json"),
        "binary" => include_str!("fixtures/files-view-binary.json"),
        "upload" => include_str!("fixtures/files-upload.json"),
        _ => panic!("unknown file fixture {name}"),
    }
}

#[test]
fn file_list_and_bounded_view_fixtures_decode_at_the_servers_bounds() {
    assert_eq!(VIEW_BYTES, 512 * 1024);
    assert_eq!(MAX_MEDIA_BYTES, 20 * 1024 * 1024);
    assert_eq!(MAX_UPLOAD_BYTES, 8 * 1024 * 1024);

    let list: FileList = serde_json::from_str(fixture("list")).unwrap();
    assert_eq!(list.files, ["README.md", "src/a&b.txt", "assets/shot #1.png"]);

    let truncated: FileView = serde_json::from_str(fixture("truncated")).unwrap();
    assert_eq!(truncated.path, "docs/guide.md");
    assert!(truncated.truncated && !truncated.binary);
    assert_eq!((truncated.size, truncated.lines), (90000, 3));
    assert_eq!(truncated.text.as_deref(), Some("# Bounded view\n\nThe first 512 KB end at a whole line.\n"));

    let binary: FileView = serde_json::from_str(fixture("binary")).unwrap();
    assert!(binary.binary);
    assert_eq!(binary.text, None);
    assert_eq!((binary.size, binary.lines, binary.truncated), (32, 0, false));

    let uploaded: FileUpload = serde_json::from_str(fixture("upload")).unwrap();
    assert_eq!((uploaded.path.as_str(), uploaded.bytes), ("new #1.bin", 3));
}

#[test]
fn file_view_and_media_use_get_with_confined_paths_and_the_upload_is_a_raw_post() {
    let list = endpoints::project_files("proj/one", "a&b");
    assert_eq!((list.method, list.path.as_str()), (Method::Get, "/api/workspaces/proj%2Fone/files"));
    assert_eq!(list.query, [("q".into(), "a&b".into())]);

    let file = endpoints::project_file("proj/one", "docs/a&b.md");
    assert_eq!((file.method, file.path.as_str()), (Method::Get, "/api/workspaces/proj%2Fone/file"));
    assert_eq!(file.query, [("path".into(), "docs/a&b.md".into())]);

    let media = endpoints::project_media("proj/one", "assets/shot #1.png");
    assert_eq!((media.method, media.path.as_str()), (Method::Get, "/api/workspaces/proj%2Fone/media"));
    assert_eq!(media.query, [("path".into(), "assets/shot #1.png".into())]);

    let upload = endpoints::project_upload("proj/one", "new #1.bin", "image/png", b"\x00\x89\xff").unwrap();
    assert_eq!(upload.method, Method::Post);
    assert_eq!(upload.path, "/api/workspaces/proj%2Fone/upload");
    assert_eq!(upload.query, [("name".into(), "new #1.bin".into())]);
    assert_eq!(upload.content_type, "image/png");
    assert_eq!(upload.body, b"\x00\x89\xff");

    let fallback = endpoints::project_upload("w", "a.txt", "", b"hi").unwrap();
    assert_eq!(fallback.content_type, "application/octet-stream");
    let over = vec![0u8; MAX_UPLOAD_BYTES + 1];
    assert!(endpoints::project_upload("w", "big.bin", "application/octet-stream", &over).unwrap_err().to_string().contains("8 MiB"));
    assert_eq!(endpoints::project_upload("w", "big.bin", "application/octet-stream", &over[..MAX_UPLOAD_BYTES]).unwrap().body.len(), MAX_UPLOAD_BYTES);
    assert!(endpoints::project_upload("w", "a.txt", "text/plain\r\nX: 1", b"hi").is_err());
}

#[test]
fn file_refusals_decode_from_the_servers_wire_shape() {
    let refusal = awui_api::decode::<FileView>(awui_api::Response {
        status: 404,
        body: br#"{"code":"not_listed","error":"Only the project's own files open here: what git tracks, or does not ignore"}"#.to_vec(),
    }).unwrap_err();
    assert!(matches!(refusal, awui_api::ApiError::Http { status: 404, code: _, message } if message.starts_with("Only the project's own files")));
}
