//! HTTP integration for orchestration against a separately bound loopback server.
//! The fake sees and records only its synthetic launch token; tests can then prove the
//! same token binds its calls and its parent. No user's actual harness session is opened.

use std::{io::{Read,Write},net::TcpStream,path::PathBuf,sync::{Arc,Mutex},time::{Duration,Instant}};
use awui_harness::{chats::{Chat,Chats},fake::FakeAdapter,types::Adapter};
use awui_http::{app::{AppOptions,build_app},boards::Board,invites::InviteStore,orchestration::OrchestrationService};
use serde_json::{Value,json};

struct App { chats:Arc<Chats>, state: awui_http::app::AppState, base:String, root:PathBuf, handle:tokio::task::JoinHandle<()>, parent:Arc<Chat>, credentials:Arc<Mutex<Vec<Vec<(String,String)>>>> }
impl Drop for App {fn drop(&mut self){self.handle.abort();let _=std::fs::remove_dir_all(&self.root);}}
async fn start() -> App {
    let root=std::env::temp_dir().join(format!("awui-o3b-route-{}",rand::random::<u64>()));std::fs::create_dir_all(&root).unwrap();
    let env=awui_core::config::Env::from_pairs(&[("HOST","127.0.0.1"),("PORT","0"),("HOME",root.to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),("AWUI_HARNESSES","fake"),("AWUI_HERDR","0")]);
    let config=awui_core::config::load_config(&env,None).unwrap();
    let credentials=Arc::new(Mutex::new(Vec::new()));let mut fake=FakeAdapter::default();fake.credential_recorder=Some(credentials.clone());let adapter:Arc<dyn Adapter>=Arc::new(fake);
    let chats=Arc::new(Chats::new());chats.set_self();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let port=listener.local_addr().unwrap().port();
    let adapters: Vec<Arc<dyn Adapter>>=vec![adapter.clone(),Arc::new(FakeAdapter::new(Some("fake-b"),Some("Fake B")))];
    let orch=OrchestrationService::open(chats.clone(),adapters.clone(),&config.state_dir,port,Arc::new(||(Default::default(),Vec::new())),Arc::new(|_|{})).await.unwrap();
    let (workspaces,_)=awui_core::workspaces::Workspaces::create(&[root.clone()],root.clone()).await;let runner=||awui_core::github::Runner::new("gh","git");
    let options=AppOptions {config:config.clone(),web:Default::default(),secret:vec![1;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(awui_http::terminal::Terminals::new()),workspaces:Arc::new(workspaces),chats:chats.clone(),harnesses:adapters.iter().map(|a|a.status()).collect(),adapters,github:runner(),trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("pr-stacks.json"))),orchestration:Some(orch),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};
    let board=Board::open(None);
    let (router,state)=build_app(options,InviteStore::open(None),board,awui_core::saved_prompts::SavedPrompts::open(None));
    let handle=tokio::spawn(async move {let _=axum::serve(listener,router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await;});
    let parent=chats.create(adapter.as_ref(),awui_core::workspaces::WorkspaceInfo {id:"project".into(),path:root.to_string_lossy().into(),name:"root".into(),direnv:None});
    App {chats,state,base:format!("http://127.0.0.1:{port}"),root,handle,parent,credentials}
}
async fn request(app:&App,method:&str,path:&str,body:Option<Value>,bearer:bool,token:Option<&str>)->(u16,Value){
    let base=app.base.clone();let method=method.to_string();let path=path.to_string();let token=token.map(str::to_string);
    tokio::task::spawn_blocking(move||{
        let mut tcp=TcpStream::connect(base.strip_prefix("http://").unwrap()).unwrap();tcp.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        let data=body.map_or(String::new(),|body|body.to_string());let credential=token.map_or(String::new(),|token|if bearer{format!("authorization: Bearer {token}\r\n")}else{format!("x-awui-orch-token: {token}\r\n")});
        write!(tcp,"{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{credential}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();
        let mut response=String::new();tcp.read_to_string(&mut response).unwrap();let first=response.lines().next().unwrap_or("").to_string();let status=first.split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
        (status,serde_json::from_str(response.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or(Value::Null))
    }).await.unwrap()
}
async fn call(app:&App,token:&str,tool:&str,args:Value)->(u16,Value){request(app,"POST","/api/orchestration/call",Some(json!({"tool":tool,"args":args})),false,Some(token)).await}
fn token(app:&App)->String{
    let token=app.credentials.lock().unwrap().iter().flatten().find_map(|(name,value)|(name=="AWUI_ORCH_TOKEN").then(||value.clone())).expect("synthetic fake launch token");
    assert_eq!(app.parent.orchestration_token().as_deref(),Some(token.as_str()));token
}
/// The newest child's own token. The server also opens bare children for itself (a model list), which carry none.
fn worker_token(app:&App)->String{
    app.credentials.lock().unwrap().iter().rev().flatten().find_map(|(name,value)|(name=="AWUI_ORCH_TOKEN").then(||value.clone())).expect("worker token")
}
async fn task_done(app:&App)->Value{
    let deadline=Instant::now()+Duration::from_secs(10);
    loop {
        let rows=app.parent.snapshot()["delegated"].clone();
        if rows.as_array().is_some_and(|rows|rows.first().is_some_and(|row|row["state"]=="result_available")){return rows}
        assert!(Instant::now()<deadline,"worker did not complete: {rows}");tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_live_token_delegates_settles_and_wakes_the_parent_once() {
    let app=start().await;let token=token(&app);
    let (status,wrong)=call(&app,"wrong","delegate_task",json!({"brief":"child"})).await;
    assert_eq!(status,401);assert_eq!(wrong["code"],"bad_orch_token");assert!(!wrong.to_string().contains(&token));
    let (status,tools)=request(&app,"GET","/api/orchestration/tools",None,false,Some(&token)).await;
    assert_eq!(status,200,"{tools}");assert_eq!(tools["tools"].as_array().unwrap().len(),23);assert!(tools["tools"].as_array().unwrap().iter().any(|tool|tool["name"]=="delegate_task"&&tool["parameters"]["type"]=="object"));
    let (status,begin)=call(&app,&token,"delegate_task",json!({"brief":"child"})).await;
    assert_eq!(status,200,"{begin}");let task=begin["data"]["id"].as_str().unwrap().to_string();
    task_done(&app).await;
    // The report is recorded first and prompted after, so the wait is for the prompt itself.
    let reports=||app.parent.items().into_iter().filter(|item|item["kind"]=="user"&&item["text"].as_str().unwrap_or("").contains("Echo: child")).count();
    let deadline=Instant::now()+Duration::from_secs(10);
    while reports()==0&&Instant::now()<deadline{tokio::time::sleep(Duration::from_millis(10)).await}
    assert_eq!(reports(),1,"one report must reach the parent's normal prompt path: {:?}",app.parent.items());
    let (_,rows)=request(&app,"GET",&format!("/api/chats/{}/tasks",app.parent.chat_id),None,false,None).await;
    let shown=rows["tasks"].as_array().unwrap();assert!(shown.iter().any(|row|row["id"].as_str()==Some(task.as_str())),"{rows}");
    let invisible=app.credentials.lock().unwrap().len();assert!(invisible>=2);
    let (_,read)=call(&app,&token,"thread_read",json!({"taskId":task,"offset":0,"limit":8})).await;assert_eq!(read["ok"],true,"{read}");assert_eq!(read["data"]["nextOffset"],8);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn streamable_mcp_uses_bearer_auth_and_returns_its_catalogue() {
    let app=start().await;let token=token(&app);
    let (status,out)=request(&app,"POST","/api/orchestration/mcp",Some(json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}})),true,Some(&token)).await;
    assert_eq!(status,200,"{out}");assert_eq!(out["result"]["tools"].as_array().unwrap().len(),23);
    let (status,_notification)=request(&app,"POST","/api/orchestration/mcp",Some(json!({"jsonrpc":"2.0","method":"notifications/initialized"})),true,Some(&token)).await;assert_eq!(status,202);
    let (status,wrong)=request(&app,"POST","/api/orchestration/mcp",Some(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})),true,Some("bad")).await;assert_eq!(status,401);assert_eq!(wrong["code"],"bad_orch_token");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn local_decision_answers_persist_before_the_question_closes(){
    let app=start().await;let parent=token(&app);
    let (status,started)=call(&app,&parent,"delegate_task",json!({"brief":"ask before making the choice"})).await;assert_eq!(status,200,"{started}");
    let worker=worker_token(&app);
    assert_ne!(worker,parent,"each worker has its own scoped token");
    let (status,pending)=call(&app,&worker,"request_decision",json!({"question":"Which approach?","kind":"select","options":["Expand","Big bang"],"decisionId":"choice","waitMs":0})).await;
    assert_eq!(status,200,"{pending}");
    let id=pending["data"]["gateRequest"]["id"].as_str().unwrap().to_string();
    let (_,tasks)=request(&app,"GET",&format!("/api/chats/{}/tasks",app.parent.chat_id),None,false,None).await;
    let child=tasks["tasks"].as_array().unwrap().iter().find(|task|task["id"]==started["data"]["id"]).unwrap()["childChatId"].as_str().unwrap().to_string();
    let (_,chat)=request(&app,"GET",&format!("/api/chats/{child}"),None,false,None).await;
    let choice=chat["items"].as_array().unwrap().iter().find(|item|item["kind"]=="request"&&item["request"]["id"]==id).unwrap()["request"]["options"][0].as_str().unwrap().to_string();
    let (status,_)=request(&app,"POST",&format!("/api/chats/{child}/requests/{id}"),Some(json!({"answer":{"kind":"select","value":choice}})),false,None).await;
    assert_eq!(status,200);
    let recorded:Value=serde_json::from_str(&std::fs::read_to_string(app.root.join("state/orchestration/decisions.json")).unwrap()).unwrap();
    assert_eq!(recorded["decisions"][0]["state"],"answered");
    let (status,retry)=call(&app,&worker,"request_decision",json!({"question":"Which approach?","decisionId":"choice"})).await;
    assert_eq!(status,200,"{retry}");assert_eq!(retry["data"]["state"],"answered");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn resident_agent_resumes_one_hidden_ordinary_chat_per_name() {
    let app=start().await;let token=token(&app);
    // First use creates the once-only chat: a fresh hidden ordinary chat on the caller's
    // harness, named by a real native session id rather than an invented one.
    let (status,first)=call(&app,&token,"resident_agent",json!({"name":"watcher","prompt":"Inspect the parser"})).await;
    assert_eq!(status,200,"{first}");
    let native=first["data"]["nativeId"].as_str().unwrap_or("").to_string();
    assert!(native.starts_with("fake:")&&native.len()>"fake:".len(),"{first}");
    // The same engine dispatch answers the store-backed listing with the same identity.
    let (status,list)=call(&app,&token,"resident_agent",json!({})).await;
    assert_eq!(status,200,"{list}");
    assert!(list["data"]["residents"].as_array().is_some_and(|rows|rows.iter().any(|row|row["name"]=="watcher"&&row["nativeId"]==native)),"{list}");
    assert_ne!(Some(native.as_str()),app.parent.session_id().as_deref());
    let resident=app.chats.live_for("fake",native.strip_prefix("fake:").unwrap()).unwrap();
    assert!(resident.is_hidden());
    tokio::time::timeout(Duration::from_secs(5),async {
        while resident.status().is_busy(){tokio::time::sleep(Duration::from_millis(10)).await;}
    }).await.unwrap();
    // Second use resumes the same session, never a second writer per call.
    let (status,again)=call(&app,&token,"resident_agent",json!({"name":"watcher","prompt":"Continue"})).await;
    assert_eq!(status,200,"{again}");
    assert_eq!(again["data"]["nativeId"],native);
    // The store persists the binding: a fresh engine reads the same record back.
    let store=std::fs::read_to_string(app.root.join("state/orchestration/residents.json")).unwrap_or_default();
    assert!(store.contains("watcher")&&store.contains(&native),"{store}");
}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn decision_denial_has_a_reason_and_leaves_a_refused_card_pending(){
    let app=start().await;let parent=token(&app);
    let (status,started)=call(&app,&parent,"delegate_task",json!({"brief":"ask before making the choice"})).await;assert_eq!(status,200,"{started}");
    let worker=worker_token(&app);
    let (_,pending)=call(&app,&worker,"request_decision",json!({"question":"Rewrite the parser?","decisionId":"choice","waitMs":0})).await;
    let id=pending["data"]["gateRequest"]["id"].as_str().unwrap().to_string();
    let (_,tasks)=request(&app,"GET",&format!("/api/chats/{}/tasks",app.parent.chat_id),None,false,None).await;
    let child=tasks["tasks"].as_array().unwrap().iter().find(|task|task["id"]==started["data"]["id"]).unwrap_or_else(||panic!("{started} is not in {tasks}"))["childChatId"].as_str().unwrap().to_string();
    let (bad,_)=request(&app,"POST",&format!("/api/chats/{child}/requests/{id}"),Some(json!({"answer":{"kind":"confirm","confirmed":false}})),false,None).await;
    assert_eq!(bad,400);
    let (status,_)=request(&app,"POST",&format!("/api/chats/{child}/requests/{id}"),Some(json!({"answer":{"kind":"confirm","confirmed":false},"denialReason":"Keep the existing assertion and explain why."})),false,None).await;
    assert_eq!(status,200);
    let (status,retry)=call(&app,&worker,"request_decision",json!({"question":"Rewrite the parser?","decisionId":"choice"})).await;
    assert_eq!(status,200,"{retry}");assert_eq!(retry["data"]["decision"]["denialReason"],"Keep the existing assertion and explain why.");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_wait_reads_the_result_before_its_deadline_without_a_second_prompt() {
    let app=start().await;
    let token=token(&app);
    let (_,begin)=call(&app,&token,"delegate_task",json!({"brief":"child"})).await;
    let id=&begin["data"]["taskId"];
    assert!(id.is_string() && id==&begin["data"]["id"],"{begin}");
    let (_,answer)=tokio::time::timeout(Duration::from_secs(6),
        call(&app,&token,"thread_wait",json!({"taskIds":[id],"waitMs":12000})))
        .await.expect("the watcher must be able to settle a child while its parent waits");
    let task=&answer["data"]["tasks"][0];
    assert_eq!(task["id"],*id,"{answer}");
    assert_eq!(task["outcome"],"done","{answer}");
    tokio::time::sleep(Duration::from_millis(awui_orchestrate::wake::WAKE_COALESCE_MS as u64+500)).await;
    assert!(!app.parent.items().iter().any(|item|item["kind"]=="user"),"{:?}",app.parent.items());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_scoped_worker_cannot_approve_a_write_outside_its_assignment() {
    let app=start().await;
    let (_,begin)=call(&app,&token(&app),"delegate_task",json!({"brief":"unsafe","writeScope":["src/**"]})).await;
    assert_eq!(begin["ok"],true,"{begin}");
    let rows=task_done(&app).await;
    assert_eq!(rows[0]["scope"]["blocked"],1,"{rows}");
    assert!(!app.root.join("unsafe-outside.ts").exists());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_confirmed_plan_runs_in_order_and_honours_cancellation() {
    for cancel in [false,true] {
        let app=start().await;
        let token=token(&app);
        let (_,saved)=call(&app,&token,"plan_workers",json!({"action":"save","title":"Inventory","maxParallel":1,
            "tasks":[{"id":"inspect","prompt":"inspect the inventory carefully"},{"id":"report","prompt":"report","dependsOn":["inspect"]}]})).await;
        let id=&saved["data"]["planId"];
        let (_,confirmed)=call(&app,&token,"plan_workers",json!({"action":"confirm","planId":id})).await;
        assert_eq!(confirmed["data"]["state"],"running","{saved} {confirmed}");
        let deadline=Instant::now()+Duration::from_secs(10);
        let mut cancelled=false;
        loop {
            let rows=app.parent.snapshot()["delegated"].clone();
            let tasks=rows.as_array().map(Vec::as_slice).unwrap_or_default();
            assert!(Instant::now()<deadline,"plan did not settle: {rows}");
            if cancel && !cancelled && !tasks.is_empty() {
                let (_,reply)=call(&app,&token,"plan_workers",json!({"action":"cancel","planId":id})).await;
                assert_eq!(reply["data"]["state"],"cancelled","{reply}");
                cancelled=true;
            }
            if tasks.len()==(if cancel {1} else {2}) && tasks.iter().all(|task|task["outcome"]=="done") { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        if cancel {
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert_eq!(app.parent.snapshot()["delegated"].as_array().unwrap().len(),1);
        }
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn reading_a_finished_task_by_status_or_cancel_suppresses_its_report() {
    for tool in ["task_status","task_cancel"] {
        let app=start().await;
        let token=token(&app);
        let (_,begin)=call(&app,&token,"delegate_task",json!({"brief":"child"})).await;
        task_done(&app).await;
        let (_,answer)=call(&app,&token,tool,json!({"taskId":begin["data"]["taskId"]})).await;
        let task=if tool=="task_status" {&answer["data"]["tasks"][0]} else {&answer["data"]["task"]};
        assert_eq!(task["outcome"],"done","{answer}");
        tokio::time::sleep(Duration::from_millis(awui_orchestrate::wake::WAKE_COALESCE_MS as u64+500)).await;
        assert!(!app.parent.items().iter().any(|item|item["kind"]=="user"),"{tool}: {:?}",app.parent.items());
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_parent_lists_and_launches_a_second_harness_by_bot_or_model() {
    let app=start().await;
    let token=token(&app);
    let bot=app.state.boards().create_bot("Reviewer","fake-b",json!({"model":"fake/echo","instructions":"Check the parser."}).as_object().unwrap()).unwrap();
    let (_,listing)=call(&app,&token,"list_profiles",json!({})).await;
    assert_eq!(listing["data"]["harnesses"].as_array().unwrap().len(),2);
    assert!(listing["text"].as_str().unwrap().contains("fake/echo"));
    assert!(!listing.to_string().contains("Check the parser."));
    for args in [json!({"brief":"Review","profile":bot.id}),json!({"brief":"Review","harness":"fake-b","model":"echo"})] {
        let (status,start)=call(&app,&token,"delegate_task",args.clone()).await;
        assert_eq!(status,200,"{start}");
        assert_eq!(start["data"]["harnessId"],"fake-b");
        assert_eq!(start["data"]["model"],"fake/echo");
        let child=app.chats.get(start["data"]["childChatId"].as_str().unwrap()).unwrap();
        assert_eq!(child.harness_id,"fake-b");
        assert_eq!(child.bot_identity().map(|b|b.0),args["profile"].as_str().map(str::to_owned));
        assert_eq!(json!(child.items()).to_string().contains("Check the parser."),args.get("profile").is_some());
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_permission_or_question_ends_the_wait_and_links_the_child_once() {
    for brief in ["ask","quiz"] {
        let app=start().await;
        let token=token(&app);
        let (_,start)=call(&app,&token,"delegate_task",json!({"brief":brief})).await;
        let id=&start["data"]["taskId"];
        let (_,wait)=call(&app,&token,"thread_wait",json!({"taskIds":[id],"waitMs":4000})).await;
        assert_eq!(wait["data"]["pendingRequest"]["taskId"],*id,"{wait}");
        let child=app.chats.get(start["data"]["childChatId"].as_str().unwrap()).unwrap();
        assert_eq!(child.pending_requests().len(),1);
        assert_eq!(app.parent.items().iter().filter(|item|item["kind"]=="notice"&&item["chatId"]==child.chat_id).count(),1);
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_quota_rejection_is_a_failure_even_when_the_worker_returns_to_idle() {
    use awui_harness::types::{HarnessEvent, NoticeLevel};
    let app=start().await;
    let token=token(&app);
    let (_,start)=call(&app,&token,"delegate_task",json!({"brief":"slow","notify":"none"})).await;
    let child=app.chats.get(start["data"]["childChatId"].as_str().unwrap()).unwrap();
    child.publish_orchestration_event(HarnessEvent::Notice {level:NoticeLevel::Error,text:"Claude usage limit reached until tomorrow".into()});
    let (_,wait)=call(&app,&token,"thread_wait",json!({"taskIds":[start["data"]["taskId"]],"waitMs":15000})).await;
    assert_eq!(wait["data"]["tasks"][0]["outcome"],"failed","{wait}");
}
