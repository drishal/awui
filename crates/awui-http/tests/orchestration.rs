//! HTTP integration for orchestration against a separately bound loopback server.
//! The fake sees and records only its synthetic launch token; tests can then prove the
//! same token binds its calls and its parent. No user's actual harness session is opened.

use std::{io::{Read,Write},net::TcpStream,path::PathBuf,sync::{Arc,Mutex},time::{Duration,Instant}};
use awui_harness::{chats::{Chat,Chats},fake::FakeAdapter,types::Adapter};
use awui_http::{app::{AppOptions,build_app},boards::Board,invites::InviteStore,orchestration::OrchestrationService};
use serde_json::{Value,json};

struct App { base:String, root:PathBuf, handle:tokio::task::JoinHandle<()>, parent:Arc<Chat>, credentials:Arc<Mutex<Vec<Vec<(String,String)>>>> }
impl Drop for App {fn drop(&mut self){self.handle.abort();let _=std::fs::remove_dir_all(&self.root);}}
async fn start() -> App {
    let root=std::env::temp_dir().join(format!("awui-o3b-route-{}",rand::random::<u64>()));std::fs::create_dir_all(&root).unwrap();
    let env=awui_core::config::Env::from_pairs(&[("HOST","127.0.0.1"),("PORT","0"),("HOME",root.to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),("AWUI_HARNESSES","fake"),("AWUI_HERDR","0")]);
    let config=awui_core::config::load_config(&env,None).unwrap();
    let credentials=Arc::new(Mutex::new(Vec::new()));let mut fake=FakeAdapter::default();fake.credential_recorder=Some(credentials.clone());let adapter:Arc<dyn Adapter>=Arc::new(fake);
    let chats=Arc::new(Chats::new());chats.set_self();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let port=listener.local_addr().unwrap().port();
    let orch=OrchestrationService::open(chats.clone(),vec![adapter.clone()],&config.state_dir,port,Arc::new(||(Default::default(),Vec::new())),Arc::new(|_|{})).await.unwrap();
    let (workspaces,_)=awui_core::workspaces::Workspaces::create(&[root.clone()],root.clone()).await;let runner=||awui_core::github::Runner::new("gh","git");
    let options=AppOptions {config:config.clone(),web:Default::default(),secret:vec![1;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(awui_http::terminal::Terminals::new()),workspaces:Arc::new(workspaces),chats:chats.clone(),harnesses:vec![adapter.status()],adapters:vec![adapter.clone()],github:runner(),trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("pr-stacks.json"))),orchestration:Some(orch),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};
    let (router,_state)=build_app(options,InviteStore::open(None),Board::open(None),awui_core::saved_prompts::SavedPrompts::open(None));
    let handle=tokio::spawn(async move {let _=axum::serve(listener,router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await;});
    let parent=chats.create(adapter.as_ref(),awui_core::workspaces::WorkspaceInfo {id:"project".into(),path:root.to_string_lossy().into(),name:"root".into(),direnv:None});
    App {base:format!("http://127.0.0.1:{port}"),root,handle,parent,credentials}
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
    assert_eq!(status,200,"{tools}");assert_eq!(tools["tools"].as_array().unwrap().len(),26);assert!(tools["tools"].as_array().unwrap().iter().any(|tool|tool["name"]=="delegate_task"&&tool["parameters"]["type"]=="object"));
    let (status,begin)=call(&app,&token,"delegate_task",json!({"brief":"child"})).await;
    assert_eq!(status,200,"{begin}");let task=begin["data"]["id"].as_str().unwrap().to_string();
    task_done(&app).await;
    let prompts=app.parent.items().into_iter().filter(|item|item["kind"]=="user"&&item["text"].as_str().unwrap_or("").contains("Echo: child")).count();
    assert_eq!(prompts,1,"one report must reach the parent's normal prompt path: {:?}",app.parent.items());
    let (_,rows)=request(&app,"GET",&format!("/api/chats/{}/tasks",app.parent.chat_id),None,false,None).await;
    let shown=rows["tasks"].as_array().unwrap();assert!(shown.iter().any(|row|row["id"].as_str()==Some(task.as_str())),"{rows}");
    let invisible=app.credentials.lock().unwrap().len();assert!(invisible>=2);
    let (_,read)=call(&app,&token,"thread_read",json!({"taskId":task,"offset":0,"limit":8})).await;assert_eq!(read["ok"],true,"{read}");assert_eq!(read["data"]["nextOffset"],8);
    std::fs::remove_dir_all(app.root.clone()).unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn streamable_mcp_uses_bearer_auth_and_returns_its_catalogue() {
    let app=start().await;let token=token(&app);
    let (status,out)=request(&app,"POST","/api/orchestration/mcp",Some(json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}})),true,Some(&token)).await;
    assert_eq!(status,200,"{out}");assert_eq!(out["result"]["tools"].as_array().unwrap().len(),26);
    let (status,_notification)=request(&app,"POST","/api/orchestration/mcp",Some(json!({"jsonrpc":"2.0","method":"notifications/initialized"})),true,Some(&token)).await;assert_eq!(status,202);
    let (status,wrong)=request(&app,"POST","/api/orchestration/mcp",Some(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})),true,Some("bad")).await;assert_eq!(status,401);assert_eq!(wrong["code"],"bad_orch_token");
    std::fs::remove_dir_all(app.root.clone()).unwrap();
}
