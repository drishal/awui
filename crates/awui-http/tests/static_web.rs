//! The web bundle as the binary serves it: a real embedded map, through the real
//! router, with the compression a browser actually asks for. The one claim here is
//! the shape HTTP clients depend on — the announced length is the number of bytes
//! the body really carries (compressed, cached, or a HEAD's future GET), never the
//! file's raw length.
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, build_app};
use awui_http::assets::{EmbeddedFile, WebAssets};
use awui_http::boards::Board;
use awui_http::invites::InviteStore;
use awui_http::terminal::Terminals;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use tower::ServiceExt;

const ASSET: &str = "/assets/main-test.js";
const SHELL: &[u8] = b"<!doctype html><html><body><div id=\"root\"></div><p>awui embedded shell</p><script type=\"module\" src=\"/assets/main-test.js\"></script></body></html>";
static PNG: [u8; 4096] = [0x89; 4096];

/// Valid module source well past the compressor's 1 KiB gate and past a real
/// bundle's 300 KB, repetitive like a minified chunk.
fn bundle() -> Vec<u8> {
    let mut js = String::with_capacity(800 * 1024);
    js.push_str("const appRoot = document.getElementById(`root`);\n");
    for line in 0..12_000 {
        js.push_str("export function part_");
        js.push_str(&line.to_string());
        js.push_str("(value) { return value * 2 + 'root'; }\n");
    }
    js.into_bytes()
}

struct Fixture {
    root: PathBuf,
    app: Router,
    raw: &'static [u8],
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

async fn fixture() -> Fixture {
    use std::os::unix::fs::PermissionsExt;

    let root = std::env::temp_dir().join(format!(
        "awui-static-web-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    for dir in ["repo", "home", "state"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::set_permissions(root.join("state"), std::fs::Permissions::from_mode(0o700)).unwrap();

    let (workspaces, warnings) = Workspaces::create(
        std::slice::from_ref(&root.join("repo")),
        root.join("home"),
    )
    .await;
    assert!(warnings.is_empty(), "{warnings:?}");
    let env = Env::from_pairs(&[
        ("HOST", "127.0.0.1"),
        ("PORT", "4999"),
        ("HOME", root.join("home").to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()),
        ("WORKSPACE_ROOTS", root.join("repo").to_str().unwrap()),
        ("AWUI_HERDR", "0"),
    ]);
    let config = load_config(&env, None).unwrap();

    let big: &'static [u8] = Box::leak(bundle().into_boxed_slice());
    assert!(big.len() > 300 * 1024, "the fixture must exercise a main-bundle sized file");
    let adapter: Arc<dyn Adapter> = Arc::new(FakeAdapter::default());
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let runner = || awui_core::github::Runner::new("gh", "git");
    let options = AppOptions {
        config: config.clone(),
        web: WebAssets::embedded_only(vec![
            EmbeddedFile { path: "/index.html", content_type: "text/html; charset=utf-8", bytes: SHELL },
            EmbeddedFile { path: ASSET, content_type: "text/javascript; charset=utf-8", bytes: big },
            EmbeddedFile { path: "/icon.png", content_type: "image/png", bytes: &PNG },
        ]),
        secret: vec![7; 32],
        password: None,
        user_config: None,
        env,
        version: "test".into(),
        terminals: Arc::new(Terminals::new()),
        workspaces: Arc::new(workspaces),
        chats,
        harnesses: vec![adapter.status()],
        adapters: vec![adapter],
        orchestration: None,
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(runner(), &config.state_dir.join("pr-stacks.json"))),
        github: runner(),
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
        log: Arc::new(|_| {}),
    };
    let (app, _state) = build_app(options, InviteStore::open(None), Board::open(None), SavedPrompts::open(None));
    Fixture { root, app, raw: big }
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

async fn request(app: &Router, method: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>(
        "127.0.0.1:4567".parse().unwrap(),
    ));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes().to_vec();
    Answer { status, headers, body }
}

fn length(answer: &Answer) -> usize {
    answer
        .headers
        .get(header::CONTENT_LENGTH)
        .expect("a static answer states its length")
        .to_str()
        .unwrap()
        .parse()
        .unwrap()
}

fn encoding(answer: &Answer) -> Option<&str> {
    answer
        .headers
        .get(header::CONTENT_ENCODING)
        .map(|value| value.to_str().unwrap())
}

fn decode_br(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    brotli::Decompressor::new(bytes, 4096)
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn decode_gzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .unwrap();
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compressed_asset_announces_the_bytes_it_sends() {
    let fixture = fixture().await;

    let identity = request(&fixture.app, "GET", ASSET, &[]).await;
    assert_eq!(identity.status, StatusCode::OK);
    assert_eq!(identity.body, fixture.raw);
    assert_eq!(length(&identity), fixture.raw.len());
    assert_eq!(encoding(&identity), None);

    // A real browser sends all three; brotli is the one it gets.
    let br = request(
        &fixture.app,
        "GET",
        ASSET,
        &[("accept-encoding", "gzip, deflate, br")],
    )
    .await;
    assert_eq!(br.status, StatusCode::OK);
    assert_eq!(encoding(&br), Some("br"));
    assert_eq!(
        length(&br),
        br.body.len(),
        "content-length is the compressed body's length, not the file's raw length"
    );
    assert_ne!(length(&br), fixture.raw.len());
    assert!(br.body.len() < fixture.raw.len());
    assert_eq!(decode_br(&br.body), fixture.raw);

    let gzip = request(&fixture.app, "GET", ASSET, &[("accept-encoding", "gzip")]).await;
    assert_eq!(gzip.status, StatusCode::OK);
    assert_eq!(encoding(&gzip), Some("gzip"));
    assert_eq!(length(&gzip), gzip.body.len());
    assert_eq!(decode_gzip(&gzip.body), fixture.raw);

    // The compressed copy is cached per encoding; the second answer is the same bytes
    // and still states their own length.
    let cached = request(&fixture.app, "GET", ASSET, &[("accept-encoding", "br")]).await;
    assert_eq!(encoding(&cached), Some("br"));
    assert_eq!(cached.body, br.body);
    assert_eq!(length(&cached), cached.body.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_head_states_what_its_get_would_send_without_a_body() {
    let fixture = fixture().await;
    let br = request(&fixture.app, "GET", ASSET, &[("accept-encoding", "br")]).await;

    let head = request(&fixture.app, "HEAD", ASSET, &[("accept-encoding", "br")]).await;
    assert_eq!(head.status, StatusCode::OK);
    assert!(head.body.is_empty());
    assert_eq!(encoding(&head), Some("br"));
    assert_eq!(length(&head), br.body.len());
    assert_eq!(
        head.headers.get(header::CONTENT_ENCODING).map(|v| v.to_str().unwrap()),
        br.headers.get(header::CONTENT_ENCODING).map(|v| v.to_str().unwrap()),
        "one encoding header, not a second appended copy"
    );

    let raw_head = request(&fixture.app, "HEAD", ASSET, &[]).await;
    assert!(raw_head.body.is_empty());
    assert_eq!(encoding(&raw_head), None);
    assert_eq!(length(&raw_head), fixture.raw.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_negotiated_encoding_changes_the_body() {
    let fixture = fixture().await;
    for accept in ["identity", "br;q=0, gzip;q=0", "gzip;q=0, br;q=0", "deflate"] {
        let answer = request(&fixture.app, "GET", ASSET, &[("accept-encoding", accept)]) .await;
        assert_eq!(answer.status, StatusCode::OK, "{accept}");
        assert_eq!(encoding(&answer), None, "{accept} must fall back to identity");
        assert_eq!(answer.body, fixture.raw, "{accept}");
        assert_eq!(length(&answer), answer.body.len(), "{accept}");
    }

    // A raster is never compressed, even when the client asks for it.
    let png = request(&fixture.app, "GET", "/icon.png", &[("accept-encoding", "br")]).await;
    assert_eq!(png.status, StatusCode::OK);
    assert_eq!(encoding(&png), None);
    assert_eq!(png.body, PNG);
    assert_eq!(length(&png), PNG.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn embedded_assets_keep_their_absent_validators_and_the_shell_fallback() {
    let fixture = fixture().await;

    // The embedded path never sent an ETag or Last-Modified, so a conditional request
    // is answered in full rather than inventing a 304 from validators nobody received.
    let conditional = request(
        &fixture.app,
        "GET",
        ASSET,
        &[
            ("if-none-match", "*"),
            ("if-modified-since", "Sun, 06 Nov 1994 08:49:37 GMT"),
        ],
    )
    .await;
    assert_eq!(conditional.status, StatusCode::OK);
    assert_eq!(conditional.body, fixture.raw);
    assert!(conditional.headers.get(header::ETAG).is_none());
    assert!(conditional.headers.get(header::LAST_MODIFIED).is_none());

    // An unknown path is the single-page app's shell, not a 404.
    let deep = request(&fixture.app, "GET", "/some/deep/link", &[("accept-encoding", "br")]).await;
    assert_eq!(deep.status, StatusCode::OK);
    assert_eq!(
        deep.headers.get(header::CONTENT_TYPE).unwrap(),
        "text/html; charset=utf-8"
    );
    assert_eq!(deep.body, SHELL);
    assert_eq!(length(&deep), deep.body.len());
    assert_eq!(encoding(&deep), None, "the shell document is served as built");
}
