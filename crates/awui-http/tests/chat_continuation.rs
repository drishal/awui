//! Native continuation, side questions, and worker proposals through real HTTP and fake adapters.
//! Every fixture picks a free loopback port and keeps its state in a temporary workspace.
use std::{io::{Read,Write},net::TcpStream,path::PathBuf,sync::Arc,time::{Duration,Instant}};
use awui_core::{config::{Env,load_config},workspaces::Workspaces};
use awui_harness::{chats::{Chats,Status},fake::FakeAdapter,opencode::OpenCodeAdapter,types::Adapter};
use awui_http::{app::{AppOptions,AppState,build_app},boards::Board,invites::InviteStore};
use serde_json::{Value,json};

struct App{root:PathBuf,base:String,state:AppState,handle:tokio::task::JoinHandle<()>}
impl Drop for App{fn drop(&mut self){self.handle.abort();let _=std::fs::remove_dir_all(&self.root);}}
async fn fixture(orchestration:bool)->App{
    let root=std::env::temp_dir().join(format!("awui-continuation-{}",rand::random::<u64>()));let project=root.join("project");std::fs::create_dir_all(&project).unwrap();
    let env=Env::from_pairs(&[("HOST","127.0.0.1"),("HOME",root.to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),("WORKSPACE_ROOTS",root.to_str().unwrap()),("AWUI_HERDR","0"),("AWUI_FAKE_DELAY_MS","0")]);
    let config=load_config(&env,None).unwrap();let chats=Arc::new(Chats::new());chats.set_self();
    let adapters:Vec<Arc<dyn Adapter>>=vec![Arc::new(FakeAdapter::default()),Arc::new(FakeAdapter::new(Some("fake-b"),Some("Fake B"))),Arc::new(FakeAdapter::new(Some("fake-copy"),Some("Fake Copy"))),Arc::new(FakeAdapter::new(Some("fake-brief"),Some("Fake Brief"))),Arc::new(FakeAdapter::new(Some("fake-no-seed"),Some("Fake No Seed"))),Arc::new(OpenCodeAdapter::new())];
    let (workspaces,_)=Workspaces::create(&[root.clone()],project.clone()).await;
    let service=if orchestration{Some(awui_http::orchestration::OrchestrationService::open(chats.clone(),adapters.clone(),&config.state_dir,5097,Arc::new(||(Default::default(),Vec::new())),Arc::new(|_|{})).await.unwrap())}else{None};
    let runner=||awui_core::github::Runner::new("gh","git");
    let options=AppOptions{config:config.clone(),web:Default::default(),secret:vec![2;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(awui_http::terminal::Terminals::new()),workspaces:Arc::new(workspaces),chats,harnesses:adapters.iter().map(|adapter|adapter.status()).collect(),adapters,orchestration:service,trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("pr-stacks.json"))),github:runner(),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};
    let(router,state)=build_app(options,InviteStore::open(None),Board::open(None),awui_core::saved_prompts::SavedPrompts::open(None));
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let base=format!("http://{}",listener.local_addr().unwrap());
    let handle=tokio::spawn(async move{let _=axum::serve(listener,router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await;});
    for _ in 0..200{if call(&base,"GET","/api/health",None).await.0==200{return App{root,base,state,handle};}tokio::time::sleep(Duration::from_millis(10)).await;}
    panic!("server did not start")
}
async fn call(base:&str,method:&str,path:&str,body:Option<Value>)->(u16,Value){
    let(base,method,path)=(base.to_string(),method.to_string(),path.to_string());
    tokio::task::spawn_blocking(move||{
        let mut tcp=TcpStream::connect(base.trim_start_matches("http://")).unwrap();tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();tcp.set_nonblocking(true).unwrap();let payload=body.map_or(String::new(),|body|body.to_string());
        let request=format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",base.trim_start_matches("http://"),payload.len());
        let deadline=Instant::now()+Duration::from_secs(60);let mut raw=String::new();
        let mut bytes=request.as_bytes();while !bytes.is_empty(){match tcp.write(bytes){Ok(0)=>panic!("HTTP write closed"),Ok(count)=>bytes=&bytes[count..],Err(error)if error.kind()==std::io::ErrorKind::WouldBlock=>{assert!(Instant::now()<deadline,"HTTP write blocked");std::thread::sleep(Duration::from_millis(5));},Err(error)=>panic!("HTTP write: {error}")}}
        tcp.flush().unwrap();let mut buffer=[0u8;16*1024];loop{match tcp.read(&mut buffer){Ok(0)=>break,Ok(count)=>raw.push_str(&String::from_utf8_lossy(&buffer[..count])),Err(error)if error.kind()==std::io::ErrorKind::WouldBlock=>{assert!(Instant::now()<deadline,"HTTP response timed out; received {} bytes",raw.len());std::thread::sleep(Duration::from_millis(5));},Err(error)=>panic!("HTTP read: {error}")}}
        let status=raw.lines().next().and_then(|line|line.split_whitespace().nth(1)).and_then(|status|status.parse().ok()).unwrap_or(0);
        (status,serde_json::from_str(raw.split("\r\n\r\n").last().unwrap_or("")).unwrap_or_else(|_|json!({"raw":raw})))
    }).await.unwrap()
}
async fn chat(app:&App,harness:&str)->Value{let(_,workspace)=call(&app.base,"POST","/api/workspaces/open",Some(json!({"path":app.root.join("project")}))).await;let(status,chat)=call(&app.base,"POST","/api/chats",Some(json!({"harnessId":harness,"workspaceId":workspace["id"]}))).await;assert_eq!(status,201,"{chat}");chat}
async fn send(app:&App,id:&str,text:&str){let(status,_)=call(&app.base,"POST",&format!("/api/chats/{id}/messages"),Some(json!({"text":text}))).await;assert_eq!(status,202);settle(app,id).await;}
async fn settle(app:&App,id:&str){let deadline=Instant::now()+Duration::from_secs(8);loop{if app.state.chats().get(id).is_some_and(|chat|matches!(chat.status(),Status::Idle|Status::Error)){return;}assert!(Instant::now()<deadline,"chat {id} did not settle: {:?}",app.state.chats().get(id).map(|chat|chat.status()));tokio::time::sleep(Duration::from_millis(10)).await;}}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn rotate_writes_a_distinct_native_seed_and_keeps_the_source(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"rotate after this turn").await;
    let before=app.state.chats().get(id).unwrap().items();let(status,rotated)=call(&app.base,"POST",&format!("/api/chats/{id}/rotate"),None).await;assert_eq!(status,201,"{rotated}");
    let fresh=rotated["snapshot"]["chatId"].as_str().unwrap();assert_ne!(fresh,id);assert_ne!(rotated["snapshot"]["sessionId"],source["sessionId"]);
    assert_eq!(app.state.chats().get(id).unwrap().items(),before,"rotation never changes its source");
    settle(&app,fresh).await;let users=app.state.chats().get(fresh).unwrap().items().into_iter().filter(|item|item["kind"]=="user").map(|item|item["text"].clone()).collect::<Vec<_>>();assert_eq!(users,vec![json!("rotate after this turn")]);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn copy_summary_and_a_read_only_writer_reach_different_targets(){
    let app=fixture(false).await;
    for adapter in app.state.adapters().iter().filter(|adapter|adapter.id()=="fake-b") { assert_eq!(adapter.display_name(),"Fake B"); }
    let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"hand the complete conversation over").await;
    let(status,copy)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-copy","how":"copy"}))).await;assert_eq!(status,201,"{copy}");assert_eq!(copy["how"],"copied");
    let copied=app.state.chats().get(copy["chatId"].as_str().unwrap()).unwrap();assert_ne!(copied.session_id(),source["sessionId"].as_str().map(str::to_string));
    let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"summary for the next harness").await;
    let(status,summary)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-b","how":"summary"}))).await;assert_eq!(status,201,"{summary}");assert_eq!(summary["how"],"summary");
    let continued=summary["snapshot"]["items"].as_array().unwrap().iter().find(|item|item["kind"]=="notice").unwrap();assert!(continued["text"].as_str().unwrap().starts_with("Continued from Fake · summary of 1 turn"),"{continued:?}");
    assert_eq!(app.state.chats().get(id).unwrap().items().iter().filter(|item|item["text"].as_str()==Some("Continued in Fake B")).count(),1);
    let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"write a briefing for me").await;
    let(status,written)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-copy","how":"summary","writer":{}}))).await;assert_eq!(status,201,"{written}");assert_eq!(written["how"],"written");assert!(written["writer"]["harness"].is_string());assert!(written["fallback"].is_null());
    let notices=written["snapshot"]["items"].as_array().unwrap().iter().filter(|item|item["kind"]=="notice").collect::<Vec<_>>();assert_eq!(notices.len(),1,"duplicate handoff notice: {written:?}");assert!(notices[0]["text"].as_str().is_some_and(|text|text.contains("written by Fake")),"returned snapshot lacks its notice: {written:?}");
    let target=app.state.chats().get(written["chatId"].as_str().unwrap()).unwrap();settle(&app,&target.chat_id).await;assert!(target.items().iter().any(|item|item["text"].as_str().is_some_and(|text|text.contains("Fake writer briefing"))));
    let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"brieffail in writer").await;
    let(status,fallback)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-copy","how":"summary","writer":{"harness":"fake-copy"}}))).await;assert_eq!(status,201,"{fallback}");assert_eq!(fallback["how"],"summary");assert!(fallback["fallback"].as_str().is_some_and(|reason|!reason.is_empty()));
    let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"briefslow while another harness writes").await;
    let started=spawn_handoff(&app,id);
    let mut cancelled=false;let deadline=Instant::now()+Duration::from_secs(2);while Instant::now()<deadline{let(status,stopping)=call(&app.base,"DELETE",&format!("/api/chats/{id}/handoff"),None).await;if status==202{assert_eq!(stopping["stopping"],true);cancelled=true;break;}assert_eq!(status,404);tokio::time::sleep(Duration::from_millis(5)).await;}assert!(cancelled,"a waiting writer may be cancelled");
    let(status,_)=call(&app.base,"GET","/api/health",None).await;assert_eq!(status,200,"server remains responsive after stopping");
    let(outcome,response)=started.await.unwrap();assert_eq!(outcome,409,"{response}");assert_eq!(response["code"],"handoff_stopped");assert!(response["chatId"].is_null());
}

fn spawn_handoff(app:&App,id:&str)->tokio::task::JoinHandle<(u16,Value)>{let(base,id)=(app.base.clone(),id.to_string());tokio::spawn(async move{call(&base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-copy","how":"summary","writer":{}}))).await})}


#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_harness_that_cannot_seed_receives_summary_and_rejects_copy(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"record for prompt-only target").await;
    let(status,refusal)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-no-seed","how":"copy"}))).await;assert_eq!(status,400,"{refusal}");assert_eq!(refusal["code"],"cannot_copy");
    let(status,summary)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-no-seed"}))).await;assert_eq!(status,201,"{summary}");assert_eq!(summary["how"],"summary");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_prompt_only_handoff_does_not_invent_an_approval_for_original_tools(){
    // The fake CLI override is read when the app's adapters are constructed, before concurrent reads start.
    unsafe { std::env::set_var("OPENCODE_BIN",std::env::current_dir().unwrap().join("tests/fixtures/fake-opencode.mjs")); }
    let app=fixture(false).await;unsafe { std::env::remove_var("OPENCODE_BIN"); }
    let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"first tool question").await;
    let(status,summary)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"opencode","how":"summary"}))).await;assert_eq!(status,201,"{summary}");
    let moved=app.state.chats().get(summary["chatId"].as_str().unwrap()).unwrap();settle(&app,&moved.chat_id).await;
    assert!(moved.pending_requests().is_empty(),"summary text asking about the old tool call is not a new approval: {summary:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_native_handover_blocks_restart_until_the_explicit_reclaim(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"restart only after reclaim").await;
    state_handover(&app,source["sessionId"].as_str().unwrap());
    #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;assert_eq!(std::fs::metadata(app.root.join("state/handovers.json")).unwrap().permissions().mode()&0o777,0o600);}
    app.state.side_chats().add(awui_http::side_chats::SideChatRecord{id:"private-check".into(),parent_session_id:source["sessionId"].as_str().unwrap().into(),parent_workspace_id:source["workspace"]["id"].as_str().unwrap().into(),session_id:String::new(),harness_id:"fake".into(),workspace_id:source["workspace"]["id"].as_str().unwrap().into(),title:"private".into(),created_at:1,..Default::default()});
    let(status,refused)=call(&app.base,"POST",&format!("/api/chats/{id}/restart"),None).await;assert_eq!(status,409,"{refused}");assert_eq!(refused["code"],"session_handed");
    let(status,_)=call(&app.base,"POST","/api/sessions/reclaim",Some(json!({"harnessId":"fake","workspaceId":source["workspace"]["id"],"sessionId":source["sessionId"]}))).await;assert_eq!(status,200);
    let(status,restarted)=call(&app.base,"POST",&format!("/api/chats/{id}/restart"),None).await;assert_eq!(status,200,"{restarted}");assert_eq!(restarted["sessionId"],source["sessionId"]);assert_eq!(app.state.chats().live_for("fake",source["sessionId"].as_str().unwrap().trim_start_matches("fake:")).unwrap().chat_id,restarted["chatId"]);
}
fn state_handover(app:&App,session:&str){app.state.handovers().set(session,"fake --resume native");}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_side_question_is_read_only_forked_reopened_and_discarded(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"base conversation for a side question").await;
    let(status,side)=call(&app.base,"POST",&format!("/api/chats/{id}/side"),Some(json!({"question":"What changed?"}))).await;assert_eq!(status,201,"{side}");assert_eq!(side["readOnly"],true);assert_eq!(side["side"]["contextMode"],"fork");
    let child=side["snapshot"]["chatId"].as_str().unwrap();settle(&app,child).await;
    let(status,listed)=call(&app.base,"GET",&format!("/api/chats/{id}/side"),None).await;assert_eq!(status,200);assert_eq!(listed["sideChats"].as_array().unwrap().len(),1);
    let(status,reopened)=call(&app.base,"POST",&format!("/api/chats/{id}/side"),Some(json!({"sideId":side["side"]["id"]}))).await;assert_eq!(status,200,"{reopened}");assert_eq!(reopened["reused"],true);assert_eq!(reopened["side"]["chatId"],child);
    let(status,_)=call(&app.base,"DELETE",&format!("/api/chats/{}/side/{}",child,side["side"]["id"].as_str().unwrap()),None).await;assert_eq!(status,409);
    let(status,_)=call(&app.base,"DELETE",&format!("/api/chats/{id}/side"),None).await;assert_eq!(status,400);
    let(status,_)=call(&app.base,"DELETE",&format!("/api/chats/{}/side/{}",id,side["side"]["id"].as_str().unwrap()),None).await;assert_eq!(status,200);
    let(_,listed)=call(&app.base,"GET",&format!("/api/chats/{id}/side"),None).await;assert!(listed["sideChats"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_plan_saved_over_http_is_confirmed_by_its_owner_only(){
    let app=fixture(true).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();
    let(status,draft)=call(&app.base,"POST",&format!("/api/chats/{id}/plans"),Some(json!({"title":"Inspect","tasks":[{"id":"inspect","prompt":"inspect the checked-in inventory","writeScope":[]}],"maxParallel":1}))).await;assert_eq!(status,201,"{draft}");let plan=draft["planId"].as_str().unwrap();
    let(status,listed)=call(&app.base,"GET",&format!("/api/chats/{id}/plans"),None).await;assert_eq!(status,200,"{listed}");assert_eq!(listed["plan"]["status"],"draft");
    let(status,confirmed)=call(&app.base,"POST",&format!("/api/chats/{id}/plans/confirm"),Some(json!({"planId":plan}))).await;assert_eq!(status,200,"{confirmed}");assert!(matches!(confirmed["plan"]["status"].as_str(),Some("done"|"running")));assert_eq!(confirmed["plan"]["taskIds"]["inspect"].is_string(),true);
    let other=chat(&app,"fake").await;let(status,_)=call(&app.base,"POST",&format!("/api/chats/{}/plans/confirm",other["chatId"].as_str().unwrap()),Some(json!({"planId":plan}))).await;assert_eq!(status,404);
    let source=chat(&app,"fake-brief").await;let parent=source["chatId"].as_str().unwrap();send(&app,parent,"parent of a prompt-only side").await;
    let(status,side)=call(&app.base,"POST",&format!("/api/chats/{parent}/side"),Some(json!({"question":"Can you read this without writing?"}))).await;assert_eq!(status,201,"{side}");assert_eq!(side["side"]["contextMode"],"brief");assert_eq!(side["readOnly"],true);
    let deadline=Instant::now()+Duration::from_secs(4);loop{let tasks=app.state.orchestration().unwrap().tasks_json(&app.state.chats().get(id).unwrap()).await;if tasks.first().is_some_and(|task|task["state"]=="result_available"){break;}assert!(Instant::now()<deadline,"worker did not settle: {tasks:?}");tokio::time::sleep(Duration::from_millis(25)).await;}
}
