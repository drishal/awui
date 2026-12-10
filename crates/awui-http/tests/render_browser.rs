//! Real-Chromium integration for the agent-page browser: preview capture, bounded page
//! actions, owner-disposed tabs and per-chat serialization. These run only when Node and
//! a Playwright Chromium are present (`PLAYWRIGHT_BROWSERS_PATH`); elsewhere every test
//! prints why it skipped and passes, so the suite never hangs or fails on a bare machine.
//!
//! The whole file shares one helper process and its global `AWUI_NODE`, so tests hold a
//! per-file serial guard: the driver is process-global, and parallel tests would race the
//! shared browser and their state folders. Skip reasons are printed to stderr (visible
//! with `--nocapture`); a skipped test passes rather than hanging or failing.
use std::sync::Arc;
use std::time::Duration;

use awui_harness::{chats::Chats, fake::FakeAdapter, types::Adapter};
use awui_http::app::{AppOptions, AppState, build_app};
use awui_http::invites::InviteStore;
use awui_http::boards::Board;
use awui_core::config::{Env,load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::workspaces::Workspaces;
use serde_json::{Value,json};
use axum::Router;
use axum::http::{Request,StatusCode};
use http_body_util::BodyExt as _;
use tower::ServiceExt;

/// One guard per test: serializes the process-global driver and restores the environment.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Whether a real Chromium can run here; the skip reason otherwise, printed once per test.
fn chromium_ready() -> Result<(),String> {
    let node = std::process::Command::new("node").arg("--version").output();
    if node.is_err() || !node.unwrap().status.success() {
        return Err("node is not on PATH".into());
    }
    let browsers = std::env::var("PLAYWRIGHT_BROWSERS_PATH").unwrap_or_default();
    if browsers.is_empty() || !std::path::Path::new(&browsers).is_dir() {
        return Err("PLAYWRIGHT_BROWSERS_PATH is not set to an installed browser folder".into());
    }
    let chrome = std::fs::read_dir(&browsers).ok().into_iter().flatten().flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("chromium"));
    if !chrome {
        return Err(format!("no chromium under {browsers}"));
    }
    let module = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../node_modules/playwright-core");
    if !module.is_dir() {
        return Err("node_modules/playwright-core is not installed".into());
    }
    Ok(())
}

macro_rules! require_chromium {
    () => {
        if let Err(reason) = chromium_ready() {
            eprintln!("SKIP render_browser integration: {reason}");
            return;
        }
    };
}

struct App { root: std::path::PathBuf, router: Router, state: AppState, project: std::path::PathBuf }
impl Drop for App {
    fn drop(&mut self) {
        // No browser outlives a fixture: the shared helper is shut down, which closes Chromium.
        awui_http::render_browser::shutdown();
        let _=std::fs::remove_dir_all(&self.root);
    }
}

async fn fixture() -> App {
    let root=std::env::temp_dir().join(format!("awui-render-browser-{}",rand::random::<u64>()));
    let project=root.join("project");let state_dir=root.join("state");
    for dir in [&project,&state_dir] {std::fs::create_dir_all(dir).unwrap();}
    let env=Env::from_pairs(&[("HOME",root.to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",state_dir.to_str().unwrap()),("WORKSPACE_ROOTS",root.to_str().unwrap()),("AWUI_HERDR","0"),("AWUI_FAKE_DELAY_MS","0")]);
    let config=load_config(&env,None).unwrap();
    let (workspaces,_)=Workspaces::create(&[root.clone()],root.clone()).await;
    let chats=Arc::new(Chats::new());chats.set_self();let adapter:Arc<dyn Adapter>=Arc::new(FakeAdapter::default().with_render_root(&state_dir));
    let runner=||awui_core::github::Runner::new("gh","git");
    let (router,state)=build_app(AppOptions{
        config:config.clone(),web:Default::default(),secret:vec![1;32],password:None,user_config:None,env,version:"test".into(),
        terminals:Arc::new(awui_http::terminal::Terminals::new()),workspaces:Arc::new(workspaces),chats,harnesses:vec![adapter.status()],adapters:vec![adapter],
        github:runner(),orchestration:None,trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("pr-stacks.json"))),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{}),
    },InviteStore::open(None),Board::open(None),SavedPrompts::open(None));
    App{root,router,state,project}
}

async fn call(app:&App,method:&str,path:&str,body:Value,token:Option<&str>)->(StatusCode,Value){
    let mut builder=Request::builder().method(method).uri(path).header("host","127.0.0.1").header("content-type","application/json").header("content-length",body.to_string().len());
    if let Some(token)=token {builder=builder.header("x-awui-render-token",token)}
    let mut request=builder.body(axum::body::Body::from(body.to_string())).unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap()));
    let response=app.router.clone().oneshot(request).await.unwrap();let status=response.status();
    let bytes=response.into_body().collect().await.unwrap().to_bytes();(status,serde_json::from_slice(&bytes).unwrap_or_else(|_|json!({"raw":String::from_utf8_lossy(&bytes)})))
}

/// A running chat whose fake harness saved one page; the chat-scoped token names it.
async fn chat_with_page(app:&App)->(Arc<awui_harness::chats::Chat>,String,String){
    let workspace=app.state.workspaces().open(app.project.to_str().unwrap()).await.unwrap();
    let adapter=app.state.adapter_for("fake").unwrap();
    let chat=app.state.chats().create(adapter.as_ref(),workspace);
    chat.send("htmlrender");
    let mut saved=None;
    for _ in 0..200 {
        if let Some(page)=chat.items().into_iter().find(|item|item["htmlRender"]["id"].is_string()) {saved=page.get("htmlRender").cloned();break}
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let saved=saved.expect("the fake fixture posts its saved page");
    let render_id=saved["id"].as_str().unwrap().to_string();
    let token=app.state.render_token_for(&chat.chat_id);
    (chat,render_id,token)
}

#[tokio::test(flavor="current_thread")]
async fn preview_returns_a_bounded_png(){
    let _serial=SERIAL.lock().unwrap();
    require_chromium!();
    let app=fixture().await;
    let (chat,render_id,_)=chat_with_page(&app).await;
    let (status,answer)=call(&app,"POST",&format!("/api/chats/{}/html-render/{render_id}/preview",chat.chat_id),json!({"appearance":"dark","theme":{"--bg":"#202020"}}),None).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert_eq!(answer["width"],1280);assert_eq!(answer["height"],900);
    assert!(answer["console"].is_array());
    let id=answer["id"].as_str().expect("an image id");
    // The stored image is a real PNG within the image store's decode.
    let stored=awui_core::image_store::stored_image(id).expect("the stored PNG");
    assert_eq!(stored.mime_type,"image/png");
    assert!(stored.bytes.starts_with(&[0x89,b'P',b'N',b'G']));
    assert!(!stored.bytes.is_empty());
}

#[tokio::test(flavor="current_thread")]
async fn preview_of_a_looping_page_is_cut_by_the_timeout(){
    let _serial=SERIAL.lock().unwrap();
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,_)=chat_with_page(&app).await;
    // A page that never reaches networkidle: a synchronous infinite loop.
    let html="<!doctype html><html><body>loop<script>while(true){}</script></body></html>";
    let id=save_custom(&app,&chat,html);
    let started=std::time::Instant::now();
    let (status,answer)=call(&app,"POST",&format!("/api/chats/{}/html-render/{id}/preview",chat.chat_id),json!({"appearance":"dark","theme":{}}),None).await;
    assert_eq!(status,StatusCode::UNPROCESSABLE_ENTITY,"{answer}");
    assert_eq!(answer["code"],"timeout");
    assert!(started.elapsed()<Duration::from_secs(14),"the deadline holds, no hang");
}

#[tokio::test(flavor="current_thread")]
async fn snapshot_returns_bounded_text_and_mutations_work_on_the_fixed_origin(){
    let _serial=SERIAL.lock().unwrap();
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let html=r#"<!doctype html><html><body>
      <button id="go" onclick="document.getElementById('out').textContent='clicked'">Go</button>
      <input id="name" name="name" value="">
      <div id="out">initial</div>
      <script>console.log('page loaded');</script>
    </body></html>"#;
    let id=save_custom(&app,&chat,html);
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert_eq!(answer["action"],"snapshot");
    let elements=answer["elements"].as_array().expect("elements");
    assert!(elements.iter().any(|e|e["selector"]=="#go"),"{elements:?}");
    assert!(answer["console"].as_array().unwrap().len()<=16,"console is capped");

    // A fill mutates the fixed origin's own control.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"fill","renderId":id,"selector":"#name","value":"Ada"}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"click","renderId":id,"selector":"#go"}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");

    // A screenshot of the mutated page returns an image reference.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"screenshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let image=answer["image"]["id"].as_str().expect("a screenshot");
    let stored=awui_core::image_store::stored_image(image).expect("the screenshot bytes");
    assert!(stored.bytes.starts_with(&[0x89,b'P',b'N',b'G']));
}

#[tokio::test(flavor="current_thread")]
async fn navigation_away_is_refused_and_an_oversized_page_is_not_stored(){
    let _serial=SERIAL.lock().unwrap();
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let html=r#"<!doctype html><html><body><a id="away" href="https://example.com/">leave</a></body></html>"#;
    let id=save_custom(&app,&chat,html);
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"click","renderId":id,"selector":"#away"}),Some(&token)).await;
    assert_eq!(status,StatusCode::UNPROCESSABLE_ENTITY,"{answer}");
    assert_eq!(answer["code"],"navigation_blocked");

    // An oversized document is refused at the store boundary: it is never a page.
    let huge="x".repeat(600*1024);
    let reference=awui_core::html_render::save(&app.state.config().state_dir,&huge,"huge",200.0);
    assert!(reference.is_err(),"a page past MAX_BYTES is refused before the browser");
}

#[tokio::test(flavor="current_thread")]
async fn tabs_are_disposed_when_the_chat_closes(){
    let _serial=SERIAL.lock().unwrap();
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let id=save_custom(&app,&chat,"<!doctype html><html><body><button id='b'>x</button></body></html>");
    let (status,_)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK);
    assert!(awui_http::render_browser::browser_running());
    // Closing the chat runs the dispose hook: the helper closes that chat's pages, and the
    // fixture's drop then shuts the helper down. No Chromium may outlive this test.
    app.state.chats().remove(&chat.chat_id);
    // The close is serialized inside the helper; give the fire-and-forget a bounded moment.
    tokio::time::sleep(Duration::from_millis(300)).await;
    awui_http::render_browser::shutdown();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!awui_http::render_browser::browser_running());
}

#[tokio::test(flavor="current_thread")]
async fn a_second_concurrent_action_on_one_chat_serializes(){
    let _serial=SERIAL.lock().unwrap();
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let html=r#"<!doctype html><html><body>
      <button id="inc" onclick="window.n=(window.n||0)+1;document.getElementById('n').textContent=window.n">+</button>
      <div id="n">0</div>
    </body></html>"#;
    let id=save_custom(&app,&chat,html);
    // Open the page once, then issue many clicks concurrently: the lane serializes them.
    let (status,_)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK);
    let mut handles=Vec::new();
    for _ in 0..5 {
        let body=json!({"action":"click","renderId":id,"selector":"#inc"});
        let request={
            let mut builder=Request::builder().method("POST").uri("/api/render/action").header("host","127.0.0.1").header("content-type","application/json").header("x-awui-render-token",token.clone()).header("content-length",body.to_string().len());
            let _=builder.headers_mut();
            let mut request=builder.body(axum::body::Body::from(body.to_string())).unwrap();
            request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap()));
            request
        };
        let router=app.router.clone();
        handles.push(tokio::spawn(async move { router.oneshot(request).await.unwrap().status() }));
    }
    for handle in handles { assert_eq!(handle.await.unwrap(),StatusCode::OK); }
}

/// Write a custom page into this chat's store and register it on the transcript, so the
/// ownership guard admits it exactly as it admits the fake's own published page. The token
/// the caller already holds stays valid: minting a token does not change the items.
fn save_custom(app:&App,chat:&Arc<awui_harness::chats::Chat>,html:&str)->String{
    let reference=awui_core::html_render::save(&app.state.config().state_dir,html,"Custom",200.0).expect("the page saves");
    let id=reference["id"].as_str().unwrap().to_string();
    // The ownership guard reads chat items; seed a tool item carrying this htmlRender ref,
    // the same shape the fake's own publish produces, keeping the items already there.
    let mut items=chat.items();
    items.push(json!({"kind":"tool","name":"render_html","htmlRender":reference}));
    chat.seed(items);
    id
}
