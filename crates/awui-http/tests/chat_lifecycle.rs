//! Resume behavior over the real HTTP router and a fake harness.
//! The fixture owns both its temporary root and its loopback server.
use std::{io::{Read, Write}, net::TcpStream, path::PathBuf, sync::Arc, time::{Duration, Instant}};
use awui_core::{config::{Env, load_config}, workspaces::Workspaces};
use awui_harness::{chats::{Chats, Status}, fake::FakeAdapter, types::Adapter};
use awui_http::{app::{AppOptions, AppState, build_app}, boards::Board, invites::InviteStore};
use axum::Router;
use serde_json::{Value, json};

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("awui-resume-http-{}", rand::random::<u64>()));
        std::fs::create_dir_all(root.join("project")).unwrap();
        Self(root)
    }
}
impl Drop for Temporary { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
struct Server { base: String, handle: tokio::task::JoinHandle<()> }
impl Drop for Server { fn drop(&mut self) { self.handle.abort(); } }
async fn serve(router: Router) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await; });
    for _ in 0..100 {
        if http(&base, "GET", "/api/health", None).await.0.starts_with("HTTP/1.1 200") { return Server { base, handle }; }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("server did not start");
}
async fn http(base: &str, method: &str, route: &str, body: Option<Value>) -> (String, Value) {
    let (base,method,route) = (base.to_string(),method.to_string(),route.to_string());
    tokio::task::spawn_blocking(move || {
        let mut tcp = TcpStream::connect(base.trim_start_matches("http://")).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let payload = body.map_or(String::new(), |value| value.to_string());
        write!(tcp,"{method} {route} HTTP/1.1\r\nHost: {base}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",payload.len(),base=base.trim_start_matches("http://")).unwrap();
        let mut raw=String::new();tcp.read_to_string(&mut raw).unwrap();
        let status=raw.lines().next().unwrap_or("").to_string();
        (status,serde_json::from_str(raw.split("\r\n\r\n").last().unwrap_or("")).unwrap_or_else(|_|json!({"transport":raw})))
    }).await.unwrap()
}
async fn fixture(t: &Temporary) -> (Router, AppState) {
    fixture_with_service(t,false).await
}
async fn fixture_with_service(t: &Temporary, orchestration: bool) -> (Router, AppState) {
    let env = Env::from_pairs(&[("HOST","127.0.0.1"),("HOME",t.0.join("project").to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",t.0.join("state").to_str().unwrap()),("WORKSPACE_ROOTS",t.0.to_str().unwrap()),("AWUI_HERDR","0"),("AWUI_FAKE_DELAY_MS","0")]);
    let config=load_config(&env,None).unwrap();
    let chats=Arc::new(Chats::new());chats.set_self();
    let adapter:Arc<dyn Adapter>=Arc::new(FakeAdapter::default());
    let orchestration = if orchestration {Some(awui_http::orchestration::OrchestrationService::open(chats.clone(),vec![adapter.clone()],&config.state_dir,5099,Arc::new(||(Default::default(),Vec::new())),Arc::new(|_|{})).await.unwrap())}else{None};
    let (workspaces,warnings)=Workspaces::create(&[t.0.clone()],t.0.join("project")).await;assert!(warnings.is_empty(),"{warnings:?}");
    let runner=||awui_core::github::Runner::new("gh","git");
    let options=AppOptions {config:config.clone(),web:Default::default(),secret:vec![7;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(awui_http::terminal::Terminals::new()),workspaces:Arc::new(workspaces),chats,harnesses:vec![adapter.status()],adapters:vec![adapter],orchestration,trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("pr-stacks.json"))),github:runner(),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};
    build_app(options,InviteStore::open(None),Board::open(None),awui_core::saved_prompts::SavedPrompts::open(None))
}
async fn chat(server: &Server, t: &Temporary) -> Value {
    let (_,workspace)=http(&server.base,"POST","/api/workspaces/open",Some(json!({"path":t.0.join("project")}))).await;
    let (_,created)=http(&server.base,"POST","/api/chats",Some(json!({"harnessId":"fake","workspaceId":workspace["id"]}))).await;
    assert!(created["chatId"].is_string(),"{created}");created
}
async fn send(server: &Server, state: &AppState, id: &str, text: &str) {
    let answer=http(&server.base,"POST",&format!("/api/chats/{id}/messages"),Some(json!({"text":text}))).await;
    assert!(answer.0.starts_with("HTTP/1.1 202"),"{answer:?}");
    let deadline=Instant::now()+Duration::from_secs(5);
    loop {
        if state.chats().get(id).is_some_and(|chat|chat.status()==Status::Idle){return;}
        assert!(Instant::now()<deadline,"chat did not settle");tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn restart_and_dispose_resume_a_settled_session_without_staying_starting() {
    for restart in [true,false] {
        let t=Temporary::new();let (router,state)=fixture(&t).await;let server=serve(router).await;
        let source=chat(&server,&t).await;let id=source["chatId"].as_str().unwrap();let session=source["sessionId"].as_str().unwrap();
        send(&server,&state,id,"restart me").await;
        let(response,resumed)=if restart {
            http(&server.base,"POST",&format!("/api/chats/{id}/restart"),None).await
        } else {
            http(&server.base,"POST",&format!("/api/chats/{id}/dispose"),None).await;
            http(&server.base,"POST","/api/chats/resume",Some(json!({"harnessId":"fake","workspaceId":source["workspace"]["id"],"sessionId":session}))).await
        };
        let new_id=resumed["chatId"].as_str().unwrap();
        assert!(response.starts_with(if restart{"HTTP/1.1 200"}else{"HTTP/1.1 201"}),"{resumed}");
        let deadline=Instant::now()+Duration::from_secs(3);
        loop {
            let(_,snapshot)=http(&server.base,"GET",&format!("/api/chats/{new_id}"),None).await;
            if snapshot["status"]=="idle"{break;}
            assert!(Instant::now()<deadline,"resume stayed Starting: {snapshot}");tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(resumed["sessionId"],session);
        assert_ne!(new_id,id);
        assert_eq!(resumed["items"].as_array().unwrap().iter().filter(|item|item["kind"]=="user").map(|item|item["text"].clone()).collect::<Vec<_>>(),vec![json!("restart me")]);
        assert_eq!(state.chats().live_for("fake",session.trim_start_matches("fake:")).unwrap().chat_id,new_id);
        send(&server,&state,new_id,"after the restart").await;
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn fork_one_finished_turn_into_a_new_native_session() {
    let t=Temporary::new();let (router,state)=fixture(&t).await;let server=serve(router).await;
    let source=chat(&server,&t).await;let id=source["chatId"].as_str().unwrap();
    send(&server,&state,id,"first question").await;
    send(&server,&state,id,"second question").await;
    let(status,forked)=http(&server.base,"POST",&format!("/api/chats/{id}/fork"),Some(json!({"through":1}))).await;
    assert!(status.starts_with("HTTP/1.1 201"),"{forked}");
    assert_eq!(forked["items"].as_array().unwrap().iter().filter(|item|item["kind"]=="user").map(|item|item["text"].clone()).collect::<Vec<_>>(),vec![json!("first question")]);
    assert_ne!(forked["sessionId"],source["sessionId"]);
    let next=forked["chatId"].as_str().unwrap();
    let deadline=Instant::now()+Duration::from_secs(3);
    loop {
        let(_,snapshot)=http(&server.base,"GET",&format!("/api/chats/{next}"),None).await;
        if snapshot["status"]=="idle"{break;}
        assert!(Instant::now()<deadline,"fork stayed Starting: {snapshot}");tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let(_,original)=http(&server.base,"GET",&format!("/api/chats/{id}"),None).await;
    assert_eq!(original["items"].as_array().unwrap().len(),4);
    send(&server,&state,next,"after the fork").await;
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn returned_session_row_carries_the_agent_status() {
    let t=Temporary::new();let(router,state)=fixture_with_service(&t,true).await;let server=serve(router).await;
    let parent=chat(&server,&t).await;
    send(&server,&state,parent["chatId"].as_str().unwrap(),"delegate a slow task to another agent").await;
    let deadline=Instant::now()+Duration::from_secs(6);
    let(session,row)=loop {
        let (_,listed)=http(&server.base,"GET",&format!("/api/sessions?path={}",t.0.join("project").display()),None).await;
        let row=listed["sessions"].as_array().unwrap().iter().find(|row|row["lineage"].is_object()).cloned();
        if let Some(row)=row{break(row["id"].as_str().unwrap().to_string(),row);}
        assert!(Instant::now()<deadline,"delegated child is absent: {listed}");tokio::time::sleep(Duration::from_millis(20)).await;
    };
    state.agent_statuses().set(session.as_str(),json!({"state":"review","comment":"Reviewing the diff","at":1}));
    assert_eq!(row["harnessId"],"fake");
    assert_eq!(row["lineage"]["kind"],"delegate");
    let (_,listed)=http(&server.base,"GET",&format!("/api/sessions?path={}",t.0.join("project").display()),None).await;
    let row=listed["sessions"].as_array().unwrap().iter().find(|row|row["id"]==session).unwrap();
    assert_ne!(row["liveChatId"],parent["chatId"]);
    assert_ne!(row["lineage"]["parentChatId"],Value::Null);
    assert_eq!(row["agentStatus"]["state"],"review");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn session_order_survives_a_new_app_over_the_same_state_folder() {
    let t=Temporary::new();let(router,state)=fixture(&t).await;let server=serve(router).await;
    let parent=chat(&server,&t).await;
    let order=json!({"harnessId":"fake","workspaceId":parent["workspace"]["id"],"ids":[parent["sessionId"].clone()]});
    let(code,_)=http(&server.base,"POST","/api/sessions/order",Some(order)).await;
    assert!(code.starts_with("HTTP/1.1 200"),"{code}");
    let key=format!("fake:{}",parent["workspace"]["id"].as_str().unwrap());
    assert_eq!(state.session_orders()[&key],json!([parent["sessionId"]]));
    // Preserve the harness's stored sessions independently of the AppState instance.
    let adapter=FakeAdapter::default();let _=adapter;
    drop(server);
    let config_root=t.0.join("state");
    assert!(serde_json::from_str::<Value>(&std::fs::read_to_string(config_root.join("session-order.json")).unwrap()).is_ok());
    let(recreated_router,_)=fixture(&t).await;
    let recreated=serve(recreated_router).await;
    let(_,overview)=http(&recreated.base,"GET","/api/sessions",None).await;
    assert_eq!(overview["orders"][&key],json!([parent["sessionId"]]),"{overview}");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn reading_the_session_list_leaves_an_unchanged_agent_status_file_alone() {
    let t=Temporary::new();let(router,state)=fixture(&t).await;let server=serve(router).await;
    let created=chat(&server,&t).await;
    send(&server,&state,created["chatId"].as_str().unwrap(),"a prompt to name the session").await;
    let session=created["sessionId"].as_str().unwrap().to_string();
    state.agent_statuses().set(&session,json!({"state":"review","comment":"Reviewing the diff","at":1}));
    let file=t.0.join("state/agent-status.json");
    let first=std::fs::read(&file).expect("setting a status writes the file");
    let stamp=std::fs::metadata(&file).unwrap();
    #[cfg(unix)]let inode={use std::os::unix::fs::MetadataExt;stamp.ino()};
    for _ in 0..2 {
        let (code,listed)=http(&server.base,"GET",&format!("/api/sessions?path={}",t.0.join("project").display()),None).await;
        assert!(code.starts_with("HTTP/1.1 200"),"{listed}");
        let row=listed["sessions"].as_array().unwrap().iter().find(|row|row["id"]==session.as_str()).expect("the live chat row");
        assert_eq!(row["agentStatus"]["state"],"review");
    }
    let after=std::fs::metadata(&file).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(),first,"an unchanged listing must not rewrite the status file");
    #[cfg(unix)]{use std::os::unix::fs::MetadataExt;assert_eq!(inode,after.ino(),"no temp-file rename for an unchanged listing");}
    // A changed status is written once and is visible on the very next GET.
    state.agent_statuses().set(&session,json!({"state":"done","comment":"All green","at":2}));
    let (code,listed)=http(&server.base,"GET",&format!("/api/sessions?path={}",t.0.join("project").display()),None).await;
    assert!(code.starts_with("HTTP/1.1 200"),"{listed}");
    let row=listed["sessions"].as_array().unwrap().iter().find(|row|row["id"]==session.as_str()).unwrap();
    assert_eq!(row["agentStatus"]["state"],"done");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_mark_change_is_on_disk_before_the_route_answers_and_an_unchanged_one_writes_nothing() {
    let t=Temporary::new();let(router,state)=fixture(&t).await;let server=serve(router).await;
    let created=chat(&server,&t).await;
    send(&server,&state,created["chatId"].as_str().unwrap(),"a prompt to name the session").await;
    let session=created["sessionId"].as_str().unwrap().to_string();
    let file=t.0.join("state/session-marks.json");
    let (status,_)=http(&server.base,"POST","/api/sessions/marks",Some(json!({"sessionId":session,"pinned":true}))).await;
    assert!(status.starts_with("HTTP/1.1 200"),"{status}");
    // The acknowledged change is on disk when the response returns.
    let saved:Value=serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved[&session]["pinned"],json!(true),"the accepted mark must already be durable: {saved}");
    #[cfg(unix)]
    let inode={use std::os::unix::fs::MetadataExt;std::fs::metadata(&file).unwrap().ino()};
    // Sending the same mark again changes nothing: no temp write, no rename.
    let (status,_)=http(&server.base,"POST","/api/sessions/marks",Some(json!({"sessionId":session,"pinned":true}))).await;
    assert!(status.starts_with("HTTP/1.1 200"),"{status}");
    #[cfg(unix)]
    {use std::os::unix::fs::MetadataExt;assert_eq!(inode,std::fs::metadata(&file).unwrap().ino(),"an unchanged mark must not rewrite the file");}
    // A bulk change is one write and is on disk at once.
    let (status,_)=http(&server.base,"POST","/api/sessions/marks/bulk",Some(json!({"ids":[session],"archived":true}))).await;
    assert!(status.starts_with("HTTP/1.1 200"),"{status}");
    let saved:Value=serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved[&session]["archived"],json!(true),"{saved}");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_replay_past_the_transport_buffer_arrives_whole_without_closing() {
    let t=Temporary::new();let (router,state)=fixture(&t).await;let server=serve(router).await;
    let created=chat(&server,&t).await;let id=created["chatId"].as_str().unwrap().to_string();
    // Many small published frames: more than the 64-frame transport channel, well inside the replay window.
    for _ in 0..80 {state.chats().get(&id).unwrap().note("padded replay frame",None);}
    let head=state.chats().get(&id).unwrap().last_event_id();
    assert!(head>64);
    let start=Instant::now();
    let status=state.chats().get(&id).unwrap().status();
    assert_eq!(status,Status::Idle);
    let (base,route)=(server.base.clone(),format!("/api/chats/{id}/events?lastEventId=0"));
    let raw=tokio::task::spawn_blocking(move || {
        let mut tcp=TcpStream::connect(base.trim_start_matches("http://")).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(tcp,"GET {route} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",base.trim_start_matches("http://")).unwrap();
        let mut buf=Vec::new();let mut chunk=[0u8;16*1024];
        // Read until the replay's last frame and a heartbeat have arrived, or the socket closes early.
        loop {
            match tcp.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => { buf.extend_from_slice(&chunk[..n]); let text=String::from_utf8_lossy(&buf); if text.contains(&format!("id: {head}\n")) || Instant::now()-start>Duration::from_secs(4) { break; } }
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&buf).to_string()
    }).await.unwrap();
    let frames=raw.matches("\nevent: chat\n").count();
    assert!(raw.starts_with("HTTP/1.1 200"),"{raw:.200}");
    assert!(frames>=80,"the whole replay must arrive, got {frames} frames: {raw:.400}");
    assert!(raw.contains(&format!("id: {head}\nevent: chat\n")),"the replay reaches its newest frame");
}

/// A phone that stops reading mid-answer falls behind the live channel and is sent the whole chat again. The live
/// frames still queued for it are already in that chat, so text must not be added a second time.
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_reader_that_fell_behind_mid_answer_never_sees_text_twice() {
    use awui_harness::types::{DeltaField, HarnessEvent};
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let t=Temporary::new();let (router,state)=fixture(&t).await;let server=serve(router.clone()).await;
    let created=chat(&server,&t).await;let id=created["chatId"].as_str().unwrap().to_string();
    let live=state.chats().get(&id).unwrap();
    let mut request=axum::http::Request::builder().uri(format!("/api/chats/{id}/events")).header("host","127.0.0.1:5099").body(axum::body::Body::empty()).unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([127,0,0,1],40000))));
    let response=router.oneshot(request).await.unwrap();
    assert_eq!(response.status(),200);
    let mut body=response.into_body();
    // Nothing reads the body while an answer longer than the live channel streams.
    live.publish_orchestration_event(HarnessEvent::Busy);
    live.publish_orchestration_event(HarnessEvent::AssistantStart{model:None});
    for n in 0..3000 {live.publish_orchestration_event(HarnessEvent::AssistantDelta{field:DeltaField::Text,delta:format!("{n} ")});}
    let whole=live.items().last().unwrap()["text"].as_str().unwrap().to_string();
    let mut raw=Vec::new();
    // Read what was waiting, until nothing more comes.
    while let Ok(Some(frame))=tokio::time::timeout(Duration::from_millis(700),body.frame()).await {raw.extend_from_slice(frame.unwrap().data_ref().unwrap());}
    let (mut text,mut snapshots)=(String::new(),0);
    for event in String::from_utf8(raw).unwrap().lines().filter_map(|line|line.strip_prefix("data: ")).map(|data|serde_json::from_str::<Value>(data).unwrap()) {
        match event["type"].as_str() {
            Some("snapshot")=>{snapshots+=1;text=event["snapshot"]["items"].as_array().unwrap().iter().rev().find(|item|item["kind"]=="assistant").and_then(|item|item["text"].as_str()).unwrap_or("").to_string();}
            Some("delta")=>text.push_str(event["append"].as_str().unwrap()),
            _=>{}
        }
    }
    assert_eq!(snapshots,2,"the opening and the recovery");
    assert!(text==whole,"the reader's text is the chat's: {} letters against {}",text.len(),whole.len());
}
