//! A guarded page driver still proves token scope, schema and owning transcript.
//! No fake HTML control snapshot stands in for Chromium execution.
use std::sync::Arc;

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

struct App { root: std::path::PathBuf, router: Router, state: AppState, project: std::path::PathBuf }
impl Drop for App { fn drop(&mut self){let _=std::fs::remove_dir_all(&self.root);} }

async fn fixture() -> App {
    let root=std::env::temp_dir().join(format!("awui-render-guards-{}",rand::random::<u64>()));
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

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn action_and_preview_keep_their_contract_and_degrade_without_chromium(){
    let app=fixture().await;
    // Force the no-browser case: an explicit nonexistent Chromium is refused before any
    // spawn, so this test exercises TS's degrade path (503, never a hang) on every machine.
    unsafe { std::env::set_var("AWUI_BROWSER","/nonexistent/awui-no-browser") };
    let workspace=app.state.workspaces().open(app.project.to_str().unwrap()).await.unwrap();
    let adapter=app.state.adapter_for("fake").unwrap();
    let chat=app.state.chats().create(adapter.as_ref(),workspace);
    chat.send("htmlrender");
    let mut saved=None;
    for _ in 0..100 {
        if let Some(page)=chat.items().into_iter().find(|item|item["htmlRender"]["id"].is_string()) {saved=page.get("htmlRender").cloned();break}
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let saved=saved.expect("the fake fixture posts its saved page");let render_id=saved["id"].as_str().unwrap();
    let (status,answer)=call(&app,"POST","/api/render/action",json!({"action":"close","renderId":render_id}),None).await;
    assert_eq!(status,StatusCode::FORBIDDEN,"{answer}");assert_eq!(answer["code"],"bad_render_token");
    let (status,answer)=call(&app,"POST",&format!("/api/chats/{}/html-render/{render_id}/preview",chat.chat_id),json!({"appearance":"dark","theme":{}}),None).await;
    assert_eq!(status,StatusCode::SERVICE_UNAVAILABLE,"{answer}");assert_eq!(answer["code"],"browser_missing");
    let (status,answer)=call(&app,"POST",&format!("/api/chats/{}/html-render/{render_id}/preview",chat.chat_id),json!({"appearance":"dark","theme":{"--bg":"red;"}}),None).await;
    assert_eq!(status,StatusCode::BAD_REQUEST,"{answer}");assert_eq!(answer["code"],"invalid_request");
    let (status,answer)=call(&app,"POST",&format!("/api/chats/other/html-render/{render_id}/preview"),json!({"appearance":"dark","theme":{}}),None).await;
    assert_eq!(status,StatusCode::NOT_FOUND,"{answer}");
    unsafe { std::env::remove_var("AWUI_BROWSER") };
}
