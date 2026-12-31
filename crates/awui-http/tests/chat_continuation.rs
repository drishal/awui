//! Native continuation, side questions, and worker proposals through real HTTP and fake adapters.
//! Every fixture picks a free loopback port and keeps its state in a temporary workspace.
use std::{io::{Read,Write},net::TcpStream,path::PathBuf,sync::Arc,time::{Duration,Instant}};
use awui_core::{config::{Env,load_config},workspaces::Workspaces};
use awui_harness::{chats::{Chats,Status},fake::FakeAdapter,types::Adapter};
use awui_http::{app::{AppOptions,AppState,build_app},boards::Board,invites::InviteStore};
use serde_json::{Value,json};

struct App{root:PathBuf,base:String,state:AppState,handle:tokio::task::JoinHandle<()>}
impl Drop for App{fn drop(&mut self){self.handle.abort();let _=std::fs::remove_dir_all(&self.root);}}
async fn fixture(orchestration:bool)->App{
    let root=std::env::temp_dir().join(format!("awui-continuation-{}",rand::random::<u64>()));let project=root.join("project");std::fs::create_dir_all(&project).unwrap();
    let env=Env::from_pairs(&[("HOST","127.0.0.1"),("HOME",root.to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),("WORKSPACE_ROOTS",root.to_str().unwrap()),("AWUI_HERDR","0"),("AWUI_FAKE_DELAY_MS","0")]);
    let config=load_config(&env,None).unwrap();let chats=Arc::new(Chats::new());chats.set_self();
    let adapters:Vec<Arc<dyn Adapter>>=vec![Arc::new(FakeAdapter::default()),Arc::new(FakeAdapter::new(Some("fake-b"),Some("Fake B"))),Arc::new(FakeAdapter::new(Some("fake-copy"),Some("Fake Copy"))),Arc::new(FakeAdapter::new(Some("fake-prompt-only"),Some("Fake Prompt Only"))),Arc::new(FakeAdapter::new(Some("fake-brief"),Some("Fake Brief"))),Arc::new(FakeAdapter::new(Some("fake-no-seed"),Some("Fake No Seed")))];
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

async fn orch_call(app:&App,token:&str,tool:&str,args:Value)->(u16,Value){
    let(base,token,tool)=(app.base.clone(),token.to_string(),tool.to_string());
    tokio::task::spawn_blocking(move||{
        let mut tcp=TcpStream::connect(base.trim_start_matches("http://")).unwrap();tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();tcp.set_nonblocking(true).unwrap();
        let payload=json!({"tool":tool,"args":args}).to_string();
        let request=format!("POST /api/orchestration/call HTTP/1.1\r\nHost: {}\r\nX-Awui-Orch-Token: {token}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",base.trim_start_matches("http://"),payload.len());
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
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"hand the complete conversation over").await;
    let(status,copy)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-copy","how":"copy","model":"fake/slow"}))).await;assert_eq!(status,201,"{copy}");assert_eq!(copy["how"],"copied");
    assert_eq!(copy["snapshot"]["config"]["model"],"fake/slow","the copy opens on the model that was picked");
    let copied=app.state.chats().get(copy["chatId"].as_str().unwrap()).unwrap();assert_ne!(copied.session_id(),source["sessionId"].as_str().map(str::to_string));
    let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"summary for the next harness").await;
    let(status,summary)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-copy","how":"summary"}))).await;assert_eq!(status,201,"{summary}");assert_eq!(summary["how"],"summary");
    let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"write a briefing for me").await;
    let(status,written)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-copy","how":"summary","writer":{}}))).await;assert_eq!(status,201,"{written}");assert_eq!(written["how"],"written");assert!(written["writer"]["harness"].is_string());assert!(written["fallback"].is_null());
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
async fn a_harness_that_cannot_seed_receives_record_copy_and_still_summarises(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"record for prompt-only target").await;
    let(status,copied)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-no-seed","how":"copy","whole":true}))).await;assert_eq!(status,201,"{copied}");assert_eq!(copied["how"],"copied");
    let target=copied["chatId"].as_str().unwrap();settle(&app,target).await;
    let items=app.state.chats().get(target).unwrap().items();
    let text=items.iter().find(|item|item["kind"]=="user").and_then(|item|item["text"].as_str()).unwrap_or("");
    assert!(text.contains("[Turn 1]")&&text.contains("handoff_read"),"{text}");
    let(status,summary)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-no-seed"}))).await;assert_eq!(status,201,"{summary}");assert_eq!(summary["how"],"summary");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn handoff_read_reads_a_source_turn_and_refuses_other_chats(){
    let app=fixture(true).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"first tool question").await;
    let(status,moved)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-no-seed","how":"copy","whole":true}))).await;assert_eq!(status,201,"{moved}");
    let target_id=moved["chatId"].as_str().unwrap();
    let target_token=app.state.chats().get(target_id).unwrap().orchestration_token().expect("target token");
    let(status,turn)=orch_call(&app,&target_token,"handoff_read",json!({"turn":1})).await;
    assert_eq!(status,200,"{turn}");assert!(turn["text"].as_str().unwrap().starts_with("From Fake · turn 1"),"{turn}");
    assert_eq!(turn["data"]["items"][0]["kind"],"user");assert_eq!(turn["data"]["items"][0]["text"],"first tool question");
    let(status,missing)=orch_call(&app,&target_token,"handoff_read",json!({"turn":9})).await;
    assert_eq!(status,404,"{missing}");assert!(missing.to_string().contains("no_such_turn"),"{missing}");
    let target_session=app.state.chats().get(target_id).unwrap().session_id().expect("target session");
    app.state.handoff_grants().add(awui_http::handoff_grants::HandoffGrant{key:target_session,source_harness:"fake".into(),source_native_id:"missing-native".into(),cwd:app.root.join("project").to_string_lossy().into_owned(),from:"Fake".into(),at:0,source_computer:None,continuation_id:None,fallback:None});
    let(status,gone)=orch_call(&app,&target_token,"handoff_read",json!({})).await;
    assert_eq!(status,410,"{gone}");assert!(gone.to_string().contains("source_gone"),"{gone}");
    let source_token=app.state.chats().get(id).unwrap().orchestration_token().expect("source token");
    let(status,refused)=orch_call(&app,&source_token,"handoff_read",json!({})).await;
    assert_eq!(status,404,"{refused}");assert!(refused.to_string().contains("not_handed_off"),"{refused}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_chat_reopened_at_a_compaction_is_handed_on_with_what_came_before_it(){
    let app=fixture(true).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();
    let prompts=|items:&[Value]|items.iter().filter(|item|item["kind"]=="user").map(|item|item["text"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>();
    send(&app,id,"before the cut").await;
    let(status,compacted)=call(&app.base,"POST",&format!("/api/chats/{id}/compact"),Some(json!({}))).await;assert!(status<300,"{status} {compacted}");
    let deadline=Instant::now()+Duration::from_secs(10);
    while !app.state.chats().get(id).unwrap().items().iter().any(|item|item["text"]=="Compacted conversation"){assert!(Instant::now()<deadline,"the compaction lands");tokio::time::sleep(Duration::from_millis(20)).await;}
    settle(&app,id).await;send(&app,id,"after the cut").await;
    let(status,open)=call(&app.base,"GET",&format!("/api/chats/{id}/earlier"),None).await;assert_eq!(status,200);
    assert_eq!(open,json!({"items":[],"truncated":false}),"still open, every turn is on the page");
    call(&app.base,"POST",&format!("/api/chats/{id}/dispose"),None).await;
    let(status,again)=call(&app.base,"POST","/api/chats/resume",Some(json!({"harnessId":"fake","workspaceId":source["workspace"]["id"],"sessionId":source["sessionId"]}))).await;assert!(status<300,"{again}");
    let id=again["chatId"].as_str().unwrap();assert_ne!(id,source["chatId"]);
    let shown=app.state.chats().get(id).unwrap().items();
    assert_eq!(shown[0]["earlier"],true,"{shown:?}");assert_eq!(prompts(&shown),["after the cut"]);
    let(status,earlier)=call(&app.base,"GET",&format!("/api/chats/{id}/earlier"),None).await;assert_eq!(status,200,"{earlier}");
    assert_eq!(prompts(earlier["items"].as_array().unwrap()),["before the cut"]);assert_eq!(earlier["truncated"],false);
    // Its one shown turn is the conversation's second: a handoff through it carries both, numbered from the start.
    let(status,moved)=call(&app.base,"POST",&format!("/api/chats/{id}/handoff"),Some(json!({"harness":"fake-no-seed","how":"copy","whole":true,"through":1}))).await;assert_eq!(status,201,"{moved}");
    assert_eq!(moved["how"],"copied");assert_eq!(moved["turns"],2,"{moved}");
    let target=moved["chatId"].as_str().unwrap();settle(&app,target).await;let target=app.state.chats().get(target).unwrap();
    let record=prompts(&target.items()).remove(0);assert!(record.contains("before the cut")&&record.contains("after the cut"),"{record}");
    let(status,turn)=orch_call(&app,&target.orchestration_token().expect("target token"),"handoff_read",json!({"turn":1})).await;
    assert_eq!(status,200,"{turn}");assert_eq!(turn["data"]["items"][0]["text"],"before the cut");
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
async fn a_side_question_takes_a_picked_harness_model_and_level(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"base conversation").await;let route=format!("/api/chats/{id}/side");
    // Another harness gets a portable copy, never a fork, and its own word on read-only.
    let(status,side)=call(&app.base,"POST",&route,Some(json!({"question":"Second view?","harnessId":"fake-prompt-only","model":"fake/slow","thinkingLevel":"high"}))).await;assert_eq!(status,201,"{side}");
    assert_eq!(side["snapshot"]["harnessId"],"fake-prompt-only");assert_eq!(side["side"]["contextMode"],"seed");assert_eq!(side["readOnly"],false);
    // Its first prompts are the parent's; both the record and the chat itself say how many, also once reopened.
    assert_eq!((&side["side"]["inheritedTurns"],&side["snapshot"]["side"]["inheritedTurns"]),(&json!(1),&json!(1)));
    let child=side["snapshot"]["chatId"].as_str().unwrap();settle(&app,child).await;
    let config=app.state.chats().get(child).unwrap().config_json();assert_eq!((&config["model"],&config["thinkingLevel"]),(&json!("fake/slow"),&json!("high")));
    let(status,reopened)=call(&app.base,"POST",&route,Some(json!({"sideId":side["side"]["id"]}))).await;assert_eq!(status,200,"{reopened}");assert_eq!(reopened["snapshot"]["harnessId"],"fake-prompt-only");
    // It cannot enforce read-only, so a follow-up asks for it again, once.
    let before=app.state.chats().get(child).unwrap().items().len();send(&app,child,"and then?").await;settle(&app,child).await;
    let said=app.state.chats().get(child).unwrap().items()[before..].iter().filter(|item|item["kind"]=="assistant").map(|item|item.to_string()).collect::<String>();
    assert_eq!(said.matches(awui_harness::handoff::SIDE_READ_ONLY_LINE).count(),1,"{said}");
    // The parent's own harness still forks, on the picked model.
    let(status,own)=call(&app.base,"POST",&route,Some(json!({"question":"Cheaper?","harnessId":"fake","model":"fake/slow"}))).await;assert_eq!(status,201,"{own}");assert_eq!(own["side"]["contextMode"],"fork");assert_eq!(own["snapshot"]["config"]["model"],"fake/slow");
    // A refused pick is an error with nothing recorded, never an answer from another model.
    let(status,refused)=call(&app.base,"POST",&route,Some(json!({"question":"Gone?","model":"fake/gone"}))).await;assert_eq!(status,422,"{refused}");assert_eq!(refused["code"],"side_config_rejected");
    for (body,code) in [(json!({"question":"Q","harnessId":"nope"}),"unknown_harness"),(json!({"model":"fake/slow"}),"bad_side_body"),(json!({"question":"Q","model":7}),"invalid_request"),(json!({"question":"q".repeat(2001)}),"invalid_request")]{let(status,answer)=call(&app.base,"POST",&route,Some(body)).await;assert!(status>=400);assert_eq!(answer["code"],code,"{answer}");}
    let(_,listed)=call(&app.base,"GET",&route,None).await;assert_eq!(listed["sideChats"].as_array().unwrap().len(),2,"{listed}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_side_question_asked_while_the_parent_works_shows_only_the_question(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"base conversation").await;
    let(status,_)=call(&app.base,"POST",&format!("/api/chats/{id}/messages"),Some(json!({"text":"slow second"}))).await;assert_eq!(status,202);
    let(status,side)=call(&app.base,"POST",&format!("/api/chats/{id}/side"),Some(json!({"question":"and this one?"}))).await;assert_eq!(status,201,"{side}");assert_eq!(side["side"]["contextMode"],"seed");
    let child=side["snapshot"]["chatId"].as_str().unwrap();settle(&app,child).await;
    let items=app.state.chats().get(child).unwrap().items();let last=|kind:&str|items.iter().rfind(|item|item["kind"]==kind).unwrap()["text"].as_str().unwrap().to_owned();
    // The agent was sent the run in progress; the transcript shows what the person asked.
    let heard=last("assistant");assert!(heard.contains(awui_core::envelope::SNAPSHOT_BEGIN)&&heard.contains("slow second"),"{heard}");
    assert_eq!(last("user"),"and this one?");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_side_question_carries_its_pictures_and_pastes(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"base conversation").await;let route=format!("/api/chats/{id}/side");
    let png="iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let(status,paste)=call(&app.base,"POST",&format!("/api/chats/{id}/pastes"),Some(json!({"text":"line\n".repeat(1_233)}))).await;assert_eq!(status,201,"{paste}");
    // Another harness is seeded and the parent's own is forked: the question is the same in both.
    for (harness,mode) in [("fake","fork"),("fake-prompt-only","seed")]{
        let(status,side)=call(&app.base,"POST",&route,Some(json!({"question":"What is this?","harnessId":harness,"images":[{"mimeType":"image/png","data":png}],"attachments":[{"id":paste["id"]}]}))).await;assert_eq!(status,201,"{side}");
        assert_eq!((&side["side"]["contextMode"],&side["side"]["title"]),(&json!(mode),&json!("What is this?")));
        let child=side["snapshot"]["chatId"].as_str().unwrap();settle(&app,child).await;
        let items=app.state.chats().get(child).unwrap().items();let asked=items.iter().rfind(|item|item["kind"]=="user").unwrap();let text=asked["text"].as_str().unwrap();
        assert!(text.contains(&format!("[Pasted content is saved as {} (1,234 lines).",paste["path"].as_str().unwrap())),"{text}");
        // The picture is the side chat's own file, not the parent's, and the model sees it too.
        assert!(text.contains("What is this?")&&text.contains(&format!("/{child}/"))&&text.contains(".png."),"{text}");
        assert_eq!(asked["images"].as_array().map(Vec::len),Some(1),"{asked}");
    }
    for (body,code) in [(json!({"question":"Q","images":[{"mimeType":"image/jpeg","data":png}]}),"bad_image"),(json!({"question":"Q","attachments":[{"id":"nothing-here"}]}),"paste_gone"),(json!({"attachments":[{"id":paste["id"]}]}),"bad_side_body")]{let(status,answer)=call(&app.base,"POST",&route,Some(body)).await;assert!(status>=400);assert_eq!(answer["code"],code,"{answer}");}
    let(_,listed)=call(&app.base,"GET",&route,None).await;assert_eq!(listed["sideChats"].as_array().unwrap().len(),2,"{listed}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_side_question_is_read_only_forked_reopened_and_discarded(){
    let app=fixture(false).await;let source=chat(&app,"fake").await;let id=source["chatId"].as_str().unwrap();send(&app,id,"base conversation for a side question").await;
    let(status,side)=call(&app.base,"POST",&format!("/api/chats/{id}/side"),Some(json!({"question":"What changed?"}))).await;assert_eq!(status,201,"{side}");assert_eq!(side["readOnly"],true);assert_eq!(side["side"]["contextMode"],"fork");
    let child=side["snapshot"]["chatId"].as_str().unwrap();settle(&app,child).await;
    let(status,listed)=call(&app.base,"GET",&format!("/api/chats/{id}/side"),None).await;assert_eq!(status,200);assert_eq!(listed["sideChats"].as_array().unwrap().len(),1);
    let(status,reopened)=call(&app.base,"POST",&format!("/api/chats/{id}/side"),Some(json!({"sideId":side["side"]["id"]}))).await;assert_eq!(status,200,"{reopened}");assert_eq!(reopened["reused"],true);assert_eq!(reopened["snapshot"]["side"]["inheritedTurns"],1);assert_eq!(reopened["side"]["chatId"],child);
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
    let(status,confirmed)=call(&app.base,"POST",&format!("/api/chats/{id}/plans/confirm"),Some(json!({"planId":plan}))).await;assert_eq!(status,200,"{confirmed}");assert_eq!(confirmed["plan"]["status"],"running");
    // Confirmation returns before admission. The task id belongs to the saved plan once its worker starts.
    let deadline=Instant::now()+Duration::from_secs(5);
    loop {
        let (status,listed)=call(&app.base,"GET",&format!("/api/chats/{id}/plans"),None).await;
        assert_eq!(status,200,"{listed}");
        if listed["plan"]["status"]=="review" {
            assert!(listed["plan"]["taskIds"]["inspect"].is_string(),"{listed}");
            break;
        }
        assert!(Instant::now()<deadline,"plan did not reach review: {listed}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let other=chat(&app,"fake").await;let(status,_)=call(&app.base,"POST",&format!("/api/chats/{}/plans/confirm",other["chatId"].as_str().unwrap()),Some(json!({"planId":plan}))).await;assert_eq!(status,404);
    let source=chat(&app,"fake-brief").await;let parent=source["chatId"].as_str().unwrap();send(&app,parent,"parent of a prompt-only side").await;
    let(status,side)=call(&app.base,"POST",&format!("/api/chats/{parent}/side"),Some(json!({"question":"Can you read this without writing?"}))).await;assert_eq!(status,201,"{side}");assert_eq!(side["side"]["contextMode"],"brief");assert_eq!(side["readOnly"],true);
    let deadline=Instant::now()+Duration::from_secs(4);loop{let tasks=app.state.orchestration().unwrap().tasks_json(&app.state.chats().get(id).unwrap()).await;if tasks.first().is_some_and(|task|task["state"]=="result_available"){break;}assert!(Instant::now()<deadline,"worker did not settle: {tasks:?}");tokio::time::sleep(Duration::from_millis(25)).await;}
}

async fn until(what:&str,mut done:impl FnMut()->bool){let deadline=Instant::now()+Duration::from_secs(15);while !done(){assert!(Instant::now()<deadline,"timed out: {what}");tokio::time::sleep(Duration::from_millis(10)).await;}}
fn now()->i64{std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as i64}
fn prompts(app:&App,id:&str)->Vec<String>{app.state.chats().get(id).unwrap().items().iter().filter(|item|item["kind"]=="user").filter_map(|item|item["text"].as_str().map(str::to_string)).collect()}
async fn chain(app:&App,id:&str,steps:Value,resume:bool)->(u16,Value){call(&app.base,"PUT",&format!("/api/chats/{id}/chain"),Some(json!({"steps":steps,"resume":resume}))).await}
fn other(app:&App)->Option<Arc<awui_harness::chats::Chat>>{app.state.chats().list().into_iter().find(|chat|chat.harness_id=="fake-b")}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_chain_runs_step_by_step_and_waits_after_a_stop(){
    let app=fixture(false).await;let made=chat(&app,"fake").await;let id=made["chatId"].as_str().unwrap();
    let(status,set)=chain(&app,id,json!([{"kind":"send","text":"step one"},{"kind":"send","text":"step two"}]),false).await;assert_eq!(status,200,"{set}");
    assert!(set["chain"].as_array().unwrap().iter().all(|step|step["id"].is_string()));
    until("both steps",||prompts(&app,id)==["step one","step two"]).await;settle(&app,id).await;
    let live=app.state.chats().get(id).unwrap();assert_eq!(live.chain(),(vec![],None));
    let(status,_)=call(&app.base,"POST",&format!("/api/chats/{id}/messages"),Some(json!({"text":"slow run"}))).await;assert_eq!(status,202);
    until("running",||live.status()==Status::Running).await;
    chain(&app,id,json!([{"kind":"send","text":"after it"}]),false).await;
    call(&app.base,"POST",&format!("/api/chats/{id}/abort"),Some(json!({}))).await;settle(&app,id).await;tokio::time::sleep(Duration::from_millis(100)).await;
    let(left,paused)=live.chain();assert_eq!((left.len(),paused.as_deref()),(1,Some("Stopped")));assert_eq!(prompts(&app,id).len(),3);
    chain(&app,id,json!([{"kind":"send","text":"after it"}]),true).await;
    until("resumed",||prompts(&app,id).last().is_some_and(|text|text=="after it")).await;settle(&app,id).await;assert_eq!(live.chain(),(vec![],None));
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_chain_hands_off_with_its_rest_even_while_the_source_is_limited(){
    let app=fixture(false).await;let made=chat(&app,"fake").await;let id=made["chatId"].as_str().unwrap();
    app.state.limits().report(&json!({"id":"fake-acct","source":"Fake","provider":"Fake","windows":[],"limited":true,"at":now()}));
    send(&app,id,"the work so far").await;
    chain(&app,id,json!([{"kind":"send","text":"waits"}]),false).await;let live=app.state.chats().get(id).unwrap();
    until("the limit holds a send",||live.chain().1.is_some()).await;
    assert_eq!(live.chain().1.as_deref(),Some("The provider is limited (fake-acct); queued work waits until expiry or manual Continue"));
    assert_eq!((live.chain().0.len(),prompts(&app,id)),(1,vec!["the work so far".to_string()]));assert_eq!(live.snapshot()["limitedAccounts"],json!(["fake-acct"]));
    chain(&app,id,json!([{"kind":"handoff","harness":"fake-b","prompt":"carry on"},{"kind":"send","text":"then this"}]),false).await;
    until("the rest ran there",||other(&app).is_some_and(|moved|prompts(&app,&moved.chat_id).ends_with(&["carry on".into(),"then this".into()]))).await;
    assert_eq!(live.chain(),(vec![],None));let moved=other(&app).unwrap();
    until("the notice",||live.items().iter().any(|item|item["text"]=="Continued in Fake B"&&item["chatId"]==*moved.chat_id)).await;
    // The limit's own end lets a held send go on.
    chain(&app,id,json!([{"kind":"send","text":"at last"}]),false).await;until("held again",||live.chain().1.is_some()).await;
    app.state.limits().report(&json!({"id":"fake-acct","source":"Fake","provider":"Fake","windows":[],"limited":false,"at":now()+1}));
    live.set_limited(vec![]);chain(&app,id,json!([{"kind":"send","text":"at last"}]),false).await;
    until("sent",||prompts(&app,id).last().is_some_and(|text|text=="at last")).await;
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_chain_refuses_what_it_cannot_run(){
    let app=fixture(false).await;let made=chat(&app,"fake").await;let id=made["chatId"].as_str().unwrap();
    for (steps,expected) in [(json!([{"kind":"handoff","harness":"fake"}]),400),(json!([{"kind":"handoff","harness":"nope"}]),404),(json!([{"kind":"send","text":"  "}]),400),(json!([{"text":"no kind"}]),400),(Value::Array((0..11).map(|n|json!({"kind":"send","text":format!("s{n}")})).collect()),400)]{
        let(status,body)=chain(&app,id,steps,false).await;assert_eq!(status,expected,"{body}");
    }
}
