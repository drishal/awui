//! Bot memory over the real router: row ops, persistence, secret refusal and cards.
use std::{net::SocketAddr,sync::{Arc,Mutex},time::{Duration,Instant}};
use awui_harness::{chats::Chats,fake::FakeAdapter,types::Adapter};
use awui_http::{app::{AppOptions,AppState,build_app},boards::Board,invites::InviteStore,orchestration::OrchestrationService};
use serde_json::{Value,json};
use ureq::RequestExt as _;

async fn app()->(axum::Router,AppState,Arc<Mutex<Vec<Vec<(String,String)>>>>){
    let root=std::env::temp_dir().join(format!("awui-memory-http-{}",rand::random::<u64>()));std::fs::create_dir_all(&root).unwrap();
    let env=awui_core::config::Env::from_pairs(&[("HOME",root.to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",root.to_str().unwrap()),("AWUI_HERDR","0"),("AWUI_FAKE_DELAY_MS","0")]);
    let config=awui_core::config::load_config(&env,None).unwrap();
    let chats=Arc::new(Chats::new());chats.set_self();let credentials=Arc::new(Mutex::new(Vec::new()));let mut fake=FakeAdapter::default();fake.credential_recorder=Some(credentials.clone());let adapter:Arc<dyn Adapter>=Arc::new(fake);
    let orchestration=futures_open(chats.clone(),adapter.clone(),&root).await;
    let (workspaces,_)=awui_core::workspaces::Workspaces::create(&[root.clone()],root.clone()).await;let runner=||awui_core::github::Runner::new("gh","git");
    let options=AppOptions {config:config.clone(),web:Default::default(),secret:vec![1;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(awui_http::terminal::Terminals::new()),workspaces:Arc::new(workspaces),chats,harnesses:vec![adapter.status()],adapters:vec![adapter],github:runner(),trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&root.join("stacks.json"))),orchestration:Some(orchestration),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};
    let board=Board::open(Some(root.join("boards.json")));
    let (router,state)=build_app(options,InviteStore::open(None),board,awui_core::saved_prompts::SavedPrompts::open(None));(router,state,credentials)
}
async fn futures_open(chats:Arc<Chats>,adapter:Arc<dyn Adapter>,root:&std::path::Path)->OrchestrationService { OrchestrationService::open(chats,vec![adapter],root,5098,Arc::new(||(Default::default(),Vec::new())),Arc::new(|_|{})).await.unwrap() }
struct TestServer { base:String, root:String, handle:tokio::task::JoinHandle<()> }
impl TestServer {fn ws(&self)->awui_core::workspaces::WorkspaceInfo {awui_core::workspaces::WorkspaceInfo {id:"project".into(),path:self.root.clone(),name:"project".into(),direnv:None}}}
impl Drop for TestServer {fn drop(&mut self){self.handle.abort();let _=std::fs::remove_dir_all(&self.root);}}
async fn serve(app:axum::Router)->TestServer {
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let base=format!("http://{}",listener.local_addr().unwrap());
    let handle=tokio::spawn(async move{let _=axum::serve(listener,app.into_make_service_with_connect_info::<SocketAddr>()).await;});
    TestServer {base,root:std::env::temp_dir().join(format!("awui-memory-chat-{}",rand::random::<u64>())).to_string_lossy().into(),handle}
}
async fn request_auth(server:&TestServer,method:&str,path:&str,body:Option<Value>,token:Option<&str>)->Result<(u16,Value),String>{
    let base=server.base.clone();let method=method.to_string();let path=path.to_string();let token=token.map(str::to_string);
    tokio::task::spawn_blocking(move||{
        let agent=ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();let mut request=ureq::http::Request::builder().method(ureq::http::Method::from_bytes(method.as_bytes()).map_err(|error|error.to_string())?).uri(format!("{base}{path}")).header("Content-Type","application/json");
        if let Some(token)=token {request=request.header("x-awui-orch-token",token);}
        let payload=body.unwrap_or(json!({})).to_string();let response=agent.run(request.body(payload).map_err(|error|error.to_string())?).map_err(|error|error.to_string())?;
        let status=response.status().as_u16();let text=response.into_body().read_to_string().map_err(|error|error.to_string())?;
        Ok((status,serde_json::from_str(&text).unwrap_or(json!({"transport":text}))))
    }).await.map_err(|error|error.to_string())?
}
async fn call(server:&TestServer,method:&str,path:&str,body:Option<Value>)->(u16,Value){request_auth(server,method,path,body,None).await.unwrap()}
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn memory_rows_and_undo_survive_their_own_files(){
    let (app,state,_credentials)=app().await;let server=serve(app).await;let board=state.boards();board.create_bot("Atlas","fake",&serde_json::Map::new()).unwrap();let id=&board.bots()[0].id;
    assert_eq!(call(&server,"GET",&format!("/api/bots/{id}/memory"),None).await.0,200);
    let (status,_)=call(&server,"PUT",&format!("/api/bots/{id}/memory"),Some(json!({"rules":["Cite the failing test first."],"preferences":[],"worklog":[]}))).await;assert_eq!(status,200);
    let (_,pinned)=call(&server,"POST",&format!("/api/bots/{id}/memory/rows"),Some(json!({"op":"add","kind":"preference","text":"Short answers."}))).await;
    assert!(pinned["change"]["id"].is_string());
    let (_,changes)=call(&server,"GET",&format!("/api/bots/{id}/memory/changes"),None).await;
    let change=changes["changes"][0]["id"].as_str().unwrap();
    assert_eq!(call(&server,"POST",&format!("/api/bots/{id}/memory/changes/{change}/undo"),None).await.0,200);
    assert_eq!(call(&server,"POST",&format!("/api/bots/{id}/memory/changes/{change}/undo"),None).await.0,400);
}
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_secret_is_never_persisted(){
    let (app,state,_credentials)=app().await;let server=serve(app).await;let board=state.boards();board.create_bot("Atlas","fake",&serde_json::Map::new()).unwrap();let id=&board.bots()[0].id;
    let (status,body)=call(&server,"PUT",&format!("/api/bots/{id}/memory"),Some(json!({"rules":["api-key: sk-abcdef123456"],"preferences":[],"worklog":[]}))).await;
    assert_eq!(status,422,"{body}");assert_eq!(body["code"],"secret_refused");assert!(body.to_string().contains("keychain"));assert!(board.memory().get(id).await.rules.is_empty());
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn an_accepted_proposal_becomes_a_row_and_one_undo(){
    let (app,state,credentials)=app().await;let server=serve(app).await;let board=state.boards();
    let bot=board.create_bot("Atlas","fake",&serde_json::Map::new()).unwrap();
    let adapter=state.adapters()[0].clone();let chat=state.chats().create(adapter.as_ref(),server.ws());chat.attach_bot(&bot.id,&bot.name,&bot.harness_id);
    let started=Instant::now();
    let token=loop {
        if let Some(token)=credentials.lock().unwrap().iter().flatten().find_map(|(name,value)|(name=="AWUI_ORCH_TOKEN").then_some(value.clone())){break token;}
        assert!(started.elapsed()<Duration::from_secs(5),"no chat tool token");tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let origin=server.base.clone();let tool_token=token.clone();
    let parked=tokio::spawn(async move{
        let address=origin.trim_start_matches("http://").to_string();
        tokio::task::spawn_blocking(move||{
            let agent=ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
            ureq::http::Request::post(format!("http://{address}/api/orchestration/call")).header("x-awui-orch-token",tool_token).header("Content-Type","application/json").body(json!({"tool":"memory_propose","args":{"kind":"rule","text":"Cite the failing test first.","waitMs":60000}}).to_string()).unwrap().with_agent(&agent).run().map(|response|(response.status().as_u16(),response.into_body().read_to_string().unwrap_or_default())).map_err(|error|error.to_string())
        }).await.unwrap()
    });
    let deadline=Instant::now()+Duration::from_secs(5);let request_id=loop{
        if let Some(request)=chat.pending_requests().into_iter().find(|request|request["id"].as_str().is_some_and(|id|id.starts_with("mem-"))){break request["id"].as_str().unwrap().to_string();}
        assert!(Instant::now()<deadline,"no memory card: {:?}",chat.pending_requests());tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let (status,result)=request_auth(&server,"POST",&format!("/api/chats/{}/requests/{request_id}",chat.chat_id),Some(json!({"answer":{"kind":"select","value":"Accept"}})),None).await.unwrap();
    assert_eq!(status,200,"{result}");
    let stored=Instant::now();
    loop {
        if board.memory().get(&bot.id).await.rules==vec!["Cite the failing test first."] {break;}
        assert!(stored.elapsed()<Duration::from_secs(5),"accept did not save: {:?}",chat.pending_requests());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    match parked.await {
            Ok(Ok((status,text)))=>{let response:Value=serde_json::from_str(&text).unwrap_or(json!({"transport":text}));assert_eq!(status,200,"{response}");assert_eq!(response["data"]["state"],"applied","{response}");},
            Ok(Err(error))=>panic!("memory proposal failed: {error}"),
            Err(error)=>panic!("memory proposal task failed: {error}"),
        }
    let (_,response)=request_auth(&server,"GET",&format!("/api/bots/{}/memory",bot.id),None,None).await.unwrap();assert_eq!(response["rules"],json!(["Cite the failing test first."]));
    let (_,changes)=request_auth(&server,"GET",&format!("/api/bots/{}/memory/changes",bot.id),None,None).await.unwrap();let id=changes["changes"][0]["id"].as_str().unwrap();
    assert_eq!(request_auth(&server,"POST",&format!("/api/bots/{}/memory/changes/{id}/undo",bot.id),None,None).await.unwrap().0,200);
    assert_eq!(request_auth(&server,"POST",&format!("/api/bots/{}/memory/changes/{id}/undo",bot.id),None,None).await.unwrap().0,400);
}
