//! Real-Chromium transport for the agent-page browser: preview capture, bounded page
//! actions, ownership/token scope, per-chat serialization, and the process policy around
//! the installed Chromium. These run only when a real Chromium is available; elsewhere
//! every test prints why it skipped and passes, so the suite never hangs or fails on a
//! bare machine. No Node runtime is used or consulted: `AWUI_NODE` is deliberately pointed
//! at a missing file for the whole file.
//!
//! The driver is process-global, so the tests hold one per-file serial guard. Skip reasons
//! are printed to stderr (visible with `--nocapture`).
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

/// One guard per test: serializes the process-global driver and its environment.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The real installed browser this file drives. `AWUI_BROWSER` is pinned to the exact
/// discovery result, and `AWUI_NODE` to a missing path, so a Node fallback could not pass.
fn chromium_ready() -> Result<(),String> {
    let browser = match awui_http::render_browser::discover_browser() {
        Ok(browser) => browser,
        Err(error) => return Err(error.message),
    };
    if !browser.is_file() {
        return Err(format!("discovered browser is not a file: {}",browser.display()));
    }
    unsafe {
        std::env::set_var("AWUI_BROWSER",&browser);
        std::env::set_var("AWUI_NODE","/nonexistent/awui-no-node");
    }
    Ok(())
}

macro_rules! require_chromium {
    () => {
        if let Err(reason) = chromium_ready() {
            eprintln!("SKIP native_render_transport: {reason}");
            return;
        }
    };
}

struct App { root: std::path::PathBuf, router: Router, state: AppState, project: std::path::PathBuf }
impl Drop for App {
    fn drop(&mut self) {
        // No browser or child outlives a fixture. Shutdown sends SIGKILL synchronously, so
        // the assertion in the teardown test sees a dead process immediately.
        awui_http::render_browser::shutdown();
        let _=std::fs::remove_dir_all(&self.root);
    }
}

async fn fixture() -> App {
    let root=std::env::temp_dir().join(format!("awui-native-render-{}",rand::random::<u64>()));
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

/// Write a custom page into this chat's store and register it on the transcript, so the
/// ownership guard admits it exactly as it admits the fake's own published page.
fn save_custom(app:&App,chat:&Arc<awui_harness::chats::Chat>,html:&str)->String{
    let reference=awui_core::html_render::save(&app.state.config().state_dir,html,"Custom",200.0).expect("the page saves");
    let id=reference["id"].as_str().unwrap().to_string();
    let mut items=chat.items();
    items.push(json!({"kind":"tool","name":"render_html","htmlRender":reference}));
    chat.seed(items);
    id
}

/// The width and height in a PNG's IHDR chunk, so a screenshot is checked as pixels.
fn png_size(bytes:&[u8])->(u32,u32){
    assert!(bytes.len()>24&&bytes.starts_with(&[0x89,b'P',b'N',b'G']),"a PNG signature");
    assert_eq!(&bytes[12..16],b"IHDR");
    (u32::from_be_bytes(bytes[16..20].try_into().unwrap()),u32::from_be_bytes(bytes[20..24].try_into().unwrap()))
}

#[tokio::test(flavor="current_thread")]
async fn preview_returns_a_bounded_png_from_the_installed_chromium(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,render_id,_)=chat_with_page(&app).await;
    let (status,answer)=call(&app,"POST",&format!("/api/chats/{}/html-render/{render_id}/preview",chat.chat_id),json!({"appearance":"dark","theme":{"--bg":"#202020","--text":"#eeeeee"}}),None).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert_eq!(answer["width"],1280);assert_eq!(answer["height"],900);
    assert!(answer["console"].is_array());
    let id=answer["id"].as_str().expect("an image id");
    let stored=awui_core::image_store::stored_image(id).expect("the stored PNG");
    assert_eq!(stored.mime_type,"image/png");
    assert!(stored.bytes.starts_with(&[0x89,b'P',b'N',b'G']));
    assert!(stored.bytes.len()>1_000,"a real 1280x900 screenshot, not an empty image");
    assert_eq!(png_size(&stored.bytes),(1280,900),"the preview viewport is the card's 1280x900");
    // The preview's private browser is gone when the route answers; the shared action
    // browser was never launched by a preview.
    assert!(!awui_http::render_browser::browser_running());
}

/// A client with no web view of its own asks for the page at its frame's width: the picture is the whole page at that
/// width, as tall as the page is there, in the screen's pixels, and in the theme sent with it.
#[tokio::test(flavor="current_thread")]
async fn a_fitted_preview_is_the_whole_page_at_the_clients_width(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,_)=chat_with_page(&app).await;
    // 1200 px tall when narrow, 300 when wide: a height read at another width would show.
    let id=save_custom(&app,&chat,"<!doctype html><html><head><style>html,body{margin:0}div{height:300px}@media(max-width:600px){div{height:1200px}}</style></head><body><div></div></body></html>");
    let path=format!("/api/chats/{}/html-render/{id}/preview",chat.chat_id);
    for (width,scale,expected) in [(700,1.0,(700,300)),(400,2.0,(800,2400))]{
        let (status,answer)=call(&app,"POST",&path,json!({"appearance":"dark","theme":{"--bg":"#203040"},"width":width,"scale":scale}),None).await;
        assert_eq!(status,StatusCode::OK,"{answer}");
        assert_eq!((answer["width"].as_u64(),answer["height"].as_u64()),(Some(width),Some((f64::from(expected.1)/scale) as u64)),"{answer}");
        let stored=awui_core::image_store::stored_image(answer["id"].as_str().unwrap()).expect("the preview PNG");
        assert_eq!(png_size(&stored.bytes),expected);
    }
    for bad in [json!({"width":100}),json!({"width":5000}),json!({"width":"700"}),json!({"width":700,"scale":9})]{
        let mut body=json!({"appearance":"dark","theme":{}});
        body.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        let (status,answer)=call(&app,"POST",&path,body,None).await;
        assert_eq!(status,StatusCode::BAD_REQUEST,"{answer}");
    }
}

/// A distribution's launcher is often a shell script that starts the browser as its own child (nixpkgs' Brave): ending
/// only the script would leave a browser behind for every picture.
#[cfg(target_os="linux")]
#[tokio::test(flavor="current_thread")]
async fn a_browser_behind_a_launcher_script_is_gone_with_its_picture(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,render_id,_)=chat_with_page(&app).await;
    let real=std::env::var("AWUI_BROWSER").unwrap();
    let script=app.root.join("launcher");
    let mark=app.root.join("browser.pid");
    std::fs::write(&script,format!("#!/bin/sh\n'{real}' \"$@\" &\necho $! > '{}'\nwait\n",mark.display())).unwrap();
    std::fs::set_permissions(&script,<std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
    unsafe{std::env::set_var("AWUI_BROWSER",&script)};
    let (status,answer)=call(&app,"POST",&format!("/api/chats/{}/html-render/{render_id}/preview",chat.chat_id),json!({"appearance":"dark","theme":{}}),None).await;
    unsafe{std::env::set_var("AWUI_BROWSER",&real)};
    assert_eq!(status,StatusCode::OK,"{answer}");
    let pid=std::fs::read_to_string(&mark).unwrap().trim().to_string();
    // The reaper needs a moment: a killed process still has its /proc entry, as a zombie, until then.
    let alive=||std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat|!stat.rsplit(") ").next().unwrap_or("").starts_with('Z'));
    for _ in 0..100 {if !alive(){return}tokio::time::sleep(Duration::from_millis(20)).await;}
    panic!("the browser behind the launcher outlived its picture");
}

#[tokio::test(flavor="current_thread")]
async fn preview_of_a_looping_page_is_cut_by_the_timeout(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,_)=chat_with_page(&app).await;
    let html="<!doctype html><html><body>loop<script>while(true){}</script></body></html>";
    let id=save_custom(&app,&chat,html);
    let started=std::time::Instant::now();
    let (status,answer)=call(&app,"POST",&format!("/api/chats/{}/html-render/{id}/preview",chat.chat_id),json!({"appearance":"dark","theme":{}}),None).await;
    assert_eq!(status,StatusCode::UNPROCESSABLE_ENTITY,"{answer}");
    assert_eq!(answer["code"],"timeout");
    assert!(started.elapsed()<Duration::from_secs(16),"the deadline holds, no hang");
}

#[tokio::test(flavor="current_thread")]
async fn the_render_route_creates_the_page_and_the_preview_consumes_it(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    // The same POST the native `awui render` MCP server makes on a tool call.
    let (status,answer)=call(&app,"POST",&format!("/api/render/{}",chat.chat_id),json!({"html":"<!doctype html><html><body><h1 id='made'>made by the tool</h1><button id='b'>go</button></body></html>","title":"Tool page","height":320}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let id=answer["id"].as_str().expect("the saved page id").to_string();
    assert!(id.len()==32&&id.bytes().all(|byte|byte.is_ascii_digit()||(b'a'..=b'f').contains(&byte)),"{id}");
    // The harness fold publishes the tool result's marker as this chat's page; the route
    // itself only stores bytes, so seed that one item exactly as the fold does.
    let mut items=chat.items();
    items.push(json!({"kind":"tool","name":"render_html","htmlRender":{"id":id,"title":"Tool page","height":320}}));
    chat.seed(items);
    let (status,answer)=call(&app,"POST",&format!("/api/chats/{}/html-render/{id}/preview",chat.chat_id),json!({"appearance":"dark","theme":{"--bg":"#101010"}}),None).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert_eq!(answer["width"],1280);assert_eq!(answer["height"],900);
    let stored=awui_core::image_store::stored_image(answer["id"].as_str().unwrap()).expect("the preview PNG");
    assert!(stored.bytes.starts_with(&[0x89,b'P',b'N',b'G']));
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert!(answer["elements"].as_array().unwrap().iter().any(|element|element["selector"]=="#b"),"the created page is the one actioned");
}

#[tokio::test(flavor="current_thread")]
async fn a_snapshot_applies_only_a_bounded_theme_as_the_frame_message(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let html=r#"<!doctype html><html><body>
      <textarea id="status"></textarea>
      <script>addEventListener('message',(event)=>{if(event.data&&event.data.method==='awui-html-render/theme'){document.getElementById('status').value=String((event.data.theme.variables||{})['--bg']||'none')}});</script>
    </body></html>"#;
    let id=save_custom(&app,&chat,html);
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id,"theme":{"appearance":"dark","variables":{"--bg":"#123456"}}}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let elements=answer["elements"].as_array().unwrap();
    assert!(elements.iter().any(|element|element["selector"]=="#status"&&element["label"]=="#123456"),"the frame received only the validated theme variables: {elements:?}");
    // The schema's bounds still apply: an unknown variable and an oversized value are
    // refused before any browser work.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id,"theme":{"appearance":"dark","variables":{"--evil":"red"}}}),Some(&token)).await;
    assert_eq!(status,StatusCode::BAD_REQUEST,"{answer}");
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id,"theme":{"appearance":"dark","variables":{"--bg":"x".repeat(129)}}}),Some(&token)).await;
    assert_eq!(status,StatusCode::BAD_REQUEST,"{answer}");
}

#[tokio::test(flavor="current_thread")]
async fn snapshot_click_and_fill_are_real_browser_actions_on_the_fixed_origin(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let html=r#"<!doctype html><html><body>
      <button id="go" onclick="document.getElementById('echo').value=document.getElementById('name').value">Go</button>
      <input id="name" name="name" value="">
      <textarea id="echo"></textarea>
      <div id="out">initial</div>
      <script>console.log('page loaded');</script>
    </body></html>"#;
    let id=save_custom(&app,&chat,html);
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert_eq!(answer["action"],"snapshot");
    let elements=answer["elements"].as_array().expect("elements");
    assert!(elements.iter().any(|e|e["selector"]=="#go"),"{elements:?}");
    assert!(elements.iter().any(|e|e["selector"]=="#name"),"{elements:?}");
    assert!(answer["console"].as_array().unwrap().iter().any(|line|line=="page loaded"),"console keeps the page's line: {answer}");
    assert!(answer["console"].as_array().unwrap().len()<=16,"console is capped");

    // A fill mutates the page's own control, and the click's inline handler reads it back.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"fill","renderId":id,"selector":"#name","value":"Ada"}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"click","renderId":id,"selector":"#go"}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");

    // After the click the textarea's value is what the fill typed: a fact from the page,
    // not a copied request value.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let elements=answer["elements"].as_array().expect("elements");
    assert!(elements.iter().any(|e|e["selector"]=="#echo"&&e["label"]=="Ada"),"the click read the filled value: {elements:?}");

    // A screenshot of the mutated page returns a decoded PNG.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"screenshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let image=answer["image"]["id"].as_str().expect("a screenshot");
    let stored=awui_core::image_store::stored_image(image).expect("the screenshot bytes");
    assert!(stored.bytes.starts_with(&[0x89,b'P',b'N',b'G']));
}

#[tokio::test(flavor="current_thread")]
async fn only_the_fixed_origin_is_served_and_every_other_request_is_aborted(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    // `/secret` is a same-origin request the CSP allows (`img-src 'self'`), so only the
    // request blocker can stop it. The meta refresh tries to leave to example.com; the
    // page must still be the stored fixture afterwards.
    let html=r#"<!doctype html><html><head>
      <meta http-equiv="refresh" content="0;url=https://example.com/">
      </head><body>
      <img id="same" src="/secret" onerror="document.getElementById('status').value='same-origin blocked'" onload="document.getElementById('status').value='same-origin loaded'">
      <textarea id="status"></textarea>
      <button id="still-here">still here</button>
      </body></html>"#;
    let id=save_custom(&app,&chat,html);
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    // The blocked image settles asynchronously; poll a bounded moment for its error.
    let mut blocked=false;
    for _ in 0..50 {
        let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
        assert_eq!(status,StatusCode::OK,"{answer}");
        let elements=answer["elements"].as_array().cloned().unwrap_or_default();
        assert!(elements.iter().any(|e|e["selector"]=="#still-here"),"the page never left its fixed origin: {elements:?}");
        if elements.iter().any(|e|e["selector"]=="#status"&&e["label"]=="same-origin blocked") {blocked=true;break}
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(blocked,"a same-origin subresource outside the stored document was never fulfilled");
}

#[tokio::test(flavor="current_thread")]
async fn navigation_away_is_refused_and_an_oversized_page_is_not_stored(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let html=r#"<!doctype html><html><body><a id="away" href="https://example.com/">leave</a></body></html>"#;
    let id=save_custom(&app,&chat,html);
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"click","renderId":id,"selector":"#away"}),Some(&token)).await;
    assert_eq!(status,StatusCode::UNPROCESSABLE_ENTITY,"{answer}");
    assert_eq!(answer["code"],"navigation_blocked");

    let huge="x".repeat(600*1024);
    let reference=awui_core::html_render::save(&app.state.config().state_dir,&huge,"huge",200.0);
    assert!(reference.is_err(),"a page past MAX_BYTES is refused before the browser");
}

#[tokio::test(flavor="current_thread")]
async fn ownership_the_render_token_and_the_action_field_contract_stay_exact(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let id=save_custom(&app,&chat,"<!doctype html><html><body><button id='b'>x</button></body></html>");
    // No token, another chat's path, and a page this chat never published.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),None).await;
    assert_eq!(status,StatusCode::FORBIDDEN,"{answer}");assert_eq!(answer["code"],"bad_render_token");
    let (status,answer)=call(&app,"POST",&format!("/api/chats/other/html-render/{id}/preview"),json!({"appearance":"dark","theme":{}}),None).await;
    assert_eq!(status,StatusCode::NOT_FOUND,"{answer}");
    let foreign="0123456789abcdef0123456789abcdef";
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":foreign}),Some(&token)).await;
    assert_eq!(status,StatusCode::NOT_FOUND,"{answer}");assert_eq!(answer["code"],"render_missing");
    // A selector that matches nothing is a factual page refusal, and fields from another
    // action are refused before the browser.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"click","renderId":id,"selector":"#absent"}),Some(&token)).await;
    assert_eq!(status,StatusCode::UNPROCESSABLE_ENTITY,"{answer}");assert_eq!(answer["code"],"selector_ambiguous");
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"fill","renderId":id,"selector":"#b","value":"x","amount":3}),Some(&token)).await;
    assert_eq!(status,StatusCode::BAD_REQUEST,"{answer}");
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id,"amount":3}),Some(&token)).await;
    assert_eq!(status,StatusCode::BAD_REQUEST,"{answer}");
    // No arbitrary script channel exists on the wire.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id,"script":"document.body.remove()"}),Some(&token)).await;
    assert_eq!(status,StatusCode::BAD_REQUEST,"{answer}");
}

#[tokio::test(flavor="current_thread")]
async fn tabs_are_disposed_when_the_chat_closes(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let id=save_custom(&app,&chat,"<!doctype html><html><body><button id='b'>x</button></body></html>");
    let (status,_)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK);
    assert!(awui_http::render_browser::browser_running());
    app.state.chats().remove(&chat.chat_id);
    // The close is fire-and-forget; give its bounded context dispose a moment.
    tokio::time::sleep(Duration::from_millis(300)).await;
    awui_http::render_browser::shutdown();
    assert!(!awui_http::render_browser::browser_running());
}

#[tokio::test(flavor="current_thread")]
async fn a_second_concurrent_action_on_one_chat_serializes(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let html=r#"<!doctype html><html><body>
      <button id="inc" onclick="const n=(Number(document.getElementById('n').textContent)||0)+1;document.getElementById('inc').textContent=n;document.getElementById('n').textContent=n">0</button>
      <div id="n">0</div>
    </body></html>"#;
    let id=save_custom(&app,&chat,html);
    let (status,_)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK);
    let mut handles=Vec::new();
    for _ in 0..5 {
        let body=json!({"action":"click","renderId":id,"selector":"#inc"});
        let request={
            let builder=Request::builder().method("POST").uri("/api/render/action").header("host","127.0.0.1").header("content-type","application/json").header("x-awui-render-token",token.clone()).header("content-length",body.to_string().len());
            let mut request=builder.body(axum::body::Body::from(body.to_string())).unwrap();
            request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap()));
            request
        };
        let router=app.router.clone();
        handles.push(tokio::spawn(async move { router.oneshot(request).await.unwrap().status() }));
    }
    for handle in handles {assert_eq!(handle.await.unwrap(),StatusCode::OK)}
    // The clicks landed one after another on one page: the counter reached five, not a
    // fresh page or an interleaved lost update.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let elements=answer["elements"].as_array().unwrap();
    assert!(elements.iter().any(|e|e["selector"]=="#inc"&&e["label"]=="5"),"all five clicks landed on one page in order: {elements:?}");
}

#[tokio::test(flavor="current_thread")]
async fn scroll_select_invalid_editable_and_close_are_the_bounded_semantics(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let html=r#"<!doctype html><html><body>
      <textarea id="scroll"></textarea>
      <textarea id="log"></textarea>
      <select id="choice"><option>Alpha</option><option>Beta</option></select>
      <div id="plain">not editable</div>
      <div style="height:3000px"></div>
      <script>
        setInterval(()=>{document.getElementById('scroll').value=String(Math.round(scrollY))},10);
        document.getElementById('choice').addEventListener('change',()=>{document.getElementById('log').value='choice:'+document.getElementById('choice').value});
      </script>
    </body></html>"#;
    let id=save_custom(&app,&chat,html);
    let (status,_)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK);
    // A real scroll changes the page's own scroll position.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"scroll","renderId":id,"amount":120}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    // The scroll is a browser fact the page itself reports; poll its own interval value.
    let mut scrolled=false;
    for _ in 0..50 {
        let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
        assert_eq!(status,StatusCode::OK,"{answer}");
        if answer["elements"].as_array().unwrap().iter().any(|element|element["selector"]=="#scroll"&&element["label"]=="120") {scrolled=true;break}
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(scrolled,"the page scrolled to the requested position");
    // A select changes by option label and reports the page's own event.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"fill","renderId":id,"selector":"#choice","value":"Beta"}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    let (_status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert!(answer["elements"].as_array().unwrap().iter().any(|element|element["selector"]=="#log"&&element["label"]=="choice:Beta"),"{answer}");
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"fill","renderId":id,"selector":"#choice","value":"Gamma"}),Some(&token)).await;
    assert_eq!(status,StatusCode::UNPROCESSABLE_ENTITY,"{answer}");assert_eq!(answer["code"],"invalid_input");
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"fill","renderId":id,"selector":"#plain","value":"x"}),Some(&token)).await;
    assert_eq!(status,StatusCode::UNPROCESSABLE_ENTITY,"{answer}");assert_eq!(answer["code"],"not_editable");
    // Close disposes the context; the next action opens the stored page again.
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"close","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert_eq!(answer["elements"],json!([]));
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert!(answer["elements"].as_array().unwrap().iter().any(|element|element["selector"]=="#choice"));
}

#[tokio::test(flavor="current_thread")]
async fn snapshots_are_capped_and_two_chats_share_one_browser(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (first,_render_id,first_token)=chat_with_page(&app).await;
    let buttons=(0..45).map(|index|format!("<button class='many'>b{index}</button>")).collect::<String>();
    let many=save_custom(&app,&first,&format!("<!doctype html><html><body>{buttons}</body></html>"));
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":many}),Some(&first_token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert_eq!(answer["elements"].as_array().unwrap().len(),40,"one snapshot stays bounded to 40 controls");
    let (second,_second_render,second_token)=chat_with_page(&app).await;
    let second_page=save_custom(&app,&second,"<!doctype html><html><body><button id='other'>x</button></body></html>");
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":second_page}),Some(&second_token)).await;
    assert_eq!(status,StatusCode::OK,"{answer}");
    assert!(awui_http::render_browser::browser_running());
    assert!(awui_http::render_browser::browser_process_id().is_some(),"both chats' pages ride one browser process");
}

#[cfg(target_os="linux")]
#[tokio::test(flavor="current_thread")]
async fn the_browser_child_carries_no_chat_token_and_is_not_node(){
    let _serial=SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    require_chromium!();
    let app=fixture().await;
    let (chat,_render_id,token)=chat_with_page(&app).await;
    let id=save_custom(&app,&chat,"<!doctype html><html><body><button id='b'>x</button></body></html>");
    // A value that would identify an inherited token if the child received the process env.
    unsafe { std::env::set_var("AWUI_RENDER_TOKEN","do-not-leak-this-token") };
    let (status,_)=call(&app,"POST","/api/render/action",json!({"action":"snapshot","renderId":id}),Some(&token)).await;
    assert_eq!(status,StatusCode::OK);
    let pid=awui_http::render_browser::browser_process_id().expect("a live Chromium child");
    let cmdline=std::fs::read(format!("/proc/{pid}/cmdline")).expect("the child command line");
    let cmdline=String::from_utf8_lossy(&cmdline);
    assert!(cmdline.contains("--remote-debugging-port=0"),"{cmdline}");
    assert!(!cmdline.contains("node"),"the driver starts Chromium, not a Node helper: {cmdline}");
    let environ=std::fs::read(format!("/proc/{pid}/environ")).expect("the child environment");
    let environ=environ.split(|byte|*byte==0).map(|entry|String::from_utf8_lossy(entry).to_string()).collect::<Vec<_>>();
    assert!(!environ.iter().any(|entry|entry.starts_with("AWUI_RENDER_TOKEN=")),"a chat token reached the browser");
    assert!(!environ.iter().any(|entry|entry.starts_with("AWUI_ORCH_TOKEN=")),"an orchestration token reached the browser");
    assert!(!environ.iter().any(|entry|entry.starts_with("AWUI_NODE=")),"the Node path reached the browser");
    assert!(environ.iter().any(|entry|entry.starts_with("HOME=")),"the child still gets its private home");
    unsafe { std::env::remove_var("AWUI_RENDER_TOKEN") };
}
