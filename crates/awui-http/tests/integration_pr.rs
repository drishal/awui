#![cfg(unix)]
//! PR tool evidence over a loopback server and an injected gh executable.
use std::{io::{Read,Write},os::unix::fs::PermissionsExt,path::{Path,PathBuf},process::Command,sync::Arc,time::Duration};
use awui_harness::{chats::{Chat,Chats},fake::FakeAdapter,types::Adapter};
use awui_http::{app::{AppOptions,build_app},boards::Board,invites::InviteStore,orchestration::OrchestrationService};
use serde_json::{Value,json};

struct App{root:PathBuf,base:String,parent:Arc<Chat>,tokens:Arc<std::sync::Mutex<Vec<Vec<(String,String)>>>>,adapter:Arc<dyn Adapter>,chats:Arc<Chats>,handle:tokio::task::JoinHandle<()>}
impl Drop for App{fn drop(&mut self){self.handle.abort();let _=std::fs::remove_dir_all(&self.root);}}
fn command(cwd:&Path,program:&str,args:&[&str]) { let result=Command::new(program).current_dir(cwd).args(args).output().unwrap(); assert!(result.status.success(),"{program} {args:?}: {}",String::from_utf8_lossy(&result.stderr)); }
async fn fixture(gh_payload:Value)->App {fixture_with_id(gh_payload,"fake").await}
async fn fixture_with_id(gh_payload:Value,harness:&str)->App {fixture_with_tools(gh_payload,harness,awui_orchestrate::limits::PrTools::Ask).await}
async fn fixture_with_tools(gh_payload:Value,harness:&str,pr_tools:awui_orchestrate::limits::PrTools)->App {
 let root=std::env::temp_dir().join(format!("awui-o4-pr-{}",rand::random::<u64>()));std::fs::create_dir_all(root.join("bin")).unwrap();
 let gh=root.join("bin/gh");std::fs::write(&gh,r#"#!/usr/bin/env node
const fs=require('node:fs');const a=process.argv.slice(2);fs.appendFileSync(__dirname+'/../calls',JSON.stringify(a)+'\n');const doc=JSON.parse(fs.readFileSync(process.cwd()+'/activity.json','utf8'));
if(a[0]==='auth'&&a[1]==='status')process.exit(0);
if(a[0]==='pr'&&a[1]==='view'&&a[2]==='99'){console.log('{}');process.exit(0)}
if(a[0]==='pr'&&a[1]==='view'){console.log(JSON.stringify(doc.pr));process.exit(0)}
if(a[0]==='pr'&&a[1]==='checks'){console.log(JSON.stringify(doc.checks));process.exit(0)}
if(a[0]==='run'&&a[1]==='view'){console.log(doc.log);process.exit(0)}
if(a[0]==='run'&&a[1]==='rerun')process.exit(0);
if(a[0]==='pr'&&a[1]==='create'){console.log(doc.pr.url);process.exit(0)}
process.exit(2)
"#).unwrap();let mut mode=gh.metadata().unwrap().permissions();mode.set_mode(0o755);std::fs::set_permissions(&gh,mode).unwrap();std::fs::write(root.join("activity.json"),gh_payload.to_string()).unwrap();
 command(&root,"git",&["-c","user.name=t","-c","user.email=t@t","init","-b","main"]);std::fs::write(root.join("app.ts"),"one\n").unwrap();command(&root,"git",&["add","."]);command(&root,"git",&["-c","user.name=t","-c","user.email=t@t","commit","-m","base"]);command(&root,"git",&["checkout","-b","feature/fix"]);command(&root,"git",&["init","--bare",root.join("remote.git").to_str().unwrap()]);command(&root,"git",&["remote","add","origin",root.join("remote.git").to_str().unwrap()]);
 let env=awui_core::config::Env::from_pairs(&[("HOST","127.0.0.1"),("PORT","0"),("HOME",root.to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),("AWUI_HARNESSES",harness),("AWUI_HERDR","0")]);let config=awui_core::config::load_config(&env,None).unwrap();let tokens=Arc::new(std::sync::Mutex::new(Vec::new()));let mut fake=FakeAdapter::new(Some(harness),None);fake.credential_recorder=Some(tokens.clone());let adapter:Arc<dyn Adapter>=Arc::new(fake);let chats=Arc::new(Chats::new());chats.set_self();let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let port=listener.local_addr().unwrap().port();let orch=OrchestrationService::open(chats.clone(),vec![adapter.clone()],&config.state_dir,port,Arc::new(move||(awui_orchestrate::limits::OrchestrationLimits{pr_tools,..Default::default()},Vec::new())),Arc::new(|_|{})).await.unwrap();let runner=awui_core::github::Runner::new(root.join("bin/gh"),"git");let(workspaces,_)=awui_core::workspaces::Workspaces::create(&[root.clone()],root.clone()).await;let options=AppOptions{config:config.clone(),web:Default::default(),secret:vec![1;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(awui_http::terminal::Terminals::new()),workspaces:Arc::new(workspaces),chats:chats.clone(),harnesses:vec![adapter.status()],adapters:vec![adapter.clone()],github:runner.clone(),trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner.clone())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner,&config.state_dir.join("pr-stacks.json"))),orchestration:Some(orch),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};let(router,_state)=build_app(options,InviteStore::open(None),Board::open(None),awui_core::saved_prompts::SavedPrompts::open(None));let handle=tokio::spawn(async move{let _=axum::serve(listener,router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await;});let parent=chats.create(adapter.as_ref(),awui_core::workspaces::WorkspaceInfo{id:"project".into(),path:root.to_string_lossy().into(),name:"repo".into(),direnv:None});App{root,base:format!("http://127.0.0.1:{port}"),parent,tokens,adapter,chats,handle}
}
fn pr()->Value{json!({"url":"https://github.com/example/repo/pull/42","title":"Fix the race","state":"OPEN","isDraft":true,"baseRefName":"main","headRefName":"fix","headRefOid":format!("{:a<40}",""),"reviews":[]})}
fn token(app:&App)->String{app.tokens.lock().unwrap().iter().flatten().find_map(|(key,value)|(key=="AWUI_ORCH_TOKEN").then(||value.clone())).unwrap()}
fn stranger_token(app:&App)->String{app.tokens.lock().unwrap().last().unwrap().iter().find_map(|(key,value)|(key=="AWUI_ORCH_TOKEN").then(||value.clone())).expect("no orchestration token for stranger")}
async fn request(app:&App,method:&str,path:&str,body:Option<Value>,token:Option<&str>)->(u16,Value){let base=app.base.clone();let method=method.to_string();let path=path.to_string();let token=token.map(str::to_string);tokio::task::spawn_blocking(move||{let mut tcp=std::net::TcpStream::connect(base.strip_prefix("http://").unwrap()).unwrap();tcp.set_read_timeout(Some(Duration::from_secs(35))).unwrap();let data=body.map_or(String::new(),|body|body.to_string());let c=token.map_or(String::new(),|token|format!("x-awui-orch-token: {token}\r\n"));write!(tcp,"{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{c}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();let mut s=String::new();tcp.read_to_string(&mut s).unwrap();let status=s.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);(status,serde_json::from_str(s.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or(Value::Null))}).await.unwrap()}
async fn call(app:&App,token:&str,tool:&str,args:Value)->(u16,Value){request(app,"POST","/api/orchestration/call",Some(json!({"tool":tool,"args":args})),Some(token)).await}
fn gh_calls(app:&App)->Vec<Vec<String>>{std::fs::read_to_string(app.root.join("calls")).unwrap_or_default().lines().filter_map(|line|serde_json::from_str(line).ok()).collect()}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn reads_checks_and_bounds_logs_with_secrets_redacted(){
 let app=fixture(json!({"pr":pr(),"checks":[{"name":"e2e","bucket":"fail","state":"fail","link":"https://github.com/example/repo/actions/runs/931"},{"name":"unit","bucket":"pass","state":"pass","link":null}],"log":"prefix=ghp_12345678901234567890\nend marker"})).await;let token=token(&app);
 let(status,answer)=call(&app,&token,"pr_read",json!({"pr":42})).await;assert_eq!(status,200);assert_eq!(answer["data"]["number"],42);assert_eq!(answer["data"]["checks"].as_array().map(Vec::len),Some(2));assert!(answer["text"].as_str().unwrap_or_default().contains("#42 Fix the race (draft)"),"{answer}");
 assert_eq!(gh_calls(&app).len(),2,"exactly the PR detail and its checks");
 let(_,logs)=call(&app,&token,"ci_logs",json!({"pr":42})).await;assert!(!logs.to_string().contains("ghp_"));assert!(logs["text"].as_str().unwrap().contains("end marker"),"{logs}");
 let(_,wrong)=call(&app,&token,"ci_logs",json!({"pr":42,"check":"unit"})).await;assert_eq!(wrong["code"],"no_failure","{wrong}");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn reads_the_branch_and_refuses_a_missing_pr(){
 let app=fixture(json!({"pr":{"url":"https://github.com/example/repo/pull/42","title":"Branch PR","state":"OPEN","isDraft":true,"baseRefName":"main","headRefName":"fix","headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","reviews":[]},"checks":[],"log":""})).await;let token=token(&app);
 let(_,branch)=call(&app,&token,"pr_read",json!({})).await;assert!(branch["text"].as_str().unwrap_or_default().contains("Branch PR"),"{branch}");assert_eq!(branch["data"]["isDraft"],true);
 let(_,absent)=call(&app,&token,"pr_read",json!({"pr":99})).await;assert_eq!(absent["code"],"no_pr","{absent}");assert_eq!(gh_calls(&app).len(),3);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn watch_and_unwatch_are_inverse_per_chat(){
 let app=fixture(json!({"pr":pr(),"checks":[],"log":""})).await;let token=token(&app);
 assert!(app.parent.session_id().is_some(),"a live harness session owns the watch");
 let(_,armed)=call(&app,&token,"pr_watch",json!({"pr":42})).await;assert!(armed["text"].as_str().unwrap_or_default().contains("Watching"),"{armed}");
 let(_,duplicate)=call(&app,&token,"pr_watch",json!({"pr":42})).await;assert_eq!(duplicate["code"],"watch_exists","{duplicate}");
 let(_,removed)=call(&app,&token,"pr_unwatch",json!({"url":"https://github.com/example/repo/pull/42"})).await;assert!(removed["text"].as_str().unwrap().contains("Stopped watching"),"{removed}");
 let(_,rearmed)=call(&app,&token,"pr_watch",json!({"pr":42})).await;assert!(rearmed["text"].as_str().unwrap().contains("Watching"),"{rearmed}");
 let(_,removed)=call(&app,&token,"pr_unwatch",json!({})).await;assert!(removed["text"].as_str().unwrap().contains("Stopped watching"),"{removed}");
 let(_,none)=call(&app,&token,"pr_unwatch",json!({})).await;assert_eq!(none["code"],"no_watch","{none}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn another_session_cannot_disarm_my_watch(){
 let app=fixture(json!({"pr":pr(),"checks":[],"log":""})).await;
 let parent_session=app.parent.session_id().unwrap();let token=token(&app);
 let stranger=app.chats.create(app.adapter.as_ref(),app.parent.workspace.clone());let stranger_session=stranger.session_id().unwrap();assert_ne!(parent_session,stranger_session);
 let(_,armed)=call(&app,&token,"pr_watch",json!({"pr":42})).await;assert!(armed["text"].as_str().unwrap_or_default().contains("Watching"),"{armed}");
 let(_,stranger_refused)=call(&app,&stranger_token(&app),"pr_unwatch",json!({"url":"https://github.com/example/repo/pull/42"})).await;assert_eq!(stranger_refused["code"],"no_watch","{stranger_refused}");
}

async fn confirm(app:&App,id:&str,confirmed:bool)->(u16,Value){request(app,"POST",&format!("/api/chats/{}/requests/{id}",app.parent.chat_id),Some(json!({"answer":{"kind":"confirm","confirmed":confirmed}})),None).await}
async fn pr_card(app:&App)->Option<Value>{
 let deadline=std::time::Instant::now()+Duration::from_secs(8);
 loop {
  if let Some(card)=app.parent.pending_requests().into_iter().find(|request|request["id"].as_str().is_some_and(|id|id.starts_with("dc-pr-"))){return Some(card)}
  if std::time::Instant::now()>=deadline{return None}
  tokio::time::sleep(Duration::from_millis(20)).await;
 }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn declined_create_never_pushes_or_creates(){
 let app=Arc::new(fixture(json!({"pr":pr(),"checks":[],"log":""})).await);let token=token(app.as_ref());
 let task={let app=app.clone();tokio::spawn(async move{call(app.as_ref(),&token,"pr_create",json!({"base":"main","title":"The fix","body":"Smallest"})).await})};
 let card=match pr_card(app.as_ref()).await{Some(card)=>card,None=>panic!("early rerun result: {}",task.await.unwrap().1)};let(_,answer)=confirm(app.as_ref(),card["id"].as_str().unwrap(),false).await;assert_eq!(answer["outcome"],"Denied","{answer}");
 let(_,result)=task.await.unwrap();assert_eq!(result["data"]["state"],"declined","{result}");
 let calls=std::fs::read_to_string(app.root.join("calls")).unwrap_or_default();assert!(!calls.contains("pr create"),"{calls}");
}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn approved_rerun_targets_the_failed_checks_run(){
 let app=Arc::new(fixture(json!({"pr":pr(),"checks":[{"name":"e2e","bucket":"fail","state":"fail","link":"https://github.com/example/repo/actions/runs/931"}],"log":"failure"})).await);let token=token(app.as_ref());
 let task={let app=app.clone();tokio::spawn(async move{call(app.as_ref(),&token,"ci_rerun",json!({"pr":42})).await})};
 let card=match pr_card(app.as_ref()).await{Some(card)=>card,None=>panic!("early rerun result: {}",task.await.unwrap().1)};let(_,answer)=confirm(app.as_ref(),card["id"].as_str().unwrap(),true).await;assert_eq!(answer["outcome"],"Approved","{answer}");
 let(_,result)=task.await.unwrap();assert!(result["text"].as_str().unwrap().contains("re-run started"),"{result}");
 let calls=std::fs::read_to_string(app.root.join("calls")).unwrap_or_default();assert!(calls.contains("run\",\"rerun\",\"931\",\"--failed"),"{calls}");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn read_only_callers_cannot_push_or_rerun(){
 let app=fixture_with_id(json!({"pr":pr(),"checks":[{"name":"e2e","bucket":"fail","state":"fail","link":"https://github.com/example/repo/actions/runs/931"}],"log":"failure"}),"awui").await;let token=token(&app);
 let(_,create)=call(&app,&token,"pr_create",json!({"base":"main","title":"Nope"})).await;assert_eq!(create["code"],"caller_read_only","{create}");
 let(_,rerun)=call(&app,&token,"ci_rerun",json!({"pr":42})).await;assert_eq!(rerun["code"],"caller_read_only","{rerun}");
 assert_eq!(app.parent.pending_requests().len(),0);
 let(_,menu)=request(&app,"GET","/api/orchestration/tools",None,Some(&token)).await;
 let names=menu["tools"].as_array().unwrap().iter().map(|tool|tool["name"].as_str().unwrap()).collect::<Vec<_>>();
 for read in ["pr_read","ci_logs","pr_watch","pr_unwatch"]{assert!(names.contains(&read));}assert!(!names.contains(&"pr_create"));assert!(!names.contains(&"ci_rerun"));
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn approved_create_pushes_once_and_defaults_to_draft(){
 let app=Arc::new(fixture(json!({"pr":pr(),"checks":[],"log":""})).await);let token=token(app.as_ref());
 let task={let app=app.clone();tokio::spawn(async move{call(app.as_ref(),&token,"pr_create",json!({"base":"main","title":"The fix","body":"Smallest"})).await})};
 let card=pr_card(app.as_ref()).await.expect("approval card");assert!(card["message"].as_str().unwrap().contains("draft"));let(_,answer)=confirm(app.as_ref(),card["id"].as_str().unwrap(),true).await;assert_eq!(answer["outcome"],"Approved","{answer}");let(_,result)=task.await.unwrap();assert!(result["data"]["url"].as_str().unwrap().contains("pull/42"));assert_eq!(result["data"]["draft"],true);
 let calls=std::fs::read_to_string(app.root.join("calls")).unwrap_or_default();assert!(calls.contains("--draft"),"{calls}");
 let local=std::process::Command::new("git").current_dir(&app.root).args(["rev-parse","HEAD"]).output().unwrap();let remote=std::process::Command::new("git").arg("--git-dir").arg(app.root.join("remote.git")).args(["rev-parse","refs/heads/feature/fix"]).output().unwrap();assert!(local.status.success()&&remote.status.success(),"pushed ref must resolve in the bare remote");assert_eq!(local.stdout,remote.stdout,"the remote ref is exactly the checked-out head");
 assert_eq!(gh_calls(&app).iter().filter(|call|call.first().is_some_and(|arg|arg=="pr")&&call.get(1).is_some_and(|arg|arg=="create")).count(),1);
}
#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn invalid_create_never_raises_a_card_or_contacts_github(){
 let app=fixture(json!({"pr":pr(),"checks":[],"log":""})).await;let token=token(&app);
 for args in [json!({"base":"main","title":"x".repeat(201)}),json!({"base":"main","title":"valid","body":"x".repeat(20_001)})] {
  let(_,answer)=call(&app,&token,"pr_create",args).await;assert_eq!(answer["code"],"invalid_request","{answer}");assert!(app.parent.pending_requests().is_empty());
 }
 assert!(gh_calls(&app).is_empty(),"input bounds are checked before git or gh");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn automatic_rerun_needs_no_card_and_green_checks_refuse(){
 let app=fixture_with_tools(json!({"pr":pr(),"checks":[{"name":"e2e","bucket":"fail","state":"fail","link":"https://github.com/example/repo/actions/runs/931"}],"log":"failure"}),"fake",awui_orchestrate::limits::PrTools::Auto).await;let token=token(&app);
 let(_,result)=call(&app,&token,"ci_rerun",json!({"pr":42})).await;assert!(result["text"].as_str().unwrap_or_default().contains("re-run started"),"{result}");assert!(app.parent.pending_requests().is_empty());
 std::fs::write(app.root.join("activity.json"),json!({"pr":pr(),"checks":[{"name":"unit","bucket":"pass","state":"pass","link":"https://github.com/example/repo/actions/runs/900"}],"log":""}).to_string()).unwrap();
 let(_,green)=call(&app,&token,"ci_rerun",json!({"pr":42})).await;assert_eq!(green["code"],"no_failure","{green}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn long_ci_log_keeps_head_and_tail_without_secrets(){
 let app=Box::new(fixture(json!({"pr":pr(),"checks":[{"name":"e2e","bucket":"fail","state":"fail","link":"https://github.com/example/repo/actions/runs/931"}],"log":format!("GITHUB_TOKEN=ghp_{}\n{}summary at the end","x".repeat(30),"info line\n".repeat(6000))})).await);let token=token(&app);
 let(_,logs)=call(&app,&token,"ci_logs",json!({"pr":42})).await;assert!(logs["text"].as_str().unwrap().contains("summary at the end"),"{logs}");assert!(logs["data"]["log"].as_str().unwrap().encode_utf16().count()<=16_000,"{}",logs);assert!(!logs.to_string().contains("ghp_"));assert!(logs["data"]["log"].as_str().unwrap().contains("characters of log omitted"));
 let(_,rerun)=call(&app,&token,"ci_rerun",json!({"pr":42,"check":"unit"})).await;assert_eq!(rerun["code"],"no_failure","{rerun}");
}
