//! Theme libraries, ACP icons and probe handshakes through the real router.
use std::path::PathBuf;
use std::sync::Arc;

use awui_core::config::{Env, load_config};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::user_config::read_user_config;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, AppState, build_app};
use awui_http::boards::Board;
use awui_http::invites::InviteStore;
use awui_http::terminal::Terminals;
use axum::Router;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self { let root=std::env::temp_dir().join(format!("awui-settings-surfaces-{}",rand::random::<u64>()));for dir in ["config","state","project","home"] {std::fs::create_dir_all(root.join(dir)).unwrap();}Self(root) }
}
impl Drop for Temporary { fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);} }
async fn fixture(temporary:&Temporary)->(Router,AppState){
    let agent=agent_script(temporary);
    std::fs::write(temporary.0.join("config/config.yml"),format!("harnesses:\n  order: [custom, fake]\n  disabled: [fake]\n  check_minutes: 30\n  acp:\n    - id: custom\n      name: Custom agent\n      command: {agent}\n      env:\n        PRIVATE_TOKEN: never-send-this\n  pi:\n    env:\n      OTHER_PRIVATE: never-print-this\n")).unwrap();
    let user_config=read_user_config(Some(&temporary.0.join("config"))).unwrap();
    let env=Env::from_pairs(&[
        ("HOME",temporary.0.join("home").to_str().unwrap()),("AWUI_CONFIG_DIR",temporary.0.join("config").to_str().unwrap()),
        ("AWUI_STATE_DIR",temporary.0.join("state").to_str().unwrap()),("WORKSPACE_ROOTS",temporary.0.join("project").to_str().unwrap()),("AWUI_HERDR","0"),
    ]);
    let config=load_config(&env,user_config.as_ref().map(|read|&read.config)).unwrap();
    let (workspaces,_)=Workspaces::create(&[temporary.0.join("project")],temporary.0.join("home")).await;
    let chats=Arc::new(Chats::new());chats.set_self();
    let adapters:Vec<Arc<dyn Adapter>>=vec![Arc::new(FakeAdapter::new(None,None))];
    let runner=||awui_core::github::Runner::new("gh","git");
    build_app(AppOptions{
        config:config.clone(),web:Default::default(),secret:vec![1;32],password:None,user_config,env,version:"test".into(),
        terminals:Arc::new(Terminals::new()),workspaces:Arc::new(workspaces),chats,harnesses:adapters.iter().map(|a|a.status()).collect(),adapters,
        github:runner(),orchestration:None,trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("pr-stacks.json"))),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{}),
    },InviteStore::open(None),Board::open(None),SavedPrompts::open(None))
}
fn agent_script(temporary:&Temporary)->String{
    let path=temporary.0.join("agent.sh");
    std::fs::write(&path,"#!/usr/bin/env python3\nimport sys,json\nfor line in sys.stdin:\n    try:q=json.loads(line)\n    except:continue\n    result={'protocolVersion':1,'agentInfo':{'title':'Probe agent','version':'2'},'agentCapabilities':{'loadSession':True,'promptCapabilities':{'image':True},'mcpCapabilities':{'http':True}},'authMethods':[{'id':'oauth','name':'OAuth'}]} if q.get('method')=='initialize' else {'sessionId':'empty'} if q.get('method')=='session/new' else {}\n    print(json.dumps({'jsonrpc':'2.0','id':q.get('id'),'result':result}),flush=True)\n").unwrap();
    #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;let mut permissions=std::fs::metadata(&path).unwrap().permissions();permissions.set_mode(0o700);std::fs::set_permissions(path.clone(),permissions).unwrap();}
    path.to_str().unwrap().to_string()
}
fn local(request: Request<axum::body::Body>) -> Request<axum::body::Body> {
    let mut request=request;request.extensions_mut().insert(axum::extract::ConnectInfo::<std::net::SocketAddr>("127.0.0.1:4567".parse().unwrap()));request
}
fn response_json(response:axum::response::Response)->impl std::future::Future<Output=(StatusCode,Value,HeaderMap)>{
    async move {let status=response.status();let headers=response.headers().clone();let bytes=response.into_body().collect().await.unwrap().to_bytes();(status,serde_json::from_slice(&bytes).unwrap_or_else(|_|json!({"raw":String::from_utf8_lossy(&bytes)})),headers)}
}
async fn call(app:&Router,method:&str,path:&str,body:Value)->(StatusCode,Value,HeaderMap){
    response_json(app.clone().oneshot(local(Request::builder().method(method).uri(path).header("host","127.0.0.1").header("content-length",body.to_string().len()).header("content-type","application/json").body(axum::body::Body::from(body.to_string())).unwrap())).await.unwrap()).await
}
fn theme(name:&str)->Value{json!({"name":name,"variant":"dark","palette":(0..16).map(|n|(format!("base0{n:X}"),Value::String(format!("#{:06x}",n*1193)))).collect::<serde_json::Map<_,_>>(),"fonts":{"sans":"Noto Sans"}})}
fn icon()->Vec<u8>{
    // CRC is intentionally not part of the contract: the reference itself checks signature, IHDR and dimensions.
    let mut bytes=vec![0x89,b'P',b'N',b'G',b'\r',b'\n',0x1a,b'\n'];bytes.extend_from_slice(&13u32.to_be_bytes());bytes.extend_from_slice(b"IHDR");bytes.extend_from_slice(&64u32.to_be_bytes());bytes.extend_from_slice(&64u32.to_be_bytes());bytes.extend_from_slice(&[8,6,0,0,0]);bytes.extend_from_slice(&0u32.to_be_bytes());bytes
}
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn theme_files_are_normalized_exported_editable_and_undoable(){
    let temporary=Temporary::new();let (app,state)=fixture(&temporary).await;
    let (status,created,_)=call(&app,"POST","/api/themes",theme("My Workbench")).await;
    assert_eq!(status,StatusCode::CREATED,"{created}");assert_eq!(created["id"],"my-workbench");assert_eq!(created["palette"]["base00"],"#000000");
    let file=temporary.0.join("config/themes/my-workbench.yml");let text=std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("name: \"My Workbench\"\n"));assert!(text.contains("fonts:\n  sans: \"Noto Sans\"\n"));
    #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode()&0o777,0o600)}
    let (status,listed,_)=call(&app,"GET","/api/themes",json!({})).await;assert_eq!(status,StatusCode::OK);assert!(listed["themes"].as_array().unwrap().iter().any(|theme|theme["id"]=="my-workbench"));
    let (status,exported,headers)=call(&app,"GET","/api/themes/my-workbench/file",json!({})).await;assert_eq!(status,StatusCode::OK,"{exported}");assert_eq!(headers["content-type"],"text/yaml; charset=utf-8");assert_eq!(headers["content-disposition"],"attachment; filename=\"my-workbench.yml\"");
    let (status,updated,_)=call(&app,"PUT","/api/themes/my-workbench",theme("My Changed Theme")).await;assert_eq!(status,StatusCode::OK,"{updated}");assert_eq!(updated["id"],"my-workbench");
    let (status,bad,_)=call(&app,"PUT","/api/themes/my-workbench",json!({"name":"Missing","variant":"dark","palette":{}})).await;assert_eq!(status,StatusCode::BAD_REQUEST,"{bad}");
    let (status,removed,_)=call(&app,"DELETE","/api/themes/my-workbench",json!({})).await;assert_eq!(status,StatusCode::OK,"{removed}");assert!(removed["yaml"].as_str().unwrap().contains("palette:"));assert!(!file.exists());
    let (status,restored,_)=call(&app,"POST","/api/themes",json!({"yaml":removed["yaml"],"id":"my-workbench"})).await;assert_eq!(status,StatusCode::CREATED,"{restored}");
    let (status,duplicate,_)=call(&app,"POST","/api/themes",json!({"yaml":removed["yaml"],"id":"my-workbench"})).await;assert_eq!(status,StatusCode::CONFLICT,"{duplicate}");
    let (status,refused,_)=call(&app,"GET","/api/themes/..%2Fconfig.yml/file",json!({})).await;assert_eq!(status,StatusCode::NOT_FOUND,"{refused}");
    drop(state);
}
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn an_acp_mark_is_private_raster_only_and_never_leaks_environment(){
    let temporary=Temporary::new();let (app,state)=fixture(&temporary).await;
    let png=icon();let response=app.clone().oneshot(local(Request::builder().method("PUT").uri("/api/settings/harness-marks/custom").header("host","127.0.0.1").header("content-length",png.len()).header("content-type","image/png").body(axum::body::Body::from(png.clone())).unwrap())).await.unwrap();
    let (status,stored,_)=response_json(response).await;assert_eq!(status,StatusCode::OK,"{stored}");assert!(stored["icon"].as_str().unwrap().starts_with("/api/harness-marks/custom.png?v="));
    let response=app.clone().oneshot(local(Request::builder().method("GET").uri("/api/harness-marks/custom.png").header("host","127.0.0.1").body(axum::body::Body::empty()).unwrap())).await.unwrap();
    let (status,headers)=(response.status(),response.headers().clone());let loaded=response.into_body().collect().await.unwrap().to_bytes();assert_eq!(status,StatusCode::OK);assert_eq!(loaded.as_ref(),png);assert_eq!(headers["content-type"],"image/png");assert_eq!(headers["cache-control"],"private, max-age=3600");
    let (status,bootstrap,_)=call(&app,"GET","/api/bootstrap",json!({})).await;assert_eq!(status,StatusCode::OK,"{bootstrap}");assert_eq!(bootstrap["harnesses"][0]["id"],"custom");assert_eq!(bootstrap["harnesses"].as_array().unwrap().iter().find(|row|row["id"]=="fake").unwrap()["enabled"],false);assert!(bootstrap["harnesses"][0]["icon"].as_str().unwrap().contains("custom.png"));assert_eq!(bootstrap["startHarness"],"custom");
    let (status,settings,_)=call(&app,"GET","/api/settings",json!({})).await;assert_eq!(status,StatusCode::OK,"{settings}");assert_eq!(settings["values"]["acpAgents"][0]["envNames"],json!(["PRIVATE_TOKEN"]));assert_eq!(settings["values"]["harnessOrder"],json!(["custom","fake"]));assert_eq!(settings["values"]["harnessesOff"],json!(["fake"]));assert_eq!(settings["values"]["harnessCheckMinutes"],30);assert!(!settings.to_string().contains("never-send-this"));
    let png_path=temporary.0.join("state/harness-marks/custom.png");assert!(png_path.exists());
    #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;assert_eq!(std::fs::metadata(&png_path).unwrap().permissions().mode()&0o777,0o600)}
    let (status,removed,_)=call(&app,"DELETE","/api/settings/harness-marks/custom",json!({})).await;assert_eq!(status,StatusCode::OK,"{removed}");assert!(!png_path.exists());
    let (status,missing,_)=call(&app,"GET","/api/harness-marks/custom.png",json!({})).await;assert_eq!(status,StatusCode::NOT_FOUND,"{missing}");
    let (status,updated,_)=call(&app,"PUT","/api/settings",json!({"harnessOrder":["custom"],"harnessesOff":[]})).await;
    assert_eq!(status,StatusCode::OK,"{updated}");assert_eq!(updated["values"]["harnessOrder"],json!(["custom"]));assert_eq!(updated["values"]["harnessesOff"],json!([]));
    let (status,check,_)=call(&app,"PUT","/api/settings",json!({"harnessCheckMinutes":15})).await;assert_eq!(status,StatusCode::OK,"{check}");assert_eq!(check["values"]["harnessCheckMinutes"],15);
    let (status,zero,_)=call(&app,"PUT","/api/settings",json!({"harnessCheckMinutes":0})).await;assert_eq!(status,StatusCode::OK,"{zero}");assert_eq!(zero["values"]["harnessCheckMinutes"],0);
    let (status,replaced,_)=call(&app,"PUT","/api/settings",json!({"acpAgents":[{"id":"custom","name":"Custom agent","command":"agent.sh","args":["--probe"],"env":{"PRIVATE_TOKEN":""}}]})).await;
    assert_eq!(status,StatusCode::OK,"{replaced}");assert!(!replaced.to_string().contains("never-send-this"));
    let parsed=read_user_config(Some(&temporary.0.join("config"))).unwrap().unwrap().config;let agent=parsed.acp_agents.iter().find(|agent|agent.id=="custom").unwrap();assert_eq!(agent.command,"agent.sh");assert_eq!(agent.args,vec!["--probe"]);assert_eq!(agent.env[0].1,"never-send-this");
    let stored=std::fs::read_to_string(temporary.0.join("config/config.yml")).unwrap();assert!(stored.contains("order:\n    - custom"));assert!(!stored.contains("check_minutes:"));assert!(!stored.contains("disabled:"));
    let other=agent_script(&temporary);
    let patch=json!({"acpAgents":[{"id":"custom","name":"Custom agent","command":"agent.sh","args":["--probe"],"env":{"PRIVATE_TOKEN":""}},{"id":"another","name":"Another","command":other}]});
    let (status,added,_)=call(&app,"PUT","/api/settings",patch).await;assert_eq!(status,StatusCode::OK,"{added}");
    let (_status,harnesses,_)=call(&app,"GET","/api/harnesses",json!({})).await;
    assert_eq!(harnesses.as_array().unwrap().iter().map(|row|row["id"].as_str().unwrap()).collect::<Vec<_>>(),vec!["custom","fake","another"]);
    assert!(harnesses.as_array().unwrap().iter().find(|row|row["id"]=="another").unwrap()["available"].as_bool().unwrap());
    drop(state);
}
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn saving_a_changed_acp_command_waits_for_an_active_chat(){
    let temporary=Temporary::new();let (_app,state)=fixture(&temporary).await;
    let workspace=state.workspaces().open(temporary.0.join("project").to_str().unwrap()).await.unwrap();
    let chat=state.chats().create(state.adapter_for("custom").unwrap().as_ref(),workspace);
    let adapter=state.adapter_for("custom").unwrap();
    assert_eq!(adapter.acp_idle(),Some(false));
    let agents=state.user_config().unwrap().config.acp_agents.clone();
    let changed=agents.iter().map(|agent|awui_core::user_config::AcpAgentDef{command:"other-command".into(),..agent.clone()}).collect::<Vec<_>>();
    let pending=state.sync_acp_agents(&changed);
    assert_eq!(pending,vec!["custom"]);
    assert!(std::sync::Arc::ptr_eq(&adapter,&state.adapter_for("custom").unwrap()));
    assert!(!state.chats().list().is_empty());
    drop(adapter);
    chat.dispose("no live chats left");
    drop(chat);
    state.chats().remove(&state.chats().list().first().unwrap().chat_id);
    assert_eq!(state.adapter_for("custom").unwrap().acp_idle(),Some(true));
    let pending=state.sync_acp_agents(&changed);
    assert!(pending.is_empty());
    assert_eq!(state.adapter_for("custom").unwrap().display_name(),"Custom agent");
    assert_eq!(state.adapter_for("custom").unwrap().display_name(),"Custom agent");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn an_acp_test_finishes_the_real_empty_session_handshake(){
    let temporary=Temporary::new();let (app,state)=fixture(&temporary).await;
    let (status,answer,_)=call(&app,"POST","/api/settings/acp/test",json!({"id":"custom"})).await;
    assert_eq!(status,StatusCode::OK,"{answer}");assert_eq!(answer["agentName"],"Probe agent");assert_eq!(answer["replay"],true);assert_eq!(answer["ready"],true);assert_eq!(answer["signInMethods"][0]["name"],"OAuth");assert!(!answer.to_string().contains("never-send-this"));
    let (status,unknown,_)=call(&app,"POST","/api/settings/acp/test",json!({"id":"nothing"})).await;assert_eq!(status,StatusCode::NOT_FOUND);assert_eq!(unknown["code"],"unknown_acp_agent");
    drop(state);
}
/// A library pick names itself in /api/theme (`scheme`), a broken file is listed with its problem,
/// and a pick whose file is gone falls back with why (`tests/unit/theme-library.test.ts`).
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_served_scheme_names_its_file_and_a_gone_pick_falls_back(){
    let temporary=Temporary::new();let (app,state)=fixture(&temporary).await;
    let (status,created,_)=call(&app,"POST","/api/themes",theme("Fallback Ocean")).await;
    assert_eq!(status,StatusCode::CREATED,"{created}");assert_eq!(created["id"],"fallback-ocean");
    let (status,saved,_)=call(&app,"PUT","/api/settings",json!({"theme":"base16","themeScheme":"fallback-ocean"})).await;
    assert_eq!(status,StatusCode::OK,"{saved}");assert_eq!(saved["values"]["themeScheme"],"fallback-ocean");
    let (status,active,_)=call(&app,"GET","/api/theme",json!({})).await;
    assert_eq!(status,StatusCode::OK,"{active}");assert_eq!(active["source"],"file");assert_eq!(active["scheme"],"fallback-ocean");assert_eq!(active["name"],"Fallback Ocean");
    // The same scheme is a listed entry, and a broken file is listed with its problem, not dropped.
    let (status,listed,_)=call(&app,"GET","/api/themes",json!({})).await;assert_eq!(status,StatusCode::OK,"{listed}");
    assert!(listed["themes"].as_array().unwrap().iter().any(|theme|theme["id"]=="fallback-ocean"&&theme["readOnly"]==false));
    let broken=temporary.0.join("config/themes/broken.yml");
    std::fs::write(&broken,"palette:\n  base00: '000000'\n").unwrap();
    let (status,listed,_)=call(&app,"GET","/api/themes",json!({})).await;assert_eq!(status,StatusCode::OK,"{listed}");
    let broken=listed["themes"].as_array().unwrap().iter().find(|theme|theme["id"]=="broken").expect("the broken file is listed").clone();
    assert!(broken["problem"].as_str().unwrap().contains("missing base01"),"{broken}");
    // The pick's file removed under the server: the built-in look comes back with why.
    std::fs::remove_file(temporary.0.join("config/themes/fallback-ocean.yml")).unwrap();
    let (status,active,_)=call(&app,"GET","/api/theme",json!({})).await;
    assert_eq!(status,StatusCode::OK,"{active}");assert_eq!(active["source"],"none");assert!(active["problem"].as_str().unwrap().contains("\"fallback-ocean\" is not in the theme library"),"{active}");
    // The broken file can still be removed, and a refused themeScheme id is a schema refusal.
    let (status,removed,_)=call(&app,"DELETE","/api/themes/broken",json!({})).await;assert_eq!(status,StatusCode::OK,"{removed}");
    let (status,refused,_)=call(&app,"PUT","/api/settings",json!({"themeScheme":"../evil"})).await;assert_eq!(status,StatusCode::BAD_REQUEST,"{refused}");
    drop(state);
}
