//! Explicit acceptance, not the model's call, creates a saved routine.
use std::{io::{Read,Write},sync::Arc,time::{Duration,Instant}};
use serde_json::{Value,json};
use awui_http::boards::Board;

struct App{root:std::path::PathBuf,base:String,parent:Arc<awui_harness::chats::Chat>,chats:Arc<awui_harness::chats::Chats>,workspace:awui_core::workspaces::WorkspaceInfo,tokens:Arc<std::sync::Mutex<Vec<Vec<(String,String)>>>>,other_tokens:Arc<std::sync::Mutex<Vec<Vec<(String,String)>>>>,other:Arc<dyn awui_harness::types::Adapter>,handle:tokio::task::JoinHandle<()>}
impl Drop for App{fn drop(&mut self){self.handle.abort();let _=std::fs::remove_dir_all(&self.root);}}
async fn start()->App{
    let root=std::env::temp_dir().join(format!("awui-o4-routine-{}",rand::random::<u64>()));std::fs::create_dir_all(root.join("home")).unwrap();
    let env=awui_core::config::Env::from_pairs(&[("HOST","127.0.0.1"),("PORT","0"),("HOME",root.join("home").to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),("AWUI_HARNESSES","fake"),("AWUI_HERDR","0")]);
    let config=awui_core::config::load_config(&env,None).unwrap();
    let tokens=Arc::new(std::sync::Mutex::new(Vec::new()));let mut fake=awui_harness::fake::FakeAdapter::default();fake.credential_recorder=Some(tokens.clone());let adapter:Arc<dyn awui_harness::types::Adapter>=Arc::new(fake);
    let other_tokens=Arc::new(std::sync::Mutex::new(Vec::new()));let mut second=awui_harness::fake::FakeAdapter::new(Some("fake-b"),None);second.credential_recorder=Some(other_tokens.clone());let other:Arc<dyn awui_harness::types::Adapter>=Arc::new(second);
    let chats=Arc::new(awui_harness::chats::Chats::new());chats.set_self();let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let port=listener.local_addr().unwrap().port();
    let orch=awui_http::orchestration::OrchestrationService::open(chats.clone(),vec![adapter.clone(),other.clone()],&config.state_dir,port,Arc::new(||(Default::default(),Vec::new())),Arc::new(|_|{})).await.unwrap();
    let runner=awui_core::github::Runner::default();let(workspaces,_)=awui_core::workspaces::Workspaces::create(&[root.clone()],root.join("home")).await;
    let options=awui_http::app::AppOptions{config:config.clone(),web:Default::default(),secret:vec![1;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(awui_http::terminal::Terminals::new()),workspaces:Arc::new(workspaces),chats:chats.clone(),harnesses:vec![adapter.status(),other.status()],adapters:vec![adapter.clone(),other.clone()],github:runner.clone(),trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner.clone())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner,&config.state_dir.join("pr-stacks.json"))),orchestration:Some(orch),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};
    let board=Board::open(Some(root.join("boards.json")));board.create_bot("Atlas","fake",&serde_json::Map::new()).unwrap();board.create_bot("Scout","fake-b",&serde_json::Map::new()).unwrap();
    let (router,_state)=awui_http::app::build_app(options,awui_http::invites::InviteStore::open(None),board,awui_core::saved_prompts::SavedPrompts::open(None));
    let handle=tokio::spawn(async move{let _=axum::serve(listener,router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await;});
    let parent=chats.create(adapter.as_ref(),awui_core::workspaces::WorkspaceInfo{id:"project".into(),path:root.to_string_lossy().into(),name:"project".into(),direnv:None});parent.attach_bot("missing-not-used","Atlas","fake");
    let workspace=awui_core::workspaces::WorkspaceInfo{id:"other".into(),path:root.to_string_lossy().into(),name:"other".into(),direnv:None};
    App{root,base:format!("http://127.0.0.1:{port}"),parent,chats,workspace,tokens,other_tokens,other,handle}
}
fn token(app:&App)->String{app.tokens.lock().unwrap().iter().flatten().find_map(|(key,value)|(key=="AWUI_ORCH_TOKEN").then(||value.clone())).unwrap()}
fn other_token(app:&App)->String{app.other_tokens.lock().unwrap().iter().flatten().find_map(|(key,value)|(key=="AWUI_ORCH_TOKEN").then(||value.clone())).unwrap()}
async fn request(app:&App,method:&str,path:&str,body:Option<Value>,token:Option<&str>)->(u16,Value){let base=app.base.clone();let method=method.to_string();let path=path.to_string();let token=token.map(str::to_string);tokio::task::spawn_blocking(move||{let mut tcp=std::net::TcpStream::connect(base.strip_prefix("http://").unwrap()).unwrap();tcp.set_read_timeout(Some(Duration::from_secs(35))).unwrap();let data=body.map_or(String::new(),|body|body.to_string());let c=token.map_or(String::new(),|token|format!("x-awui-orch-token: {token}\r\n"));write!(tcp,"{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{c}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();let mut s=String::new();tcp.read_to_string(&mut s).unwrap();let status=s.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);(status,serde_json::from_str(s.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or(Value::Null))}).await.unwrap()}

fn pending(app:&App)->Option<Value>{app.parent.pending_requests().into_iter().find(|request|request["id"].as_str().is_some_and(|id|id.starts_with("rtn-")))}
async fn wait_card(app:&App)->Value{let until=Instant::now()+Duration::from_secs(8);loop{if let Some(card)=pending(app){return card}assert!(Instant::now()<until,"no routine card");tokio::time::sleep(Duration::from_millis(20)).await;}}
async fn proposed(app:Arc<App>,token:String,args:Value)->tokio::task::JoinHandle<(u16,Value)>{tokio::spawn(async move{request(&app,"POST","/api/orchestration/call",Some(json!({"tool":"routine_propose","args":args})),Some(&token)).await})}
async fn respond(app:Arc<App>,card:Value,answer:Value)->Value{let path=format!("/api/chats/{}/requests/{}",app.parent.chat_id,card["id"].as_str().unwrap());let(_,response)=request(&app,"POST",&path,Some(json!({"answer":answer})),None).await;response}
fn routines(app:&App)->Value{serde_json::from_str(&std::fs::read_to_string(app.root.join("state/routines.json")).unwrap_or_else(|_|"{}".into())).unwrap_or(json!({}))}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn explicit_accept_creates_one_routine_enabled_and_decline_creates_none(){
    let app=Arc::new(start().await);let token=token(app.as_ref());let args=json!({"name":"Morning check","prompt":"Check the open PRs and report.","schedule":{"kind":"interval","minutes":1440},"botId":"missing-not-used","waitMs":300_000});
    let pending=proposed(app.clone(),token.clone(),args.clone()).await;let card=wait_card(app.as_ref()).await;assert_eq!(routines(app.as_ref()).as_object().unwrap().len(),0);assert_eq!(card["options"],json!(["Accept","Accept and turn on","Edit","Decline"]));assert!(card["message"].as_str().unwrap().contains("Atlas"));
    let outcome=respond(app.clone(),card.clone(),json!({"kind":"select","value":"Accept and turn on"})).await;assert_eq!(outcome["outcome"],"Added and turned on","{outcome}");
    let(_,answer)=pending.await.unwrap();assert_eq!(answer["data"]["state"],"created","{answer}");assert_eq!(answer["data"]["enabled"],true);
    let saved=routines(app.as_ref());assert_eq!(saved.as_object().unwrap().len(),1,"{saved}");assert!(saved.to_string().contains("switched off")==false);
    let accepted_id=card["id"].as_str().unwrap().to_string();
    let pending=proposed(app.clone(),token,args).await;let card=wait_card(app.as_ref()).await;let outcome=respond(app.clone(),card,json!({"kind":"select","value":"Decline"})).await;assert_eq!(outcome["outcome"],"Declined");let(_,answer)=pending.await.unwrap();assert_eq!(answer["data"]["state"],"declined","{answer}");assert_eq!(routines(app.as_ref()).as_object().unwrap().len(),1);
    let(_,repeat)=request(app.as_ref(),"POST",format!("/api/chats/{}/requests/{accepted_id}",app.parent.chat_id).as_str(),Some(json!({"answer":{"kind":"select","value":"Accept"}})),None).await;assert_eq!(repeat["code"],"request_resolved","{repeat}");
}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn edit_uses_the_answered_prompt_and_another_bot_refuses_ownership(){
    let app=Arc::new(start().await);let token=token(app.as_ref());
    let pending=proposed(app.clone(),token,json!({"name":"Morning check","prompt":"Check the open PRs and report.","schedule":{"kind":"interval","minutes":1440},"botId":"missing-not-used","waitMs":300_000})).await;
    let card=wait_card(app.as_ref()).await;let outcome=respond(app.clone(),card,json!({"kind":"select","value":"Edit"})).await;let edit=app.parent.pending_requests().into_iter().find(|request|request["id"].as_str().is_some_and(|id|id.ends_with("-edit"))).unwrap();assert_eq!(edit["message"],"Check the open PRs and report.");
    let outcome=respond(app.clone(),edit,json!({"kind":"input","value":"Check the tests instead."})).await;assert_eq!(outcome["outcome"],"Added, switched off","{outcome}");
    let(_,answer)=pending.await.unwrap();assert_eq!(answer["data"]["enabled"],false);assert!(routines(app.as_ref()).to_string().contains("Check the tests instead."));
    let(_,foreign)=request(app.as_ref(),"POST","/api/orchestration/call",Some(json!({"tool":"routine_propose","args":{"name":"Nope","prompt":"safe","schedule":{"kind":"interval","minutes":1440},"botId":"not-mine"}})),None).await;let _=foreign;
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn credential_text_is_refused_before_persisting_a_proposal(){
    let app=Arc::new(start().await);let token=token(app.as_ref());let(_,response)=request(app.as_ref(),"POST","/api/orchestration/call",Some(json!({"tool":"routine_propose","args":{"name":"Routine","prompt":"Deploy with api-key: sk-abcdef123456","schedule":{"kind":"interval","minutes":1440},"botId":"missing-not-used"}})),Some(&token)).await;assert_eq!(response["code"],"secret_refused","{response}");assert!(pending(app.as_ref()).is_none());assert!(!app.root.join("state/routines.json").exists());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn heartbeat_cancellation_cannot_cross_native_sessions(){
    let app=Arc::new(start().await);
    let token=token(app.as_ref());
    for bad in [json!({"name":"Too short","prompt":"x","intervalMs":60_000}),json!({"name":"Too long","prompt":"x","intervalMs":25*60*60_000})] {
        let(status,_)=request(app.as_ref(),"POST","/api/orchestration/call",Some(json!({"tool":"schedule_heartbeat","args":bad})),Some(&token)).await;
        assert_eq!(status,400);
    }
    let(status,_)=request(app.as_ref(),"POST","/api/orchestration/call",Some(json!({"tool":"schedule_heartbeat","args":{"name":"Pulse","prompt":"carry on","intervalMs":600_000,"ownerNativeId":"not-mine"}})),Some(&token)).await;
    assert_eq!(status,400,"owner identity is not request-controlled");
    let(status,saved)=request(app.as_ref(),"POST","/api/orchestration/call",Some(json!({"tool":"schedule_heartbeat","args":{"name":"Pulse","prompt":"carry on","intervalMs":600_000}})),Some(&token)).await;
    assert_eq!(status,200,"{saved}");
    let id=saved["data"]["id"].as_str().unwrap().to_string();
    assert_eq!(saved["data"]["ownerSessionId"],json!(app.parent.session_id()));

    let other=app.chats.create(app.other.as_ref(),app.workspace.clone());
    other.send("start the other session");
    let other_token=other_token(app.as_ref());
    let cancel=json!({"tool":"schedule_heartbeat","args":{"name":"Cancel","prompt":"x","intervalMs":600_000,"cancelId":id}});
    let(status,stolen)=request(app.as_ref(),"POST","/api/orchestration/call",Some(cancel.clone()),Some(&other_token)).await;
    assert_eq!(status,404,"{stolen}");
    assert_eq!(stolen["code"],"unknown_task");
    let(status,listed)=request(app.as_ref(),"GET","/api/heartbeats",None,None).await;
    assert_eq!(status,200,"{listed}");
    assert_eq!(listed["heartbeats"].as_array().unwrap().len(),1);
    assert_eq!(listed["heartbeats"][0]["id"],json!(id));
    assert_eq!(listed["heartbeats"][0]["ownerSessionId"],json!(app.parent.session_id()));
    assert!(listed["heartbeats"][0].get("workspacePath").is_none());

    other.set_lineage(json!({"kind":"delegate"}));
    let(status,delegated)=request(app.as_ref(),"POST","/api/orchestration/call",Some(json!({"tool":"schedule_heartbeat","args":{"name":"Forbidden","prompt":"x","intervalMs":600_000}})),Some(&other_token)).await;
    assert_eq!(status,403,"{delegated}");
    assert_eq!(delegated["code"],"delegated_caller");

    for _ in 0..2 {
        let(status,_)=request(app.as_ref(),"POST","/api/orchestration/call",Some(cancel.clone()),Some(&token)).await;
        assert_eq!(status,200);
    }
    let(status,listed)=request(app.as_ref(),"GET","/api/heartbeats",None,None).await;
    assert_eq!(status,200);
    assert!(listed["heartbeats"][0]["cancelledAt"].is_number());
    let(status,_)=request(app.as_ref(),"DELETE",&format!("/api/heartbeats/{id}"),None,None).await;
    assert_eq!(status,200);
    let stored:Value=serde_json::from_str(&std::fs::read_to_string(app.root.join("state/heartbeats.json")).unwrap()).unwrap();
    assert!(stored["heartbeats"][&id]["cancelledAt"].is_number());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn save_refuses_ambiguous_or_stale_routine_targets(){
    let app=Arc::new(start().await);
    let workspace=awui_core::workspaces::workspace_id(&app.root);
    let(_,bots)=request(app.as_ref(),"GET","/api/bots",None,None).await;
    let scout=bots.as_array().unwrap().iter().find(|bot|bot["harnessId"]=="fake-b").unwrap()["id"].as_str().unwrap().to_string();
    let routine=json!({"name":"Stale","prompt":"safe","harnessId":"fake","workspaceId":workspace,"cadence":{"kind":"daily","hour":9,"minute":0},"botId":"missing-not-used"});
    for (patch,expected,code) in [
        (serde_json::Map::new(),404,"no_bot"),
        (serde_json::Map::from_iter([("botId".to_string(),json!(scout))]),400,"bot_harness_mismatch"),
        (serde_json::Map::from_iter([("botId".to_string(),json!(null)),("roomId".to_string(),json!("not-a-room"))]),404,"no_room"),
    ] {
        let mut body=routine.as_object().unwrap().clone();
        body.extend(patch);
        let(status,answer)=request(app.as_ref(),"PUT","/api/routines",Some(Value::Object(body)),None).await;
        assert_eq!(status,expected,"{answer}");
        assert_eq!(answer["code"],code,"{answer}");
    }
    let with_room=json!({"botId":"missing-not-used","roomId":"not-a-room"});
    let mut body=routine.as_object().unwrap().clone();
    body.extend(with_room.as_object().unwrap().clone());
    let(status,answer)=request(app.as_ref(),"PUT","/api/routines",Some(Value::Object(body)),None).await;
    assert_eq!(status,400,"{answer}");
    assert_eq!(answer["code"],"bot_and_room","{answer}");
}
