//! The L4 two-computer slice: real HTTP owners, mTLS code redemption and read-only remote SSE.
use std::{path::PathBuf, time::{Duration, Instant}, future::Future,sync::Arc,pin::Pin};
use awui_client::{Client, ComputerLevel, PairingRequest, ComputerPatch, StreamEvent};
use awui_core::config::{Env, load_config};
use awui_serve::{Server, serve};
use serde_json::{Value, json};

struct TwoComputers { root:PathBuf, a:Server, b:Server, a_client:Client, b_client:Client }
impl Drop for TwoComputers {fn drop(&mut self){self.a.shutdown();self.b.shutdown();let _=std::fs::remove_dir_all(&self.root);}}
async fn client(server:&Server)->Client{Client::builder(format!("http://{}",server.local_addr())).with_timeout(Duration::from_secs(15)).build().unwrap()}
async fn call<T:Send+'static>(work:impl FnOnce()->T+Send+'static)->T{tokio::task::spawn_blocking(work).await.unwrap()}
trait AsyncClient {
    fn async_open_pairing<'a>(&'a self,request:&'a PairingRequest)->impl Future<Output=Result<awui_client::PairingResponse,awui_client::ClientError>>+Send+'a;
    fn async_link_computer<'a>(&'a self,code:&'a str)->impl Future<Output=Result<awui_client::Computer,awui_client::ClientError>>+Send+'a;
    fn async_computers<'a>(&'a self)->impl Future<Output=Result<awui_client::ComputersResponse,awui_client::ClientError>>+Send+'a;
    fn async_sessions_with_computers<'a>(&'a self)->impl Future<Output=Result<awui_client::SessionsOverview,awui_client::ClientError>>+Send+'a;
    fn async_open_remote_session<'a>(&'a self,cid:&'a str,sid:&'a str)->impl Future<Output=Result<Value,awui_client::ClientError>>+Send+'a;
    fn async_close_pairing<'a>(&'a self)->impl Future<Output=Result<(),awui_client::ClientError>>+Send+'a;
    fn async_unlink_computer<'a>(&'a self,id:&'a str)->impl Future<Output=Result<(),awui_client::ClientError>>+Send+'a;
    fn async_patch_computer<'a>(&'a self,id:&'a str,patch:&'a ComputerPatch)->impl Future<Output=Result<awui_client::Computer,awui_client::ClientError>>+Send+'a;
    fn async_create_chat_with_message<'a>(&'a self,folder:&'a str,choices:&'a Value,text:&'a str)->impl Future<Output=Result<awui_client::ChatSnapshot,awui_client::StartChatError>>+Send+'a;
}
impl AsyncClient for Client {
    fn async_open_pairing<'a>(&'a self,request:&'a PairingRequest)->impl Future<Output=Result<awui_client::PairingResponse,awui_client::ClientError>>+Send+'a{
        async move{let this=self.clone();let request=request.clone();call(move||this.open_pairing(&request)).await}
    }
    fn async_link_computer<'a>(&'a self,code:&'a str)->impl Future<Output=Result<awui_client::Computer,awui_client::ClientError>>+Send+'a{async move{let this=self.clone();let code=code.to_string();call(move||this.link_computer(&code)).await}}
    fn async_computers<'a>(&'a self)->impl Future<Output=Result<awui_client::ComputersResponse,awui_client::ClientError>>+Send+'a{async move{let this=self.clone();call(move||this.computers()).await}}
    fn async_sessions_with_computers<'a>(&'a self)->impl Future<Output=Result<awui_client::SessionsOverview,awui_client::ClientError>>+Send+'a{async move{let this=self.clone();call(move||this.sessions_with_computers()).await}}
    fn async_open_remote_session<'a>(&'a self,cid:&'a str,sid:&'a str)->impl Future<Output=Result<Value,awui_client::ClientError>>+Send+'a{async move{let this=self.clone();let (cid,sid)=(cid.to_string(),sid.to_string());call(move||this.open_remote_session(&cid,&sid)).await}}
    fn async_close_pairing<'a>(&'a self)->impl Future<Output=Result<(),awui_client::ClientError>>+Send+'a{async move{let this=self.clone();call(move||this.close_pairing()).await}}
    fn async_unlink_computer<'a>(&'a self,id:&'a str)->impl Future<Output=Result<(),awui_client::ClientError>>+Send+'a{async move{let this=self.clone();let id=id.to_string();call(move||this.unlink_computer(&id)).await}}
    fn async_patch_computer<'a>(&'a self,id:&'a str,patch:&'a ComputerPatch)->impl Future<Output=Result<awui_client::Computer,awui_client::ClientError>>+Send+'a{async move{let this=self.clone();let (id,patch)=(id.to_string(),patch.clone());call(move||this.patch_computer(&id,&patch)).await}}
    fn async_create_chat_with_message<'a>(&'a self,folder:&'a str,choices:&'a Value,text:&'a str)->impl Future<Output=Result<awui_client::ChatSnapshot,awui_client::StartChatError>>+Send+'a{async move{let this=self.clone();let (folder,choices,text)=(folder.to_string(),choices.clone(),text.to_string());call(move||this.create_chat_with_message(&folder,&choices,&text)).await}}
}
impl TwoComputers {
    async fn start(name:&str)->Self {
        let root=std::env::temp_dir().join(format!("awui-two-{name}-{}-{}",std::process::id(),rand::random::<u64>()));
        for dir in ["a/workspace","b/allowed","outside/private"]{std::fs::create_dir_all(root.join(dir)).unwrap();}
        let a=start(&root,"a").await;let b=start(&root,"b").await;
        let a_client=client(&a).await;let b_client=client(&b).await;
        Self{root,a,b,a_client,b_client}
    }
    async fn link_level(&self, level:ComputerLevel)->(String,String) {
        let folders=vec![self.root.join("b").to_string_lossy().into_owned()];
        let code=self.b_client.async_open_pairing(&PairingRequest{level,folders,ttl:None}).await.unwrap();
        let linked=self.a_client.async_link_computer(&code.code).await.unwrap();
        if level==ComputerLevel::FullControl {
            let b_peer=self.b_client.async_computers().await.unwrap().computers.first().expect("B records A").id.clone();
            self.b_client.async_patch_computer(&b_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{ask_first:Some(false),..Default::default()}),..Default::default()}).await.unwrap();
        }
        let remote=self.a_client.async_computers().await.unwrap();
        let id=remote.computers.iter().find(|computer|computer.name=="B").map(|computer|computer.id.clone()).unwrap_or_else(||panic!("B is not linked on A: {remote:?}"));
        assert_eq!(linked.name,"B");
        self.b_client.async_close_pairing().await.unwrap();
        (id,code.code)
    }
    async fn link(&self)->(String,String) { self.link_level(ComputerLevel::RunAgents).await }
    async fn near_by_computers(&self){
        let b_address=self.b.app_state().computers().unwrap().manager.address().unwrap();
        struct StaticDiscovery{hint:Option<awui_link::discovery::DiscoveredComputer>}
        impl awui_link::discovery::Discovery for StaticDiscovery {
            fn discover(&self)->Pin<Box<dyn Future<Output=Result<Vec<awui_link::discovery::DiscoveredComputer>,awui_link::discovery::DiscoveryError>>+Send+'_>>{
                let hint=self.hint.clone();Box::pin(async{Ok(hint.into_iter().collect())})
            }
        }
        let source=Arc::new(StaticDiscovery{hint:Some(awui_link::discovery::DiscoveredComputer::new("B",b_address.to_string()))});
        self.a.app_state().computers().unwrap().replace_discovery(source);
    }
    async fn session(&self,project:&str,text:&str)->Value{self.session_optional_settle(project,text,true).await}
    async fn session_optional_settle(&self,project:&str,text:&str,wait:bool)->Value{
        let folder=self.root.join(project);let response=self.b_client.async_create_chat_with_message(&folder.to_string_lossy(),&json!({"harnessId":"fake"}),text).await.unwrap();
        let native=response.session_id.as_deref().and_then(|id|id.split_once(':').map(|(_,native)|native.to_string())).expect("fake session");
        let chat=self.b.app_state().chats().live_for("fake",&native).expect("live fake chat");
        if wait { settled_with_being_held(&chat,text).await; }
        serde_json::to_value(response).unwrap()
    }
    async fn parent(&self,side:&Server)->std::sync::Arc<awui_harness::chats::Chat>{
        let state=side.app_state();
        let service=state.orchestration().unwrap();
        let (token,url)=service.mint();
        service.write_catalogue().unwrap();
        let adapter=state.adapters().into_iter().next().expect("fake adapter");
        let workspace=adapter_workspace(&self.root,"a/workspace");
        state.chats().create_with_options(&*adapter,workspace,None,Vec::new(),Some(awui_harness::types::OpenChat{permission_mode:None,read_only:false,suggest:false,deferred:false,tool_env:Some(vec![("AWUI_ORCH_TOKEN".into(),token),("AWUI_ORCH_URL".into(),url),("AWUI_ORCH_TOOLS_FILE".into(),service.catalogue_file().to_string_lossy().into_owned())])}))
    }
    async fn tool(&self,side:&Server,chat:std::sync::Arc<awui_harness::chats::Chat>,name:&str,args:Value)->awui_orchestrate::tools::ToolOutput{
        self.tool_call(side,chat,name,args).await.unwrap()
    }
    async fn tool_call(&self,side:&Server,chat:std::sync::Arc<awui_harness::chats::Chat>,name:&str,args:Value)->Result<awui_orchestrate::tools::ToolOutput,awui_orchestrate::lifecycle::OrchestrationError>{
        side.app_state().orchestration().unwrap().call(chat,name.into(),args).await
    }

}
async fn start(root:&PathBuf,side:&str)->Server{
    let state=root.join(side).join("state");let config_dir=root.join(side).join("config");let home=root.join(side).join("home");let workspace=root.to_path_buf();
    for dir in [&state,&config_dir,&home]{std::fs::create_dir_all(dir).unwrap();}
    if ["a","b","c"].contains(&side){std::fs::write(config_dir.join("config.yml"),format!("link:\n  enabled: true\n  name: {}\n  reachable_on: 127.0.0.1:0\n  port: 0\n",side.to_ascii_uppercase())).unwrap();}
    // Only a config that names roles can refuse one; without any, a role is a label for the task list.
    if side=="b"&&root.to_string_lossy().contains("bad-role"){
        let mut config=std::fs::read_to_string(config_dir.join("config.yml")).unwrap();
        config.push_str("orchestration:\n  roles:\n    - id: explorer\n      route: Read-only lookups.\n      prompt: Read only.\n      access: read-only\n      harness: fake\n");
        std::fs::write(config_dir.join("config.yml"),config).unwrap();
    }
    let mut env=Env::from_pairs(&[("HOST","127.0.0.1"),("PORT","0"),("HOME",home.to_str().unwrap()),("AWUI_CONFIG_DIR",config_dir.to_str().unwrap()),("AWUI_STATE_DIR",state.to_str().unwrap()),("WORKSPACE_ROOTS",workspace.to_str().unwrap()),("AWUI_HERDR","0"),("AWUI_FAKE_DELAY_MS","0"),("AWUI_HARNESSES","fake"),("AWUI_TESTING","1")]);
    // A test may force the feature off for this side: AWUI_LINK=0 wins over link.enabled.
    if side=="link-off" { env.set("AWUI_LINK","0"); }
    let config=load_config(&env,None).unwrap();let settings=awui_core::user_config::read_user_config(Some(&config_dir)).unwrap();
    let server=serve(config,settings,env).await.unwrap();
    let deadline=Instant::now()+Duration::from_secs(5);loop{let healthy={let server=Client::new(format!("http://{}",server.local_addr())).unwrap();call(move||server.health().is_ok()).await};if healthy{break;}assert!(Instant::now()<deadline,"health");tokio::time::sleep(Duration::from_millis(10)).await;}
    server
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn nearby_request_displays_equal_comparison_words_and_approve_pins_both_sides() {
    let computers=Box::new(TwoComputers::start("nearby-approve").await);
    computers.b_client.async_open_pairing(&PairingRequest{level:ComputerLevel::SeeSessions,folders:vec![],ttl:None}).await.unwrap();
    computers.near_by_computers().await;
    let listed=get(&computers.a,"/api/computers/nearby").await;
    assert_eq!(listed.0,200,"{listed:?}");
    assert_eq!(listed.1[0]["name"],"B","{listed:?}");
    let fp=computers.b_client.async_computers().await.unwrap().this_computer.fingerprint;
    let (status,answer)=http(&computers.a,"POST",&format!("/api/computers/nearby/{fp}/link"),None).await;
    assert_eq!(status,200,"{answer}");
    let pending=get(&computers.b,"/api/computers").await.1;
    assert_eq!(pending["pending"][0]["words"],answer["words"],"{pending} {answer}");
    let id=pending["pending"][0]["id"].as_u64().unwrap();
    let (status,approved)=http(&computers.b,"POST",&format!("/api/computers/requests/{id}/approve"),None).await;
    assert_eq!(status,200,"{approved}");
    assert_eq!(approved["grant"]["level"],"see_sessions");
    let b_view=computers.b_client.async_computers().await.unwrap();
    assert_eq!(b_view.computers[0].grant.level,ComputerLevel::SeeSessions);
    assert_eq!(b_view.computers[0].grant.ceiling,Some(awui_client::ComputerCeiling::ReadOnly));
    let remote_id=computers.a_client.async_computers().await.unwrap().computers.iter().find(|record|record.name=="B").unwrap().id.clone();
    let session=computers.session("b/allowed","Nearby pinned read").await;
    let opened=computers.a_client.async_open_remote_session(&remote_id,session["sessionId"].as_str().unwrap()).await.unwrap();
    assert_eq!(opened["snapshot"]["readOnly"],true);
    let linked_a=computers.a.app_state().computers().unwrap();
    let fp_b=computers.b.app_state().computers().unwrap().local_fingerprint();
    assert!(linked_a.manager.connection(&fp_b).is_some(),"remote link must be pinned and online");
    assert_eq!(opened["snapshot"]["harnessId"],"fake");
    let (status,again)=http(&computers.b,"POST",&format!("/api/computers/requests/{id}/approve"),None).await;
    assert_eq!(status,404,"a second decision cannot use the consumed approval: {again}");
    assert!(computers.a_client.async_computers().await.unwrap().computers.iter().any(|c|c.name=="B"));
    let local_fp=computers.a_client.async_computers().await.unwrap().this_computer.fingerprint;
    assert_eq!(computers.b_client.async_computers().await.unwrap().computers[0].id,local_fp[..8]);
    let listed=get(&computers.a,"/api/computers/nearby").await;
    assert!(listed.1.as_array().is_some_and(|array|array.is_empty()),"closed B still answered hello: {listed:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn outbound_grant_is_the_targets_level_not_this_sides_inbound_grant() {
    let computers=Box::new(TwoComputers::start("outbound").await);
    let (id,_)=computers.link_level(ComputerLevel::RunAgents).await;
    let view=computers.a_client.async_computers().await.unwrap();
    let row=view.computers.iter().find(|computer|computer.name=="B").expect("B is linked on A");
    assert_eq!(row.grant.level,ComputerLevel::SeeSessions,"B may only see sessions here");
    assert_eq!(row.outbound_grant.level,ComputerLevel::RunAgents,"B granted A run agents there");
    let patched=computers.a_client.async_patch_computer(&id,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::FullControl),..Default::default()}),..Default::default()}).await.unwrap();
    assert_eq!(patched.grant.level,ComputerLevel::FullControl);
    assert_eq!(patched.outbound_grant.level,ComputerLevel::RunAgents,"inbound edit must not rewrite the outbound grant");
    let narrowed=computers.a_client.async_patch_computer(&id,&limit(Some(ComputerLevel::SeeSessions))).await.unwrap();
    assert_eq!(narrowed.outbound_grant.level,ComputerLevel::SeeSessions);
    assert_eq!((narrowed.outbound_offer,narrowed.outbound_limit),(Some(ComputerLevel::RunAgents),Some(ComputerLevel::SeeSessions)),"what B allows and what A holds back stay apart");
    assert_eq!(narrowed.grant.level,ComputerLevel::FullControl,"outbound edit must not rewrite the inbound grant");
    assert!(!narrowed.paused);
    let above=computers.a_client.async_patch_computer(&id,&limit(Some(ComputerLevel::FullControl))).await.unwrap();
    assert_eq!(above.outbound_grant.level,ComputerLevel::RunAgents,"a limit above what B allows gives nothing more");
    let lifted=computers.a_client.async_patch_computer(&id,&limit(None)).await.unwrap();
    assert_eq!((lifted.outbound_grant.level,lifted.outbound_limit),(ComputerLevel::RunAgents,None),"lifting the limit gives back what B allows");
    assert!(computers.a_client.async_patch_computer(&id,&limit(Some(ComputerLevel::NotAllowed))).await.is_err(),"using nothing of a computer is a pause");
}

/// The owner of A holds A back on another computer, or lifts that with none.
fn limit(level:Option<ComputerLevel>)->ComputerPatch{ComputerPatch{outbound_limit:Some(level),..Default::default()}}
impl TwoComputers {
    /// B's owner changes what A may do on B, and A is waited for until it knows.
    async fn b_allows_a(&self,level:ComputerLevel){
        self.b_sets_a(level).await;self.a_knows(level).await;
    }
    async fn b_sets_a(&self,level:ComputerLevel){
        let a_fp=self.a_client.async_computers().await.unwrap().this_computer.fingerprint;
        self.b_client.async_patch_computer(&a_fp,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(level),..Default::default()}),..Default::default()}).await.unwrap();
    }
    async fn a_knows(&self,level:ComputerLevel){
        wait_for(||self.a_client.computers().map(|reply|reply.computers.iter().any(|computer|computer.name=="B"&&computer.outbound_grant.level==level)),Duration::from_secs(5)).await;
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_changed_grant_reaches_the_other_computer_at_once_and_after_a_break() {
    let computers=Box::new(TwoComputers::start("grant-learned").await);
    let (id,_)=computers.link_level(ComputerLevel::SeeSessions).await;
    computers.a_knows(ComputerLevel::SeeSessions).await;
    // Connected: more, then less, without either side doing anything else.
    computers.b_allows_a(ComputerLevel::FullControl).await;
    computers.b_allows_a(ComputerLevel::SeeSessions).await;
    // Apart: the change is made while A cannot hear it, and is there when it connects again.
    let paused=|paused|ComputerPatch{paused:Some(paused),..Default::default()};
    computers.a_client.async_patch_computer(&id,&paused(true)).await.unwrap();
    wait_for(||computers.b_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state!=awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    computers.b_sets_a(ComputerLevel::RunAgents).await;
    assert_eq!(computers.a_client.async_computers().await.unwrap().computers[0].outbound_grant.level,ComputerLevel::SeeSessions);
    computers.a_client.async_patch_computer(&id,&paused(false)).await.unwrap();
    computers.a_knows(ComputerLevel::RunAgents).await;
    // The limit is A's own and outlives what B says.
    computers.a_client.async_patch_computer(&id,&limit(Some(ComputerLevel::SeeSessions))).await.unwrap();
    computers.b_sets_a(ComputerLevel::FullControl).await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers[0].outbound_offer==Some(ComputerLevel::FullControl)),Duration::from_secs(5)).await;
    assert_eq!(computers.a_client.async_computers().await.unwrap().computers[0].outbound_grant.level,ComputerLevel::SeeSessions);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn agents_can_use_a_computer_that_allowed_them_after_linking() {
    let computers=Box::new(TwoComputers::start("grant-delegate").await);
    let (id,_)=computers.link_level(ComputerLevel::SeeSessions).await;
    computers.a_knows(ComputerLevel::SeeSessions).await;
    let parent=computers.parent(&computers.a).await;
    let task=|key:&str|json!({"computer":"B","brief":"tool","folder":computers.root.join("b/allowed").to_string_lossy(),"clientRequestId":key});
    assert!(computers.tool_call(&computers.a,parent.clone(),"delegate_task",task("before")).await.is_err(),"see sessions ran an agent");
    computers.b_allows_a(ComputerLevel::RunAgents).await;
    computers.tool(&computers.a,parent.clone(),"delegate_task",task("allowed")).await;
    let roots=||computers.b.app_state().chats().list().into_iter().filter(|chat|chat.lineage().is_some_and(|lineage|lineage["linkOrigin"].is_string())).count();
    assert_eq!(roots(),1);
    // Held back here, B is never asked, though it would still allow it.
    computers.a_client.async_patch_computer(&id,&limit(Some(ComputerLevel::SeeSessions))).await.unwrap();
    assert!(computers.tool_call(&computers.a,parent,"delegate_task",task("held")).await.is_err(),"a held back computer ran an agent");
    assert_eq!(roots(),1);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn an_open_linked_chat_follows_what_it_may_do() {
    let computers=Box::new(TwoComputers::start("grant-chat").await);
    let (id,_)=computers.link_level(ComputerLevel::SeeSessions).await;
    computers.a_knows(ComputerLevel::SeeSessions).await;
    let native=computers.session("b/allowed","hello").await["sessionId"].as_str().unwrap().to_string();
    let chat=computers.a_client.async_open_remote_session(&id,&native).await.unwrap()["chatId"].as_str().unwrap().to_string();
    let read_only=|value:bool|{let (client,chat)=(computers.a_client.clone(),chat.clone());move||client.get_chat(&chat).map(|snapshot|serde_json::to_value(snapshot).unwrap()["readOnly"].as_bool().unwrap_or(false)==value)};
    wait_for(read_only(true),Duration::from_secs(5)).await;
    computers.b_allows_a(ComputerLevel::RunAgents).await;
    wait_for(read_only(false),Duration::from_secs(5)).await;
    computers.a_client.async_patch_computer(&id,&limit(Some(ComputerLevel::SeeSessions))).await.unwrap();
    wait_for(read_only(true),Duration::from_secs(5)).await;
    let (status,body)=http(&computers.a,"POST",&format!("/api/chats/{chat}/messages"),Some(json!({"text":"held back"}))).await;
    assert_eq!((status,body["error"]["code"].as_str().or(body["code"].as_str())),(403,Some("held_back")),"{body}");
    computers.a_client.async_patch_computer(&id,&limit(None)).await.unwrap();
    wait_for(read_only(false),Duration::from_secs(5)).await;
    let (status,body)=http(&computers.a,"POST",&format!("/api/chats/{chat}/messages"),Some(json!({"text":"hello again"}))).await;
    assert!(status<300,"{status} {body}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_nearby_target_grant_becomes_the_joiners_outbound_grant() {
    let computers=TwoComputers::start("nearby-outbound").await;
    computers.b_client.async_open_pairing(&PairingRequest{level:ComputerLevel::RunAgents,folders:vec![],ttl:None}).await.unwrap();
    computers.near_by_computers().await;
    let fp=computers.b_client.async_computers().await.unwrap().this_computer.fingerprint;
    let (status,_)=http(&computers.a,"POST",&format!("/api/computers/nearby/{fp}/link"),None).await;
    assert_eq!(status,200);
    let pending=get(&computers.b,"/api/computers").await.1;
    let id=pending["pending"][0]["id"].as_u64().unwrap();
    let (status,_)=http(&computers.b,"POST",&format!("/api/computers/requests/{id}/approve"),None).await;
    assert_eq!(status,200);
    let a_view=computers.a_client.async_computers().await.unwrap();
    assert_eq!(a_view.computers[0].outbound_grant.level,ComputerLevel::RunAgents,"A must record the level B pinned it at");
    assert_eq!(a_view.computers[0].grant.level,ComputerLevel::SeeSessions,"A's own back-grant stays see sessions");
    let b_view=computers.b_client.async_computers().await.unwrap();
    assert_eq!(b_view.computers[0].grant.level,ComputerLevel::RunAgents);
    assert_eq!(b_view.computers[0].outbound_grant.level,ComputerLevel::SeeSessions);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn nearby_client_hooks_and_window_close_never_authorize_the_wrong_socket() {
    let computers=TwoComputers::start("nearby-hooks").await;
    computers.b_client.async_open_pairing(&PairingRequest{level:ComputerLevel::SeeSessions,folders:vec![],ttl:None}).await.unwrap();
    computers.near_by_computers().await;
    let nearby={let client=computers.a_client.clone();call(move||client.nearby_computers()).await.unwrap()};
    assert_eq!(nearby.len(),1);assert_eq!(nearby[0].name,"B");
    let fp=computers.b_client.async_computers().await.unwrap().this_computer.fingerprint;
    let answer={let client=computers.a_client.clone();let fp=fp.clone();call(move||client.link_nearby_computer(&fp)).await.unwrap()};
    assert_eq!(answer.words.len(),4);
    let state=computers.b_client.async_computers().await.unwrap();let id=state.pending[0].id;
    let linked={let client=computers.b_client.clone();call(move||client.approve_link_request(id)).await.unwrap()};
    assert_eq!(linked.grant.ceiling,Some(awui_client::ComputerCeiling::ReadOnly));
    assert!(computers.a_client.async_computers().await.unwrap().computers.iter().any(|c|c.name=="B"));
    assert_eq!(computers.b_client.async_computers().await.unwrap().computers.len(),1);
    assert_eq!(get(&computers.a,"/api/computers/nearby").await.0,200);
    assert_eq!(http(&computers.b,"POST",&format!("/api/computers/requests/999999/approve"),None).await.0,404);
    computers.b_client.async_open_pairing(&PairingRequest{level:ComputerLevel::SeeSessions,folders:vec![],ttl:Some(30)}).await.unwrap();
    computers.b_client.async_close_pairing().await.unwrap();
    assert_eq!(http(&computers.b,"POST",&format!("/api/computers/requests/{id}/approve"),None).await.0,404);
    assert_eq!(get(&computers.a,"/api/computers/nearby").await.1.as_array().map_or(0,Vec::len),0);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn nearby_decline_leaves_no_pin_on_either_side_and_hello_stops() {
    let computers=Box::new(TwoComputers::start("nearby-decline").await);
    computers.b_client.async_open_pairing(&PairingRequest{level:ComputerLevel::SeeSessions,folders:vec![],ttl:None}).await.unwrap();
    computers.near_by_computers().await;
    assert_eq!(get(&computers.a,"/api/computers/nearby").await.1[0]["name"],json!("B"));
    let fp=computers.b_client.async_computers().await.unwrap().this_computer.fingerprint;
    let (status,_) = http(&computers.a,"POST",&format!("/api/computers/nearby/{fp}/link"),None).await;
    assert_eq!(status,200);
    let pending=get(&computers.b,"/api/computers").await.1;
    assert_eq!(pending["pending"][0]["name"],json!("A"));
    let id=pending["pending"][0]["id"].as_u64().unwrap();
    let (status,answer)=http(&computers.b,"POST",&format!("/api/computers/requests/{id}/decline"),None).await;
    assert_eq!(status,200,"{answer}");
    assert!(computers.a_client.async_computers().await.unwrap().computers.is_empty());
    assert!(computers.b_client.async_computers().await.unwrap().computers.is_empty());
    assert!(get(&computers.b,"/api/computers").await.1["pending"].as_array().unwrap().is_empty());
    let (status,again)=http(&computers.b,"POST",&format!("/api/computers/requests/{id}/approve"),None).await;
    assert_eq!(status,404,"expired or already-decided requests cannot be approved twice: {again}");
    let listed=get(&computers.a,"/api/computers/nearby").await;
    assert!(listed.1.as_array().is_some_and(|list|list.is_empty()),"closed window still answers hello: {listed:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn nearby_window_refuses_the_seventeenth_pending_request_without_pinning() {
    let code=awui_link::pairing::LinkCode::mint("B","ab".repeat(32),vec!["127.0.0.1:4784".into()],1_000_000).unwrap();
    let mut window=awui_link::pairing::PairingWindow::open(code,awui_link::grants::Grant::new(awui_link::protocol::Level::SeeSessions));
    for index in 0..awui_link::pairing::MAX_NEARBY_REQUESTS {
        window.nearby_request(format!("request-{index}"),format!("Computer {index}"),format!("{index:02x}").repeat(32),0).unwrap();
    }
    let error=window.nearby_request("seventeenth",format!("Out of space"),"cd".repeat(32),0).unwrap_err();
    assert_eq!(error,awui_link::pairing::NearbyError::Full);
    assert_eq!(window.nearby_requests().len(),awui_link::pairing::MAX_NEARBY_REQUESTS);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_attachment_applies_interactive_masks_and_post_attach_grant_narrowing(){
    let computers=Box::new(TwoComputers::start("projection").await);
    computers.link_level(ComputerLevel::SeeSessions).await;
    let session=computers.session("b/allowed","Before attaching").await;
    let sid=session["sessionId"].as_str().unwrap().to_string();
    let b=session_handle(&computers.b,&sid);
    let opened=computers.a_client.async_open_remote_session(&computers.a_client.async_computers().await.unwrap().computers[0].id,&sid).await.unwrap();
    assert_eq!(opened["snapshot"]["readOnly"],true);
    assert_eq!(opened["snapshot"]["capabilities"]["supportsInteractiveRequests"],false);
    let rpc=computers.a.app_state().computers().unwrap().manager.connection(&fp_of_b(&computers).await).unwrap();
    let stream=format!("chat:projection-{}",rand::random::<u64>());
    let mut receiver=rpc.subscribe(&stream);
    let _guard=rpc.open_stream(stream.clone()).unwrap();
    let attachment=rpc.request_typed::<_,awui_link::protocol::SessionAttachResponse>(awui_link::protocol::LinkMethod::SessionAttach,&awui_link::protocol::SessionAttachRequest{session_id:sid.clone(),after_seq:Some(0),stream:Some(stream.clone())}).await.unwrap();
    assert!(attachment.snapshot.capabilities.get("supportsInteractiveRequests")==Some(&false));
    let head=attachment.seq;
    while let Some(_) = receiver.try_recv().ok() {}
    let before_count=b.pending_requests().len();
    b.send("ask later");until_local(||b.pending_requests().len()>before_count,"later target question").await;
    let mut ordinary=Vec::new();
    while let Ok(Some(event))=tokio::time::timeout(Duration::from_secs(6),receiver.recv()).await { if event.0>head {ordinary.push(event);} }
    let ordinary:Vec<(u64,Value)>=ordinary.into_iter().collect();
    assert!(ordinary.iter().any(|(_,event)|event["type"]=="status"),"later ordinary events did not reach the receiver: {ordinary:?}");
    assert!(ordinary.iter().all(|(_,event)|event["type"]!="request"&&event["type"]!="request_resolved"),"later interactive frames leaked over the real link: {ordinary:?}");
    let no_pending=ordinary.iter().all(|(_,event)|event["type"]!="status"||event.get("pending").is_none_or(|pending|pending.as_array().is_some_and(Vec::is_empty)));
    assert!(no_pending,"later pending bodies leaked: {ordinary:?}");
    assert!(ordinary.iter().any(|(_,event)|event["type"]=="item"&&event["item"]["kind"]=="request"&&event["item"]["request"]["title"].as_str()==Some("Question available on the target")),"request row was not masked: {ordinary:?}");
    b.answer("fake-ask-1",json!({"kind":"confirm","confirmed":true}),None).unwrap();
    settled(&b).await;
    while receiver.try_recv().is_ok() {}
    let b_peer=computers.b_client.async_computers().await.unwrap().computers.first().unwrap().id.clone();
    computers.b_client.async_patch_computer(&b_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::RunAgents),..Default::default()}),..Default::default()}).await.unwrap();
    let second=stream.replace("projection","grant");
    let mut receiver=rpc.subscribe(&second);
    let _guard=rpc.open_stream(second.clone()).unwrap();
    let attachment=rpc.request_typed::<_,awui_link::protocol::SessionAttachResponse>(awui_link::protocol::LinkMethod::SessionAttach,&awui_link::protocol::SessionAttachRequest{session_id:sid.clone(),after_seq:Some(0),stream:Some(second)}).await.unwrap();
    while receiver.try_recv().is_ok() {}
    let writable_head=attachment.seq;
    b.send("ask after writable grant");until_local(||!b.pending_requests().is_empty(),"writable later question").await;
    while let Ok(Some(event))=tokio::time::timeout(Duration::from_secs(1),receiver.recv()).await {
        if event.0>writable_head&&event.1["type"]=="request" { break; }
    }
    b.answer("fake-ask-1",json!({"kind":"confirm","confirmed":true}),None).unwrap();
    settled(&b).await;
    computers.b_client.async_patch_computer(&b_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::SeeSessions),..Default::default()}),..Default::default()}).await.unwrap();
    let narrowed=stream.replace("projection","narrowed");
    let mut receiver=rpc.subscribe(&narrowed);
    let _guard=rpc.open_stream(narrowed.clone()).unwrap();
    let attachment=rpc.request_typed::<_,awui_link::protocol::SessionAttachResponse>(awui_link::protocol::LinkMethod::SessionAttach,&awui_link::protocol::SessionAttachRequest{session_id:sid.clone(),after_seq:Some(0),stream:Some(narrowed)}).await.unwrap();
    assert!(attachment.snapshot.capabilities.get("supportsInteractiveRequests")==Some(&false),"narrowed attachment supports interactive requests: {:?}",attachment.snapshot.capabilities);
    let narrowed_head=attachment.seq;
    while receiver.try_recv().is_ok() {}
    b.send("ask after the grant narrowed");until_local(||!b.pending_requests().is_empty(),"read-only later question").await;
    let mut masked=Vec::new();
    let until=Instant::now()+Duration::from_secs(5);
    while let Ok(Some(event))=tokio::time::timeout_at(until.into(),receiver.recv()).await {if event.0>narrowed_head {masked.push(event);}}
    assert!(masked.iter().any(|(_,event)|event["type"]=="status"),"narrowed ordinary events did not arrive");
    assert!(masked.iter().all(|(_,event)|!matches!(event.get("type").and_then(Value::as_str),Some("request"|"request_resolved"))),"request crossed the narrowed read-only grant: {masked:?}");
    assert!(masked.iter().all(|(_,event)|event["type"]!="status"||event.get("pending").is_none_or(|pending|pending.as_array().is_some_and(Vec::is_empty))),"pending bodies crossed the narrowed grant: {masked:?}");
    assert!(masked.iter().any(|(_,event)|event.pointer("/item/request/title").and_then(Value::as_str)==Some("Question available on the target")),"narrowed request row was not masked: {masked:?}");
    b.abort();settled(&b).await;
    while let Ok((seq,event))=receiver.try_recv() { if seq>narrowed_head {masked.push((seq,event));}}
    assert!(masked.iter().any(|(_,event)|event["type"]=="status"),"narrowed ordinary events did not arrive");
    assert!(masked.iter().all(|(_,event)|!matches!(event.get("type").and_then(Value::as_str),Some("request"|"request_resolved"))),"request crossed the narrowed read-only grant: {masked:?}");
    assert!(masked.iter().all(|(_,event)|event["type"]!="status"||event.get("pending").is_none_or(|pending|pending.as_array().is_some_and(Vec::is_empty))),"pending bodies crossed the narrowed grant: {masked:?}");
    assert!(masked.iter().any(|(_,event)|event.pointer("/item/request/title").and_then(Value::as_str)==Some("Question available on the target")),"narrowed request row was not masked: {masked:?}");
    computers.b_client.async_patch_computer(&b_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{folders:Some(vec![computers.root.join("outside").to_string_lossy().into_owned()]),..Default::default()}),..Default::default()}).await.unwrap();
    b.note("must never reach this viewer",None);
    assert!(b.items().iter().any(|item|item["text"]=="must never reach this viewer"));
    // Frames already queued before the folder grant changed have reached the viewer legitimately.
    // A marker produced after the patch must remain wholly outside the narrowed stream.
    tokio::time::sleep(Duration::from_millis(100)).await;
    while receiver.try_recv().is_ok() {}
    let late=tokio::time::timeout(Duration::from_millis(1000),receiver.recv()).await;
    assert!(late.is_err(),"a post-narrowing event reached the viewer: {late:?}");
    computers.a.app_state().computers().unwrap().call::<_,awui_link::protocol::LinkInfo>(&fp_of_b(&computers).await,awui_link::protocol::LinkMethod::LinkInfo,&awui_link::protocol::EmptyRequest{}).await.unwrap();
    assert!(!rpc.is_closed(),"grant narrowing closed the underlying transport");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_sessions_stream_read_only_and_apply_folder_grants() {
    let computers=Box::new(TwoComputers::start("sessions").await);
    let allowed=computers.session("b/allowed","Visible session").await;
    computers.session("outside/private","Hidden session").await;
    let (id,_)=computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let listed=computers.a_client.async_sessions_with_computers().await.unwrap();
    let remote=listed.sessions.iter().filter(|row|row.computer.is_some()).collect::<Vec<_>>();
    assert!(remote.iter().any(|row|allowed["sessionId"].as_str().is_some_and(|id|row.id.ends_with(id))),"rows={remote:?} overview_errors={:?}",listed.errors);
        let hidden=computers.b_client.async_sessions_with_computers().await.unwrap();
    let hidden_id=hidden.sessions.iter().find(|row|row.title=="Hidden session").map(|row|row.id.clone()).unwrap();
    assert!(remote.iter().all(|row|row.id!=hidden_id),"folder grant leaked");
    assert!(remote.iter().all(|row|row.id.starts_with('@')),"{remote:?}");
    let row=remote.first().expect("one remote row");let session=row.id.strip_prefix(&format!("@{id}/")).unwrap().to_string();
    let opened=computers.a_client.async_open_remote_session(&id,&session).await.unwrap();
    let proxy=opened["chatId"].as_str().unwrap().to_string();
    assert_eq!(opened["snapshot"]["readOnly"],Value::Null, "{opened}");
    assert_eq!(opened["snapshot"]["sessionId"],json!(format!("@{id}/{session}")));
    let accepted=http(&computers.a,"POST",&format!("/api/chats/{proxy}/messages"),Some(json!({"text":"a remote write"}))).await;
    assert_eq!(accepted.0,202,"{accepted:?}");assert_eq!(accepted.1["accepted"],true);settled(&session_handle(&computers.b,&session)).await;
    let b=session_handle(&computers.b,&session);
    let (events,mut stop1)=awui_client::spawn_chat_stream_with_client(Client::builder(format!("http://{}",computers.a.local_addr())).with_timeout(Duration::from_secs(30)),proxy.clone(),None);
    let deadline=Instant::now()+Duration::from_secs(5);let mut streamed=String::new();let mut cursor=None;
    b.send("Remote prompt after open");settled(&b).await;
    while !streamed.contains("Remote prompt after open"){
        assert!(Instant::now()<deadline,"remote stream had no response: {streamed}");
        match events.recv_timeout(Duration::from_secs(2)){
            Ok(StreamEvent::Event{event,id})=>{cursor=id;let encoded=serde_json::to_string(&event).unwrap();if let Some(text)=encoded_text(&encoded){streamed.push_str(&text);}},
            Ok(StreamEvent::Snapshot{snapshot,..})=>{streamed.push_str("snapshot");for item in snapshot.items{if let Some(text)=item_text(&item){streamed.push_str(&text);}}},
            Ok(StreamEvent::Finished)=>{eprintln!("remote SSE finished");},Ok(StreamEvent::Error(error))=>{eprintln!("remote stream error: {error}");},Ok(StreamEvent::Reconnecting{delay})=>{eprintln!("stream reconnect {delay:?}");},Ok(_)=>{},
            Err(_)=>{}
        }
    }
    stop1.shutdown();
    let (replayed,mut stop2)=awui_client::spawn_chat_stream_with_client(Client::builder(format!("http://{}",computers.a.local_addr())).with_timeout(Duration::from_secs(30)),proxy,cursor);
    assert!(replayed.recv_timeout(Duration::from_secs(3)).is_ok());stop2.shutdown();
    let _=computers.b_client.async_close_pairing().await;
    let burn_code=computers.b_client.async_open_pairing(&PairingRequest{level:ComputerLevel::SeeSessions,folders:vec![],ttl:None}).await.unwrap();
    let _=computers.a_client.async_link_computer(&burn_code.code).await;
    let burned=computers.a_client.async_link_computer(&burn_code.code).await;
    assert!(burned.is_err(),"used code was accepted");
    for code in ["awui-link:1:not-json", "garbage"]{assert!(computers.a_client.async_link_computer(code).await.is_err());}
    computers.a_client.async_unlink_computer(&id).await.unwrap();
    let after=computers.a_client.async_sessions_with_computers().await.unwrap();assert!(after.sessions.iter().all(|row|row.computer.is_none()));
    // The mesh REST surface is retired in favour of /api/computers: the catch-all answers 410.
    let mesh=get(&computers.a,"/api/mesh").await;
    assert_eq!(mesh.0,410,"{mesh:?}");
    assert_eq!(mesh.1["code"],"mesh_retired","{mesh:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn remote_delegation_report_and_cancel_round_trip() {
    let computers=Box::new(TwoComputers::start("edge").await);
    let _linked=computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let parent=computers.parent(&computers.a).await;
    let folder=computers.root.join("b/allowed").to_string_lossy().into_owned();
    let task=computers.tool(&computers.a,parent.clone(),"delegate_task",json!({"computer":"B","brief":"remote tool report","folder":folder,"clientRequestId":"whole-report"})).await;
    let id=task.data["id"].as_str().unwrap().to_string();
    let deadline=Instant::now()+Duration::from_secs(15);
    loop {
        // Looked at from outside: the parent's own task_status would count as reading the report.
        let tasks=computers.a.app_state().orchestration().unwrap().tasks_json(&parent).await;
        if tasks[0]["state"]=="result_available"{break;}
        assert!(Instant::now()<deadline,"remote task did not settle: {:?}",parent.items());
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    // Before the parent asks: a report the parent has read itself is not sent to it as well.
    let wakes=settled_wakes(&parent,"Echo: remote tool report").await;
    let status=computers.tool(&computers.a,parent.clone(),"task_status",json!({"taskId":id})).await;
    assert_eq!(status.data["tasks"][0]["outcome"],"done");
    let report=computers.tool(&computers.a,parent.clone(),"thread_read",json!({"taskId":id})).await;
    assert!(report.text.contains("Echo: remote tool report"),"{report:?}");
    assert_eq!(wakes,1,"the remote report woke the parent exactly once: {:?}",parent.items());
    let target_running=computers.tool(&computers.a,parent.clone(),"list_profiles",json!({})).await;
    assert!(target_running.text.contains("computer:B"),"{target_running:?}");
    let cancelled=computers.tool(&computers.a,parent.clone(),"delegate_task",json!({"computer":"B","brief":"halfdone","folder":computers.root.join("b/allowed").to_string_lossy(),"clientRequestId":"cancel-remote"})).await;
    let id=cancelled.data["id"].as_str().unwrap().to_string();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let result=computers.tool(&computers.a,parent.clone(),"task_cancel",json!({"taskId":id})).await;
    assert_eq!(result.data["task"]["outcome"],"cancelled");
    let session=computers.b.app_state().orchestration().unwrap().tasks_json(&computers.b.app_state().chats().list().into_iter().find(|chat|chat.is_hidden()).unwrap()).await;
    let _=session;
}

/// A role named alone is the other computer's to decide: its config roles and its agents, with their access, never the caller's.
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_role_named_alone_is_the_linked_computers_own() {
    let computers=Box::new(TwoComputers::start("bad-role").await);
    let made=http(&computers.b,"POST","/api/bots",Some(json!({"name":"Rust digger","harnessId":"fake","instructions":"Dig deep.","route":"Digging."}))).await;
    assert!((200..300).contains(&made.0),"{made:?}");
    computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let parent=computers.parent(&computers.a).await;
    let folder=computers.root.join("b/allowed").to_string_lossy().into_owned();
    let ask=|role:&str,more:Value|{let mut args=json!({"computer":"B","brief":format!("work for {role}"),"role":role,"folder":folder});args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());args};
    let listed=computers.tool(&computers.a,parent.clone(),"list_profiles",json!({})).await;
    assert!(listed.text.contains("explorer")&&listed.text.contains("rust-digger"),"{listed:?}");

    for (role,prompt,access) in [("explorer","Read only.","read-only"),("Rust digger","Dig deep.","write")] {
        let started=computers.tool(&computers.a,parent.clone(),"delegate_task",ask(role,json!({}))).await;
        assert_eq!((&started.data["role"],&started.data["host"],&started.data["harnessId"]),(&json!(role),&json!("B"),&json!("fake")),"{started:?}");
        let brief=format!("work for {role}");
        let child=computers.b.app_state().chats().list().into_iter().find(|chat|chat.items().iter().any(|item|item["kind"]=="user"&&item["text"].as_str().is_some_and(|text|text.contains(&brief)))).expect("the child on B");
        let sent=child.items().iter().find(|item|item["kind"]=="user").unwrap()["text"].as_str().unwrap().to_string();
        assert!(sent.contains(prompt),"B's own instructions lead the brief: {sent}");
        let origin=child.lineage().unwrap()["linkOrigin"].as_str().unwrap().to_string();
        let caller=computers.b.app_state().computers().unwrap().records()[0].fingerprint.clone();
        let task=computers.b.app_state().orchestration().unwrap().link_task(&origin,&caller).await.unwrap();
        assert_eq!(serde_json::to_value(task.access).unwrap(),access,"{task:?}");
    }

    let error=computers.tool_call(&computers.a,parent.clone(),"delegate_task",ask("missing-role",json!({}))).await.unwrap_err();
    assert!(error.message.contains("missing-role")&&error.message.contains("explorer")&&error.message.contains("rust-digger"),"the refusal names the role and the valid ones: {error:?}");
    let error=computers.tool_call(&computers.a,parent.clone(),"delegate_task",ask("explorer",json!({"harness":"fake"}))).await.unwrap_err();
    assert!(error.message.contains("cannot be combined"),"{error:?}");
    computers.tool(&computers.a,parent.clone(),"delegate_task",ask("review",json!({"harness":"fake"}))).await;

    // A read-only caller's task never becomes a role that writes; the target says so, whatever the caller's server checked.
    use awui_link::protocol::*;
    let service=computers.a.app_state().computers().unwrap();
    let b=fp_of_b(&computers).await;
    let open=|role:&str|TaskOpenRequest{routing:TaskRouting{computer:None,folder:Some(folder.clone())},launch:TaskLaunch{harness_id:"fake".into(),workspace_path:folder.clone(),model:None,thinking_level:None,role:Some(role.into()),role_decides:true,isolation:TaskIsolation::None,read_only:true,write_scope:None},brief:Some("look".into()),client_request_id:format!("plan-{role}"),remaining_depth:0,parent_title:None};
    service.call::<_,TaskOpenResponse>(&b,LinkMethod::TaskOpen,&open("explorer")).await.unwrap();
    let error=service.call::<_,TaskOpenResponse>(&b,LinkMethod::TaskOpen,&open("rust-digger")).await.unwrap_err();
    assert!(error.message().contains("plan or read-only mode"),"{error:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn link_origin_hop_guard_local_fanout_decision_and_dedup() {
    let computers=Box::new(TwoComputers::start("nested").await);
    computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let parent=computers.parent(&computers.a).await;
    let args=json!({"computer":"B","folder":computers.root.join("b/allowed").to_string_lossy(),"clientRequestId":"nested-root","brief":"delegate hop"});
    let delegated=computers.tool(&computers.a,parent.clone(),"delegate_task",args.clone()).await;
    let id=delegated.data["id"].as_str().unwrap().to_string();
    let deadline=Instant::now()+Duration::from_secs(10);
    let root=loop{
        let roots=computers.b.app_state().chats().list().into_iter().filter(|chat|chat.lineage().is_some_and(|lineage|lineage["linkOrigin"].is_string())).collect::<Vec<_>>();
        if roots.len()==1&&roots[0].status()==awui_harness::chats::Status::Idle{break roots[0].clone()}
        assert!(Instant::now()<deadline,"remote root did not finish: {:?}",computers.b.app_state().chats().list().len());
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let root_id=root.lineage().unwrap()["linkOrigin"].as_str().unwrap().to_string();
    // The root is also idle before its prompt is taken, so its child is waited for, not looked for once.
    loop{
        if computers.b.app_state().chats().list().iter().any(|chat|chat.lineage().is_some_and(|lineage|lineage["parentChatId"]==json!(root.chat_id))){break}
        assert!(Instant::now()<deadline,"B-local delegation inside remaining depth did not run: {:?}",root.items());
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let a_peer=computers.a_client.async_computers().await.unwrap().computers.first().expect("A records B").id.clone();
    computers.a_client.async_patch_computer(&a_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::RunAgents),..Default::default()}),..Default::default()}).await.unwrap();
    let grant=computers.b_client.async_computers().await.unwrap();
    let b_peer=grant.computers.first().expect("B records A").id.clone();
    computers.b_client.async_patch_computer(&b_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::RunAgents),..Default::default()}),..Default::default()}).await.unwrap();
    // A's own change above is what lets B ask it; B hears of it over the link.
    wait_for(||computers.b_client.computers().map(|reply|reply.computers[0].outbound_grant.level==ComputerLevel::RunAgents),Duration::from_secs(5)).await;
    let bh=computers.b.app_state().orchestration().unwrap();
    let hop=bh.call(root.clone(),"delegate_task".into(),json!({"computer":"A","brief":"second hop","folder":computers.root.join("a/workspace").to_string_lossy()})).await.unwrap_err();
    assert_eq!(hop.code,"no_second_hop");
    let tool=bh.tools_for(&root.orchestration_token().unwrap()).into_iter().find(|tool|tool.name=="delegate_task").unwrap();
    assert!(tool.parameters["properties"].get("computer").is_none(),"link-origin child was offered a second hop");
    let a_fp=computers.a_client.async_computers().await.unwrap().this_computer.fingerprint;
    let target=bh.link_task(&root_id,&a_fp).await.unwrap();
    assert_ne!(target.id.to_string(),id,"B's adopted task id is distinct from A's ordinary leader task id");
    assert_eq!(target.computer.as_ref().unwrap().remote_task.as_deref(),Some(root_id.as_str()),"forwarding uses B's adopted target id");
    let ask=bh.call(root.clone(),"request_decision".into(),json!({"question":"Deploy from the linked computer?","decisionId":"link-approval"})).await.unwrap();
    assert_eq!(ask.data["state"],"pending");
    let pending=computers.a.app_state().orchestration().unwrap().all_decisions().await;
    assert_eq!(pending.len(),1);assert_eq!(pending[0].question,"Deploy from the linked computer?");
    assert!(bh.all_decisions().await.is_empty(),"the target stored a second decision instead of forwarding it");
    assert_eq!(pending[0].task_id.to_string(),id,"the human answers A's original leader task id");
    assert_eq!(target.computer.as_ref().unwrap().id,a_fp,"B records the authenticated leader fingerprint");
    computers.a.app_state().orchestration().unwrap().task_decision_answer(awui_link::protocol::TaskDecisionAnswerRequest{remote_task_id:pending[0].task_id.to_string(),decision_id:"link-approval".into(),answer:awui_link::protocol::InteractionAnswer::Confirm{confirmed:true},outcome:Some("Approved for deployment".into()),denial_reason:None}).await.unwrap();
    let answered=bh.call(root.clone(),"request_decision".into(),json!({"question":"Deploy from the linked computer?","decisionId":"link-approval"})).await.unwrap();
    assert_eq!(answered.data["decision"]["answer"]["confirmed"],true);
    assert!(bh.all_decisions().await.is_empty());
    let before=computers.b.app_state().chats().list().into_iter().filter(|chat|chat.lineage().is_some_and(|lineage|lineage["linkOrigin"].is_string())).count();
    let b_fp=computers.b_client.async_computers().await.unwrap().this_computer.fingerprint;
    computers.a.app_state().computers().unwrap().manager.disconnect(&b_fp);
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(10)).await;
    let again=computers.tool(&computers.a,parent.clone(),"delegate_task",args).await;
    assert_eq!(again.data["childChatId"],delegated.data["childChatId"]);
    let after=computers.b.app_state().chats().list().into_iter().filter(|chat|chat.lineage().is_some_and(|lineage|lineage["linkOrigin"].is_string())).count();
    assert_eq!(before,after,"clientRequestId spawned a second child after reconnection");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_third_peer_cannot_mutate_a_linked_task_over_tls() {
    let computers=Box::new(TwoComputers::start("caller-ownership").await);computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let parent=computers.parent(&computers.a).await;
    let delegated=computers.tool(&computers.a,parent.clone(),"delegate_task",json!({"computer":"B","folder":computers.root.join("b/allowed").to_string_lossy(),"clientRequestId":"owner-live","brief":"halfdone"})).await;
    let root=loop {
        if let Some(root)=computers.b.app_state().chats().list().into_iter().find(|chat|chat.lineage().is_some_and(|lineage|lineage["linkOrigin"].is_string())){break root;}
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let target_id=root.lineage().unwrap()["linkOrigin"].as_str().unwrap().to_string();
    computers.b_client.async_close_pairing().await.unwrap();
    std::fs::create_dir_all(computers.root.join("c/home")).unwrap();
    let c=Box::new(start(&computers.root,"c").await);let c_client=client(&c).await;
    let code=computers.b_client.async_open_pairing(&PairingRequest{level:ComputerLevel::RunAgents,folders:vec![computers.root.join("b").to_string_lossy().into_owned()],ttl:None}).await.unwrap();
    c_client.async_link_computer(&code.code).await.unwrap();
    computers.b_client.async_close_pairing().await.unwrap();
    let c_fp=c_client.async_computers().await.unwrap().this_computer.fingerprint;
    let c_record=computers.b.app_state().computers().unwrap().records().into_iter().find(|computer|computer.fingerprint==c_fp).expect("B records C");
    let b_on_c=c_client.async_computers().await.unwrap().computers[0].id.clone();
    c_client.async_patch_computer(&b_on_c,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::RunAgents),..Default::default()}),..Default::default()}).await.unwrap();
    wait_for(||computers.b_client.computers().map(|reply|reply.computers.iter().any(|computer|c_record.fingerprint.starts_with(&computer.id)&&computer.outbound_grant.level==ComputerLevel::RunAgents)),Duration::from_secs(5)).await;
    let b_fp=c.app_state().computers().unwrap().records().iter().find(|computer|computer.name=="B").expect("C records B").fingerprint.clone();
    let stolen_decision=computers.b.app_state().orchestration().unwrap().task_decision(awui_link::protocol::TaskDecisionRequest{remote_task_id:delegated.data["id"].as_str().unwrap().to_string(),decision:awui_link::protocol::Decision{decision_id:"stolen".into(),question:"C owns this?".into(),message:None,kind:awui_link::protocol::DecisionKind::Confirm,options:Vec::new()}},&c_fp).await.unwrap_err();
    assert_eq!(stolen_decision.code,"unknown_task");
    let attaches=c.app_state().computers().unwrap().call::<_,awui_link::protocol::SessionAttachResponse>(&b_fp,awui_link::protocol::LinkMethod::TaskAttach,&awui_link::protocol::TaskAttachRequest{remote_task_id:target_id.clone(),after_seq:None,stream:Some("task:adversary".into())}).await;
    assert!(matches!(&attaches,Err(error) if error.message().starts_with("not_found:")),"{attaches:?}");
    let cancels=c.app_state().computers().unwrap().call::<_,awui_link::protocol::EmptyResponse>(&b_fp,awui_link::protocol::LinkMethod::TaskCancel,&awui_link::protocol::TaskCancelRequest{remote_task_id:target_id.clone()}).await;
    assert!(matches!(cancels,Err(ref error) if error.message().starts_with("not_found: ")),"{cancels:?}");
    let decision=c.app_state().computers().unwrap().call::<_,awui_link::protocol::TaskDecisionResponse>(&b_fp,awui_link::protocol::LinkMethod::TaskDecision,&awui_link::protocol::TaskDecisionRequest{remote_task_id:target_id.clone(),decision:awui_link::protocol::Decision{decision_id:"stolen".into(),question:"Another peer".into(),message:None,kind:awui_link::protocol::DecisionKind::Confirm,options:Vec::new()}}).await;
    assert!(matches!(decision,Err(ref error) if error.message().starts_with("not_found: ")),"{decision:?}");
    assert_eq!(computers.b.app_state().chats().get(&root.chat_id).unwrap().status(),awui_harness::chats::Status::Running);
    computers.tool(&computers.a,parent,"task_cancel",json!({"taskId":delegated.data["id"].as_str().unwrap()})).await;
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn offline_mid_run_shows_waiting_then_yields_one_result() {
    let computers=Box::new(TwoComputers::start("offline-task").await);
    computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let parent=computers.parent(&computers.a).await;
    let args=json!({"computer":"B","folder":computers.root.join("b/allowed").to_string_lossy(),"clientRequestId":"offline-result","brief":"slow offline report"});
    let delegated=computers.tool(&computers.a,parent.clone(),"delegate_task",args).await;
    let id=delegated.data["id"].as_str().unwrap().to_string();
    let b_fp=computers.b_client.async_computers().await.unwrap().this_computer.fingerprint;
    computers.a.app_state().computers().unwrap().manager.disconnect(&b_fp);
    let address=computers.b.app_state().computers().unwrap().manager.stop_listener().await.unwrap();
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Offline)),Duration::from_secs(10)).await;
    let tasks=computers.a.app_state().orchestration().unwrap().tasks_json(&parent).await;
    if tasks[0]["state"]!="result_available" { assert_eq!(tasks[0]["activity"],"Waiting for B"); }
    computers.b.app_state().computers().unwrap().manager.listen(address).await.unwrap();
    computers.b.app_state().computers().unwrap().manager.start().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(10)).await;
    let deadline=Instant::now()+Duration::from_secs(15);
    loop {
        let tasks=computers.a.app_state().orchestration().unwrap().tasks_json(&parent).await;
        if tasks[0]["state"]=="result_available"{break}
        assert!(Instant::now()<deadline,"the remote task never reconnects: {tasks:?}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let report_wake=settled_wakes(&parent,"slow offline report").await;
    let read=computers.tool(&computers.a,parent.clone(),"thread_read",json!({"taskId":id})).await;
    assert!(read.text.contains("slow offline report"),"{read:?}");
    assert_eq!(report_wake,1,"result arrived more than once: {:?}",parent.items());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn dropped_listener_reconnects_and_replays_and_pause_is_reversible() {
    let computers=Box::new(TwoComputers::start("reconnect").await);
    let created=computers.session("b/allowed","Before link loss").await;let(id,_)=computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let row=computers.a_client.async_sessions_with_computers().await.unwrap().sessions.into_iter().find(|row|row.computer.is_some()).unwrap();
    let sid=row.id.split_once('/').unwrap().1.to_string();
    let opened=computers.a_client.async_open_remote_session(&id,&sid).await.unwrap();let proxy=opened["chatId"].as_str().unwrap();
    let root=computers.root.clone();
    let b_fp=computers.b_client.async_computers().await.unwrap().this_computer.fingerprint;
    computers.a.app_state().computers().unwrap().manager.disconnect(&b_fp);
    let address=computers.b.app_state().computers().unwrap().manager.stop_listener().await.unwrap();
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Offline)),Duration::from_secs(10)).await;
    computers.b.app_state().computers().unwrap().manager.listen(address).await.unwrap();
    computers.b.app_state().computers().unwrap().manager.start().await;
    let session=session_handle(&computers.b,&sid);session.send("After link loss");settled(&session).await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(10)).await;
    let deadline=Instant::now()+Duration::from_secs(8);
    let mut seen=false;
    while Instant::now()<deadline {
        let (events,mut stop)=awui_client::spawn_chat_stream_with_client(Client::builder(format!("http://{}",computers.a.local_addr())).with_timeout(Duration::from_secs(30)),proxy.to_string(),None);
        while let Ok(event)=events.recv_timeout(Duration::from_secs(2)) {if matches!(event,StreamEvent::Snapshot{snapshot,..} if snapshot.items.iter().any(|item|item_text(item).as_deref()==Some("After link loss"))){seen=true;break;}}
        stop.shutdown();if seen{break;}
    }
    assert!(seen,"reconnect did not replay the remote answer");
    until_async(||async{get(&computers.a,&format!("/api/chats/{proxy}")).await.1["link"]["online"]==true},"restored target capability frame").await;
    let (_,online)=get(&computers.a,&format!("/api/chats/{proxy}")).await;
    assert_eq!(online["link"]["online"],true,"{online}");
    assert_eq!(online["link"]["reconnecting"],false,"{online}");
    assert_eq!(online["readOnly"],Value::Null,"{online}");
    assert_eq!(online["capabilities"]["readOnly"],false,"{online}");

    let patched=computers.a_client.async_patch_computer(&id,&ComputerPatch{paused:Some(true),..Default::default()}).await.unwrap();assert!(patched.paused);
    let resumed=computers.a_client.async_patch_computer(&id,&ComputerPatch{paused:Some(false),..Default::default()}).await.unwrap();assert!(!resumed.paused);
    let _=root;
    let _=created;
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn invalid_codes_grant_patch_and_overview_delta_are_enforced() {
    let computers=Box::new(TwoComputers::start("guards").await);
    use base64::Engine as _;
    computers.session("b/allowed","Overview payload").await;
    let (id,valid_code)=computers.link().await;
    let b_fp=computers.b.app_state().computers().unwrap().manager.identity().fingerprint();
    let address=computers.b.app_state().computers().unwrap().manager.address().unwrap().to_string();
    let expired=awui_link::pairing::LinkCode::mint("B",&b_fp,vec![address.clone()],0).unwrap();
    assert!(computers.a_client.async_link_computer(&expired.encoded()).await.is_err(),"expired code accepted");
        let prefix=valid_code.strip_prefix("awui-link:1:").unwrap();
    let payload=base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(prefix).unwrap();
    let mut value:std::collections::BTreeMap<String,Value>=serde_json::from_slice(&payload).unwrap();
    value.insert("secret".into(),json!(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0u8;16])));
    let wrong=format!("awui-link:1:{}",base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(&value).unwrap()));
    assert!(computers.a_client.async_link_computer(&wrong).await.is_err(),"wrong code accepted");
    for code in ["awui-link:1:not-json", "garbage"] { assert!(computers.a_client.async_link_computer(code).await.is_err(),"malformed code accepted"); }
    let narrowed=computers.a_client.async_patch_computer(&id,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::SeeSessions),folders:Some(vec![]),..Default::default()}),..Default::default()}).await.unwrap();
    assert_eq!(narrowed.grant.level,ComputerLevel::SeeSessions);
    let no_read=computers.a_client.async_patch_computer(&id,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::NotAllowed),folders:Some(vec![]),..Default::default()}),..Default::default()}).await.unwrap();
    computers.b_allows_a(ComputerLevel::NotAllowed).await;
    assert_eq!(no_read.grant.level,ComputerLevel::NotAllowed);
    let listed=computers.a_client.async_sessions_with_computers().await.unwrap();
    assert!(listed.sessions.iter().all(|row|row.computer.is_none()),"Not allowed still listed the remote session");
    let see_again=computers.a_client.async_patch_computer(&id,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::RunAgents),folders:Some(vec![]),..Default::default()}),paused:Some(false),..Default::default()}).await.unwrap();
    computers.b_allows_a(ComputerLevel::RunAgents).await;
    assert_eq!(see_again.grant.level,ComputerLevel::RunAgents);
    assert!(computers.a_client.async_sessions_with_computers().await.unwrap().sessions.iter().any(|row|row.computer.is_some()));
    let changed=computers.b.app_state().chats().list()[0].clone();changed.send("overview update");
    tokio::time::sleep(Duration::from_millis(250)).await;
    let stream=overview_stream(&computers.a).await;

    assert!(stream.contains("computer"),"{stream}");assert!(stream.contains("fake:"),"{stream}");
}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_start_catalog_comes_only_from_the_target_project_and_harness(){
    let computers=TwoComputers::start("start-catalog").await;
    let (cid,_)=computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let (status,catalog)=get(&computers.a,&format!("/api/computers/{cid}/catalog")).await;
    assert_eq!(status,200,"{catalog:?}");
    let harness=&catalog["harnesses"][0];
    assert_eq!(harness["id"],"fake");
    assert!(harness["models"].as_array().unwrap().iter().any(|model|model["key"]=="fake/echo"),"{catalog:?}");
    // The linking code grants B's root; it gives no nonexistent `allowed` folder.
    let workspace=adapter_workspace(&computers.root,"b");
    assert_eq!(catalog["folders"][0]["path"].as_str(),Some(std::path::Path::new(&workspace.path).canonicalize().unwrap().to_string_lossy().as_ref()));
    let sid=computers.session("b/allowed","tool").await["sessionId"].as_str().unwrap().to_string();
    let opened=computers.a_client.async_open_remote_session(&cid,&sid).await.unwrap();
    assert_eq!(opened["snapshot"]["harnessId"],"fake");
    assert!(opened["snapshot"]["config"]["models"].as_array().unwrap().iter().any(|model|model["key"]=="fake/echo"),"target model config missing: {opened:?}");
}

async fn remote_proxy(computers:&TwoComputers,text:&str)->(String,String,String){
    let session=computers.session_optional_settle("b/allowed",text,!text.contains("halfdone")).await;
    let sid=session["sessionId"].as_str().unwrap().to_string();
    let (cid,_)=computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let opened=computers.a_client.async_open_remote_session(&cid,&sid).await.unwrap();
    let proxy=opened["chatId"].as_str().unwrap().to_string();
    assert_eq!(opened["snapshot"]["readOnly"],Value::Null,"{opened}");
    (cid,sid,proxy)
}
async fn until_async<F:Future<Output=bool>>(mut predicate:impl FnMut()->F,what:&str){let deadline=Instant::now()+Duration::from_secs(6);while !predicate().await{assert!(Instant::now()<deadline,"timed out waiting for {what}");tokio::time::sleep(Duration::from_millis(20)).await;}}
async fn until_local(mut predicate:impl FnMut()->bool,what:&str){let deadline=Instant::now()+Duration::from_secs(6);while !predicate(){assert!(Instant::now()<deadline,"{what}");tokio::time::sleep(Duration::from_millis(20)).await;}}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_session_open_uses_the_target_catalogue(){
    let computers=Box::new(TwoComputers::start("open").await);
    let (cid,_)=computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let workspace=adapter_workspace(&computers.root,"b/allowed");
    let path=workspace.path.clone();
    let body=json!({"harnessId":"fake","workspaceId":workspace.id,"workspacePath":path,"prompt":"start on the linked computer","readOnly":false,"clientRequestId":"open-on-b-1"});
    let created=http(&computers.a,"POST",&format!("/api/computers/{cid}/workspaces/ignored/chats"),Some(body.clone())).await;
    assert_eq!(created.0,201,"{created:?}");
    let proxy=created.1["chatId"].as_str().unwrap();
    assert!(proxy.starts_with("r-"));
    let same=http(&computers.a,"POST",&format!("/api/computers/{cid}/workspaces/ignored/chats"),Some(body)).await;
    assert_eq!(same.1["chatId"],created.1["chatId"],"a retry spawned another writer");
    assert_eq!(computers.b.app_state().chats().list().iter().filter(|chat|chat.items().iter().any(|item|item["text"]=="start on the linked computer")).count(),1);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_session_send_and_approvals_share_the_target_writer(){
    let computers=Box::new(TwoComputers::start("writes").await);
    let (_cid,sid,proxy)=remote_proxy(&computers,"Before linked writes").await;
    let b=session_handle(&computers.b,&sid);
    assert_eq!(http(&computers.a,"POST",&format!("/api/chats/{proxy}/fork"),Some(json!({}))).await.0,403);
    assert_eq!(http(&computers.a,"POST",&format!("/api/chats/{proxy}/rewind"),Some(json!({"turn":1,"text":"rewound"}))).await.0,403);
    assert_eq!(http(&computers.a,"POST",&format!("/api/chats/{proxy}/handoff"),Some(json!({}))).await.0,403);
    let (agents,mut guard)=awui_client::spawn_chat_stream_with_client(Client::builder(format!("http://{}",computers.a.local_addr())).with_timeout(Duration::from_secs(30)),proxy.clone(),None);
    let sent=http(&computers.a,"POST",&format!("/api/chats/{proxy}/messages"),Some(json!({"text":"ask from linked computer"}))).await;
    assert_eq!(sent.0,202,"{sent:?}");
    until_local(||b.pending_requests().iter().any(|request|request["id"]=="fake-ask-1"),"no shared target approval").await;
    let got=http(&computers.a,"POST",&format!("/api/chats/{proxy}/requests/fake-ask-1"),Some(json!({"answer":{"kind":"confirm","confirmed":true}}))).await;
    assert!(got.0==200,"{got:?}");settled(&b).await;
    assert!(b.pending_requests().is_empty());
    assert!(b.items().iter().any(|item|item["text"].as_str().is_some_and(|text|text.starts_with("Echo: ask from linked computer"))),"no target answer: {}",serde_json::to_string(&b.items()).unwrap());
    assert!(b.pending_requests().is_empty());
    assert_proxy_resolution(&agents,"first remote answer");
    guard.shutdown();
    b.send("ask again");until_local(||b.pending_requests().len()==1,"second target approval").await;
    let (events,mut stop)=awui_client::spawn_chat_stream_with_client(Client::builder(format!("http://{}",computers.a.local_addr())).with_timeout(Duration::from_secs(30)),proxy.clone(),None);
    until_local(||matches!(events.try_recv(),Ok(StreamEvent::Snapshot{..})),"the viewer never got its snapshot").await;
    b.answer("fake-ask-1",json!({"kind":"confirm","confirmed":true}),None).unwrap();
    settled(&b).await;
    assert_proxy_resolution(&events,"target-first answer");
    stop.shutdown();
}
fn assert_proxy_resolution(events:&std::sync::mpsc::Receiver<StreamEvent>,what:&str){
    let deadline=Instant::now()+Duration::from_secs(6);
    loop {assert!(Instant::now()<deadline,"{what}: no ordinary request_resolved frame");match events.recv_timeout(Duration::from_secs(2)){Ok(StreamEvent::Event{event,..}) if matches!(*event,awui_api::ChatEvent::RequestResolved{..})=>break,Ok(StreamEvent::Finished)=>panic!("{what}: stream finished"),Err(_)=>{},_=>{}}}
}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn unsupported_proxy_gets_refuse_native_features_but_snapshot_stream_and_images_work(){
    let computers=Box::new(TwoComputers::start("proxy-gets").await);
    let session=computers.session("b/allowed","imagecall").await;
    let b=session_handle(&computers.b,session["sessionId"].as_str().unwrap());
    b.send("htmlrender");settled(&b).await;
    let image_id=b.items().iter().find_map(|item|item["images"].as_array()?.first()?.get("id")?.as_str()).expect("target image id").to_string();
    let render_id=b.items().iter().find_map(|item|item["htmlRender"]["id"].as_str()).expect("target page id").to_string();
    let (cid,_)=computers.link().await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let opened=computers.a_client.async_open_remote_session(&cid,session["sessionId"].as_str().unwrap()).await.unwrap();
    let proxy=opened["chatId"].as_str().unwrap();
    assert!(computers.a.app_state().computers().unwrap().remotes.contains(proxy),"open returned before publishing the proxy identity");
    let private="native second opinions must not leak".to_string();
    computers.a.app_state().opinions().add(proxy,1,"native-secret","fake-b","private-opinion",&private).await.unwrap();
    let marker="<html><body>native page must not leak</body></html>";
    let native_page=awui_core::html_render::save(&computers.a.app_state().config().state_dir,marker,"Native private page",200.0).unwrap();
    let locally_stored=native_page["id"].as_str().unwrap();
    assert_eq!(awui_core::html_render::read(&computers.a.app_state().config().state_dir,locally_stored).unwrap(),marker);
    let before=computers.a.app_state().opinions().list(proxy);
    assert!(before.iter().any(|opinion|opinion["from"]=="native-secret"));

    for (suffix,control) in [("second-opinion","private-opinion"),("accounts","accounts"),("commands","commands"),(&format!("html-render/{render_id}"),"native-render"),(&format!("html-render/{}",native_page["id"].as_str().unwrap()),"native-render"),("unported-local-feature","not_found")] {
        let (status,answer)=get(&computers.a,&format!("/api/chats/{proxy}/{suffix}")).await;
        assert_eq!(status,403,"{suffix}: {answer}");
        assert_eq!(answer["code"],"remote_chat_paths","{suffix}: {answer}");
        let text=serde_json::to_string(&answer).unwrap();
        assert!(!text.contains(&private)&&!text.contains(control),"{suffix} reached a native answer: {answer}");
    }
    assert_eq!(computers.a.app_state().opinions().list(proxy),before,"refused GET mutated a locally seeded opinion");

    // Method-shaped suffixes do not acquire another route's authority.
    for (method,suffix) in [("POST","events"),("POST",""),("GET","queue"),("POST","config"),("PATCH","messages"),("DELETE","fork")] {
        let (status,answer)=request(&computers.a,method,&format!("/api/chats/{proxy}/{suffix}"),None).await;
        assert_eq!(status,403,"{method} /{suffix}: {answer}");assert_eq!(answer["code"],"remote_chat_paths");
    }
    let (status,sent)=http(&computers.a,"POST",&format!("/api/chats/{proxy}/messages"),Some(json!({"text":"safe linked write"}))).await;
    assert_eq!(status,202,"documented linked write: {sent}");settled(&b).await;
    let (status,ordinary_unported)=get(&computers.a,"/api/chats/local-chat/unported-local-feature").await;
    assert_eq!(ordinary_unported["code"],"not_found","ordinary native fallback still answers: {ordinary_unported}");
    assert_eq!(status,404,"{ordinary_unported}");

    let (status,snapshot)=get(&computers.a,&format!("/api/chats/{proxy}")).await;
    assert_eq!(status,200,"{snapshot}");assert_eq!(snapshot["chatId"],proxy);assert_ne!(snapshot["harnessId"],"native-secret");
    let (events,mut stop)=awui_client::spawn_chat_stream_with_client(Client::builder(format!("http://{}",computers.a.local_addr())).with_timeout(Duration::from_secs(10)),proxy.to_string(),None);
    let deadline=Instant::now()+Duration::from_secs(6);loop {
        match events.recv_timeout(Duration::from_secs(2)) {
            Ok(StreamEvent::Snapshot{snapshot,..})=>{assert_eq!(snapshot.chat_id,proxy);break;},
            Ok(StreamEvent::Finished)=>panic!("linked SSE finished before its snapshot"),
            Ok(StreamEvent::Error(error))=>panic!("linked SSE failed: {error}"),
            _=>{},
        }
        assert!(Instant::now()<deadline,"linked SSE did not open with a proxy snapshot");
    }
    stop.shutdown();
    let url=format!("http://{}/api/images/{proxy}/{image_id}",computers.a.local_addr());
    let answer=call(move||ureq::get(url).call().unwrap()).await;
    assert_eq!(answer.status(),200);assert_eq!(answer.headers().get("content-type").and_then(|value|value.to_str().ok()),Some("image/png"));
    let bytes=answer.into_body().read_to_vec().unwrap();
    use base64::Engine as _;
    let expected=awui_core::image_store::remember_image("image/png",&base64::engine::general_purpose::STANDARD.encode(&bytes)).expect("valid response image");
    assert_eq!(expected["id"],image_id,"materialized route returned different image bytes");

    // Preserve the ordinary GET behavior for a native chat on this same viewer.
    let adapter=computers.a.app_state().adapters().into_iter().next().unwrap();
    let native=computers.a.app_state().chats().create(adapter.as_ref(),adapter_workspace(&computers.root,"a/workspace"));
    native.send("ordinary local reads htmlrender");settled(&native).await;
    for suffix in ["second-opinion","accounts","commands"] {
        let (status,answer)=get(&computers.a,&format!("/api/chats/{}/{suffix}",native.chat_id)).await;
        assert_eq!(status,200,"ordinary {suffix}: {answer}");assert_ne!(answer["code"],"remote_chat_paths");
    }
    let (status,document)=get(&computers.a,&format!("/api/chats/{}",native.chat_id)).await;assert_eq!(status,200,"{document}");
    let local_page=native.items().iter().find_map(|item|item["htmlRender"]["id"].as_str()).expect("ordinary rendered page").to_string();
    assert_eq!(awui_core::html_render::read(&computers.a.app_state().config().state_dir,&local_page).unwrap(),"<html><body><h1>Team report</h1></body></html>");
    let local_answer=call(move||ureq::get(format!("http://{}/api/chats/{}/html-render/{local_page}",computers.a.local_addr(),native.chat_id)).call().unwrap()).await;assert_eq!(local_answer.status(),200);
    assert!(local_answer.into_body().read_to_string().unwrap().contains("Team report"),"ordinary chat page was not served");
}

/// Reading, reopening or reloading a linked chat once gave the transcript as it was when first opened.
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_linked_chat_opened_again_has_what_happened_since(){
    let computers=Box::new(TwoComputers::start("reopen").await);
    let (cid,sid,proxy)=remote_proxy(&computers,"The first prompt").await;
    let b=session_handle(&computers.b,&sid);
    assert_eq!(http(&computers.a,"POST",&format!("/api/chats/{proxy}/messages"),Some(json!({"text":"The second prompt"}))).await.0,202);
    until_local(||b.items().iter().any(|item|item["text"].as_str().is_some_and(|text|text.starts_with("Echo: The second prompt"))),"the target never answered").await;
    settled(&b).await;
    let whole=|snapshot:&Value|["The second prompt","Echo: The second prompt"].iter().all(|text|snapshot["items"].as_array().is_some_and(|items|items.iter().any(|item|item["text"].as_str().is_some_and(|said|said.starts_with(text)))));
    until_async(||async{whole(&http(&computers.a,"GET",&format!("/api/chats/{proxy}"),None).await.1)},"the linked chat's snapshot has the second turn").await;
    let opened=computers.a_client.async_open_remote_session(&cid,&sid).await.unwrap();
    assert!(whole(&opened["snapshot"]),"{opened}");
    // A new viewer starts from that snapshot, and is not sent again what it already holds.
    let (events,mut stop)=awui_client::spawn_chat_stream_with_client(Client::builder(format!("http://{}",computers.a.local_addr())).with_timeout(Duration::from_secs(30)),proxy.clone(),None);
    let (mut first,mut after)=(None,Vec::new());
    let deadline=Instant::now()+Duration::from_secs(3);
    while Instant::now()<deadline {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(StreamEvent::Snapshot{snapshot,..}) if first.is_none()=>first=Some(serde_json::to_value(*snapshot).unwrap()),
            Ok(StreamEvent::Event{event,..})=>after.push(format!("{event:?}")),
            Ok(_)=>{},
            Err(_)=>if first.is_some() { break; },
        }
    }
    stop.shutdown();
    let first=first.expect("no first snapshot");
    assert!(whole(&first),"{first}");
    assert!(after.is_empty(),"events already in the snapshot were sent again: {after:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn proxy_replay_evicts_count_and_bytes_keeping_materialized_images(){
    tokio::time::timeout(Duration::from_secs(120),async{
    let computers=Box::new(TwoComputers::start("proxy-ring").await);
    let (_cid,sid,proxy)=remote_proxy(&computers,"imagecall").await;
    until_async(||async{computers.a.app_state().computers().unwrap().remotes.proxy_frame_facts(&proxy).await.is_some_and(|frames|frames.iter().any(|frame|frame.2>0))},"raster image materialized into the replay ring").await;
    let b=session_handle(&computers.b,&sid);
    let image_id=b.items().into_iter().find_map(|item|item.pointer("/images/0/id").and_then(Value::as_str).map(str::to_string)).expect("target image id");
    assert!(awui_core::image_store::stored_image(&image_id).is_some(),"target retains the source raster");
    let target_bytes=awui_core::image_store::stored_image(&image_id).unwrap().bytes;
    let original_url=format!("http://{}/api/images/{proxy}/{image_id}",computers.a.local_addr());
    for _ in 0..40 {b.send("manycalls");settled(&b).await;tokio::time::sleep(Duration::from_millis(150)).await;}
    until_async(||async{computers.a.app_state().computers().unwrap().remotes.proxy_frame_facts(&proxy).await.is_some_and(|frames|frames.len()>=awui_link::protocol::MAX_PROXY_FRAMES)},"count bound applied after live delivery").await;
    let facts=computers.a.app_state().computers().unwrap().remotes.proxy_frame_facts(&proxy).await.unwrap();
    let before=facts.last().map(|frame|frame.0).unwrap_or(0).max(computers.a.app_state().computers().unwrap().remotes.proxy_bounds(&proxy).await.unwrap().2 as u64);
    assert_eq!(facts.len(),awui_link::protocol::MAX_PROXY_FRAMES);
    assert!(facts.iter().map(|frame|frame.1).sum::<usize>()<=awui_link::protocol::MAX_PROXY_BYTES);
    let fetched=call(move||ureq::get(original_url).call().unwrap().into_body().read_to_vec().unwrap()).await;
    assert_eq!(fetched, target_bytes,"fetched raster must match the target's retained PNG bytes");
    assert!(fetched.starts_with(&[137,80,78,71,13,10,26,10]),"the image endpoint returned a non-PNG payload");
    b.send("imagecall");settled(&b).await;
    let live_image=b.snapshot().get("lastEventId").and_then(Value::as_u64).expect("target snapshot cursor");
    assert!(live_image>before,"the new target image must follow the retained cursor");
    until_async(||async{computers.a.app_state().computers().unwrap().remotes.proxy_bounds(&proxy).await.is_some_and(|bounds|bounds.2 as u64>=live_image)},"proxy cursor reaches the post-eviction image call").await;
    let delivered=computers.a.app_state().computers().unwrap().remotes.proxy_frame_facts(&proxy).await.unwrap();
    assert!(delivered.iter().any(|frame|frame.0>=before&&frame.2>0),"post-eviction image survived the bounded ring: {delivered:?}");
    for index in 0..80 {b.note(&format!("byte marker {index}: {}", "x".repeat(64*1024)),None);}
    until_async(||async{computers.a.app_state().computers().unwrap().remotes.proxy_bounds(&proxy).await.is_some_and(|bounds|bounds.1>=4*1024*1024&&bounds.1<=awui_link::protocol::MAX_PROXY_BYTES)},"byte-bounded live delivery").await;
    let facts=computers.a.app_state().computers().unwrap().remotes.proxy_frame_facts(&proxy).await.unwrap();
    assert!(facts.len()<=awui_link::protocol::MAX_PROXY_FRAMES);
    let bytes=facts.iter().map(|frame|frame.1).sum::<usize>();
    assert!(bytes<=awui_link::protocol::MAX_PROXY_BYTES,"replay bytes {bytes}");
    }).await.expect("linked proxy ring did not finish within 120 seconds");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_images_chunk_then_reject_nine_mib(){
    use base64::Engine as _;
    let computers=Box::new(TwoComputers::start("attachments").await);
    let (_cid,sid,proxy)=remote_proxy(&computers,"Attachment base").await;
    let encoded="iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPgkND4DwABvAFISqq5fQAAAABJRU5ErkJggg==";
    let response=http(&computers.a,"POST",&format!("/api/chats/{proxy}/messages"),Some(json!({"text":"one chunked image","images":[{"name":"large.png","mimeType":"image/png","data":encoded}]}))).await;
    assert_eq!(response.0,202,"{response:?}");
    let b=session_handle(&computers.b,&sid);settled(&b).await;
    let deadline=Instant::now()+Duration::from_secs(6);
    while !b.items().into_iter().any(|item|item["text"].as_str().is_some_and(|text|text.starts_with("one chunked image"))) {
        assert!(Instant::now()<deadline,"image prompt absent after accepted response: {}",serde_json::to_string_pretty(&b.items()).unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let item=b.items().into_iter().find(|item|item["text"].as_str().is_some_and(|text|text.starts_with("one chunked image"))).expect("image prompt");
    let id=item["images"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(id.len(),32);
    let origin=computers.a.local_addr();let url=format!("http://{origin}/api/images/{proxy}/{id}");
    let uploaded=computers.a.app_state().computers().unwrap().call::<_,awui_link::protocol::SessionUploadResponse>(&fp_of_b(&computers).await,awui_link::protocol::LinkMethod::SessionUpload,&awui_link::protocol::SessionUploadRequest{remote_chat_id:b.chat_id.clone(),name:"bits.png".into(),mime:"image/png".into(),bytes:encoded.to_owned(),upload_id:"cross-session".into(),index:0,total_bytes:base64::engine::general_purpose::STANDARD.decode(encoded).unwrap().len() as u64,last_chunk:true}).await.unwrap();
    let other=computers.session("b/allowed","Another chat for scope").await;
    let remote=session_handle(&computers.b,other["sessionId"].as_str().unwrap());
    let wrong=awui_link::protocol::SessionCommandRequest{remote_chat_id:remote.chat_id.clone(),command:awui_link::protocol::SessionCommand::Send{text:"reject this cross-session token".into(),images:vec![uploaded.id],mode:awui_link::protocol::SendMode::Normal},idempotency_key:"wrong-chat-token".into()};
    let a_fingerprint=computers.a_client.async_computers().await.unwrap().this_computer.fingerprint;
    let rejected=computers.b.app_state().computers().unwrap().call::<_,awui_link::protocol::SessionCommandResponse>(&a_fingerprint,awui_link::protocol::LinkMethod::SessionCommand,&wrong).await;
    assert!(rejected.unwrap_err().message().contains("forbidden:"));
    let fetched=call(move||ureq::get(url).call().unwrap().into_body().read_to_vec().unwrap()).await;
    assert_eq!(fetched,base64::engine::general_purpose::STANDARD.decode(encoded).unwrap());
    let huge=vec![0u8;9*1024*1024];
    let encoded=base64::engine::general_purpose::STANDARD.encode(huge);
    let refused=http(&computers.a,"POST",&format!("/api/chats/{proxy}/messages"),Some(json!({"text":"oversized","images":[{"mimeType":"image/png","data":encoded}]}))).await;
    assert_eq!(refused.0,413,"{refused:?}");
    assert!(b.items().iter().all(|item|item["text"]!="oversized"));
    let oversized=awui_link::protocol::SessionUploadRequest{remote_chat_id:b.chat_id.clone(),name:"too-big.png".into(),mime:"image/png".into(),bytes:"AA==".into(),upload_id:"too-big".into(),index:0,total_bytes:9*1024*1024,last_chunk:true};
    let refused=computers.a.app_state().computers().unwrap().call::<_,awui_link::protocol::SessionUploadResponse>(&fp_of_b(&computers).await,awui_link::protocol::LinkMethod::SessionUpload,&oversized).await;
    assert!(refused.is_err(),"target accepted a 9 MiB image");
    let _=fp_of_b(&computers).await;
}
async fn fp_of_b(computers:&TwoComputers)->String{computers.b_client.async_computers().await.unwrap().this_computer.fingerprint
}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn remote_link_loss_is_snapshot_data_not_a_settled_run(){
    let computers=Box::new(TwoComputers::start("loss-data").await);
    let (_cid,sid,proxy)=remote_proxy(&computers,"halfdone while offline").await;
    let b=session_handle(&computers.b,&sid);
    until_local(||b.items().iter().any(|item|item["text"]=="halfdone while offline"),"halfdone command streamed").await;
    assert!(matches!(b.status(),awui_harness::chats::Status::Running));
    b.abort();
    let fp=computers.b_client.async_computers().await.unwrap().this_computer.fingerprint;
    computers.a.app_state().computers().unwrap().manager.disconnect(&fp);
    computers.b.app_state().computers().unwrap().manager.stop_listener().await.unwrap();
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Offline)),Duration::from_secs(10)).await;
    let (_,snapshot)=get(&computers.a,&format!("/api/chats/{proxy}")).await;
    assert_eq!(snapshot["link"]["online"],false,"{snapshot}");
    assert!(snapshot["link"]["lastUpdateAt"].as_u64().is_some());
    assert!(snapshot["capabilities"]["readOnly"].as_bool().unwrap_or(false));
}
async fn repo(root:&std::path::Path)->String {
    std::fs::create_dir_all(root).unwrap();
    let options=awui_core::git::Options::default();
    for args in [vec!["init","-q"],vec!["config","user.email","l10@awui"],vec!["config","user.name","L10 tests"]] {
        let args=args.into_iter().map(str::to_string).collect::<Vec<_>>();awui_core::git::run(std::path::Path::new("git"),root,&args,options.clone()).await.unwrap();
    }
    std::fs::write(root.join("base.txt"),"base\n").unwrap();
    for args in [vec!["add","--all","--","."],vec!["commit","-qm","base"]] {
        let args=args.into_iter().map(str::to_string).collect::<Vec<_>>();awui_core::git::run(std::path::Path::new("git"),root,&args,options.clone()).await.unwrap();
    }
    root.to_string_lossy().into_owned()
}
async fn git_text(repo:&std::path::Path,args:&[&str])->String {
    let args=args.iter().map(|arg|(*arg).to_string()).collect::<Vec<_>>();
    awui_core::git::text(&awui_core::git::run(std::path::Path::new("git"),repo,&args,awui_core::git::Options::default()).await.unwrap()).trim().to_string()
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn files_never_follow_a_final_symlink_and_writes_are_target_paced(){
    let computers=Box::new(TwoComputers::start("l10-fs").await);
    computers.link_level(ComputerLevel::FullControl).await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    use awui_link::protocol::*;
    let folder=computers.root.join("b/allowed");std::fs::write(folder.join("ordinary.txt"),"inside").unwrap();
    #[cfg(unix)]std::os::unix::fs::symlink(computers.root.join("outside/private"),folder.join("outside")).unwrap();
    #[cfg(unix)]std::os::unix::fs::symlink(folder.join("ordinary.txt"),folder.join("alias.txt")).unwrap();
    let fp=fp_of_b(&computers).await;let service=computers.a.app_state().computers().unwrap();
    for path in [folder.join("outside"),folder.join("outside/secret.txt")] {
        let request=FsStatRequest{path:path.to_string_lossy().into_owned()};
        let result=service.call::<_,FsStatResponse>(&fp,LinkMethod::FsStat,&request).await;
        assert!(result.is_err(),"target followed {}",path.display());
    }
    use base64::Engine as _;
    let alias=service.call::<_,FsReadResponse>(&fp,LinkMethod::FsRead,&FsReadRequest{path:folder.join("alias.txt").to_string_lossy().into_owned(),offset:None,length:None}).await;
    assert!(alias.is_err(),"fs.read followed an in-root final symlink");
    let write=FsWriteRequest{path:folder.join("alias.txt").to_string_lossy().into_owned(),data:base64::engine::general_purpose::STANDARD.encode(b"replaced"),mode:FsWriteMode::Overwrite,expect_mtime_ms:None};
    assert!(service.call::<_,FsWriteResponse>(&fp,LinkMethod::FsWrite,&write).await.is_err(),"fs.write replaced a final symlink");
    let direct=service.call::<_,FsStatResponse>(&fp,LinkMethod::FsStat,&FsStatRequest{path:folder.join("ordinary.txt").to_string_lossy().into_owned()}).await.unwrap();
    assert_eq!(direct.kind,FsEntryType::File);
    for index in 0..33 {
        let path=folder.join(format!("written-{index}"));let write=FsWriteRequest{path:path.to_string_lossy().into_owned(),data:"eA==".into(),mode:FsWriteMode::Create,expect_mtime_ms:None};
        let result=service.call::<_,FsWriteResponse>(&fp,LinkMethod::FsWrite,&write).await;
        if index<31 {assert!(result.is_ok(),"write {index}: {result:?}");assert_eq!(std::fs::read_to_string(path).unwrap(),"x");}
        else {let error=result.expect_err("a write after the 32-call target window was accepted");assert!(error.message().contains("limit:"),"{error:?}");}
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn continue_on_carries_untracked_work_and_return_is_ref_only(){
    let computers=Box::new(TwoComputers::start("l10-continue").await);
    let (computer_id,_)=computers.link_level(ComputerLevel::FullControl).await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let a_repo=computers.root.join("a/workspace");let b_repo=computers.root.join("b/allowed");let outside_repo=computers.root.join("outside/private");repo(&a_repo).await;repo(&b_repo).await;repo(&outside_repo).await;
    std::fs::write(a_repo.join("base.txt"),"uncommitted\n").unwrap();std::fs::write(a_repo.join("untracked.txt"),"new work\n").unwrap();
    let source=computers.a_client.async_create_chat_with_message(&a_repo.to_string_lossy(),&json!({"harnessId":"fake"}),"Continue the linked work").await.unwrap();
    let source_chat=computers.a.app_state().chats().get(&source.chat_id).unwrap();
    let long="the earlier answer carries more than the 32,000-character briefing ever did ".repeat(900);
    source_chat.seed(vec![json!({"kind":"user","id":"u-1","text":"the first prompt"}),json!({"kind":"assistant","id":"a-1","text":long})]);
    let before_head=git_text(&a_repo,&["rev-parse","HEAD"]).await;let before_status=git_text(&a_repo,&["status","--porcelain"]).await;
    let response=http(&computers.a,"POST",&format!("/api/chats/{}/computers/{computer_id}/continue",source.chat_id),Some(json!({"targetRepo":b_repo.to_string_lossy(),"harness":"fake"}))).await;
    assert_eq!(response.0,201,"{response:?}");
    let continued_b=computers.b.app_state().chats().list().into_iter().find(|chat|chat.session_id()==response.1["snapshot"]["sessionId"].as_str().map(str::to_string)).expect("target chat is live before the response is returned");
    let items=continued_b.items();
    assert!(items.iter().any(|item|item["kind"]=="user"&&item["text"]=="the first prompt"),"the whole chat's first turn reached the target: {}",serde_json::to_string(&items).unwrap().chars().take(500).collect::<String>());
    assert!(items.iter().any(|item|item["kind"]=="assistant"&&item["text"].as_str().is_some_and(|text|text.contains(&long))),"the target received the whole chat, not the 32,000-character briefing");
    let worktree=PathBuf::from(response.1["worktree"].as_str().unwrap());
    assert!(worktree.starts_with(b_repo.join(".awui/worktrees")));
    assert_eq!(std::fs::read_to_string(worktree.join("untracked.txt")).unwrap(),"new work\n");
    assert_eq!(std::fs::read_to_string(worktree.join("base.txt")).unwrap(),"uncommitted\n");
    assert_eq!(git_text(&a_repo,&["rev-parse","HEAD"]).await,before_head);assert_eq!(git_text(&a_repo,&["status","--porcelain"]).await,before_status);
    std::fs::write(worktree.join("result.txt"),"finished remotely\n").unwrap();
    for args in [vec!["add","--all","--","."],vec!["commit","-qm","remote work"]] {git_text(&worktree,&args).await;}
    let continued=response.1["chatId"].as_str().unwrap();
    for field in ["repo","targetRepo"] {
        for supplied in [outside_repo.clone(),a_repo.join("..").join("workspace").join("..").join("..").join("outside/private")] {
            let refused=http(&computers.a,"POST",&format!("/api/chats/{continued}/bring-back"),Some(json!({field:supplied.to_string_lossy()}))).await;
            assert_eq!(refused.0,403,"{field} escaped the source repository: {refused:?}");
            assert_eq!(refused.1["code"],"folder_refused","{refused:?}");
            assert_eq!(git_text(&outside_repo,&["for-each-ref","refs/awui/from"]).await,"","the refused request wrote a ref: {refused:?}");
        }
    }
    #[cfg(unix)] {
        std::os::unix::fs::symlink(&a_repo,computers.root.join("a/source-alias")).unwrap();
        let back=http(&computers.a,"POST",&format!("/api/chats/{continued}/bring-back"),Some(json!({"targetRepo":computers.root.join("a/source-alias").to_string_lossy()}))).await;
        assert_eq!(back.0,200,"the real source repository through a symlink was refused: {back:?}");assert!(back.1["ref"].as_str().unwrap().starts_with("refs/awui/from/"));
    }
    let back=http(&computers.a,"POST",&format!("/api/chats/{continued}/bring-back"),Some(json!({"repo":a_repo.to_string_lossy()}))).await;
    assert_eq!(back.0,200,"{back:?}");assert!(back.1["ref"].as_str().unwrap().starts_with("refs/awui/from/"));
    let branches=git_text(&a_repo,&["for-each-ref","refs/heads"]).await;let index=std::fs::read(a_repo.join(".git/index")).unwrap();
    assert_eq!(git_text(&a_repo,&["rev-parse","HEAD"]).await,before_head);assert_eq!(git_text(&a_repo,&["status","--porcelain"]).await,before_status);
    assert_eq!(git_text(&a_repo,&["for-each-ref","refs/heads"]).await,branches);assert_eq!(std::fs::read(a_repo.join(".git/index")).unwrap(),index);
    let returned=git_text(&a_repo,&["show",&format!("{}:result.txt",back.1["ref"].as_str().unwrap())]).await;assert_eq!(returned,"finished remotely");
    assert_eq!(git_text(&outside_repo,&["for-each-ref","refs/awui/from"]).await,"");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn handoff_read_reads_a_continued_chat_source_over_the_link(){
    let computers=Box::new(TwoComputers::start("l10-handoff-source").await);
    let (computer_id,_)=computers.link_level(ComputerLevel::FullControl).await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let a_repo=computers.root.join("a/workspace");let b_repo=computers.root.join("b/allowed");repo(&a_repo).await;repo(&b_repo).await;
    let source=computers.a_client.async_create_chat_with_message(&a_repo.to_string_lossy(),&json!({"harnessId":"fake"}),"start the work").await.unwrap();
    let source_chat=computers.a.app_state().chats().get(&source.chat_id).unwrap();
    // Big enough that the seed folds its middle turn: only the first and last turns travel verbatim.
    let long="the folded answer ".repeat(45_000);
    source_chat.seed(vec![
        json!({"kind":"user","id":"u-1","text":"the kept first prompt"}),
        json!({"kind":"assistant","id":"a-1","text":"the kept first answer"}),
        json!({"kind":"user","id":"u-2","text":"the folded middle prompt"}),
        json!({"kind":"assistant","id":"a-2","text":long}),
        json!({"kind":"user","id":"u-3","text":"the kept last prompt"}),
    ]);
    let response=http(&computers.a,"POST",&format!("/api/chats/{}/computers/{computer_id}/continue",source.chat_id),Some(json!({"targetRepo":b_repo.to_string_lossy(),"harness":"fake"}))).await;
    assert_eq!(response.0,201,"{response:?}");
    let target_session=response.1["snapshot"]["sessionId"].as_str().expect("continued session id");
    let continued_b=computers.b.app_state().chats().list().into_iter().find(|chat|chat.session_id().as_deref()==Some(target_session)).expect("target chat is live");
    assert!(!continued_b.items().iter().any(|item|item["text"]==json!(long)),"the seed fold dropped the middle turn from what the target holds");
    let folded=computers.tool(&computers.b,continued_b.clone(),"handoff_read",json!({"turn":2})).await;
    assert!(folded.text.starts_with("From Fake · turn 2"),"{}",folded.text);
    assert!(folded.data["items"].as_array().is_some_and(|items|items.iter().any(|item|item["text"]==json!("the folded middle prompt"))),"the folded turn is read from the source over the link: {}",folded.data);
    assert!(folded.data["items"].as_array().is_some_and(|items|items.iter().any(|item|item["text"].as_str().is_some_and(|text|text.contains("the folded answer")&&text.contains("chars omitted")))),"the folded turn's long answer is bounded and returned: {}",folded.data);
    let first=computers.tool(&computers.b,continued_b.clone(),"handoff_read",json!({"turn":1})).await;
    assert!(first.text.starts_with("From Fake · turn 1"),"{}",first.text);
    assert_eq!(first.data["items"][0]["text"],"the kept first prompt");
    let missing=computers.tool_call(&computers.b,continued_b.clone(),"handoff_read",json!({"turn":9})).await.expect_err("a missing turn is refused");
    assert_eq!(missing.code,"no_such_turn","{missing:?}");
    let paged=computers.tool_call(&computers.b,continued_b,"handoff_read",json!({})).await;
    assert!(paged.is_ok(),"a page read over the link works: {paged:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn target_rejects_a_small_injected_package_cap(){
    let computers=Box::new(TwoComputers::start("l10-cap").await);
    computers.link_level(ComputerLevel::FullControl).await;
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    let target=computers.root.join("b/allowed");repo(&target).await;
    let service=computers.b.app_state().computers().unwrap();service.set_test_bundle_cap(32);
    let fp=fp_of_b(&computers).await;
    let error=computers.a.app_state().computers().unwrap().call::<_,awui_link::protocol::HandoffBeginResponse>(&fp,awui_link::protocol::LinkMethod::HandoffBegin,&awui_link::protocol::HandoffBeginRequest{repo_cwd:target.to_string_lossy().into_owned(),size:33,sha256:"0".repeat(64)}).await;
    assert!(error.is_err(),"target accepted a bundle above its injected cap");
    assert!(computers.root.join("b/state/link/handoff").read_dir().map(|mut entries|entries.next().is_none()).unwrap_or(true));
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn the_sweep_keeps_young_and_dirty_continuation_trees(){
    let computers=Box::new(TwoComputers::start("l10-sweep").await);
    let records=computers.root.join("b/state/link/handoffs.json");
    let base=repo(&computers.root.join("b/repo")).await;
    for (id,dirty,young) in [("ho_dirty",true,false),("ho_young",false,true),("ho_old",false,false)] {
        let worktree=computers.root.join(format!("b/repo/.awui/worktrees/continue-{id}"));std::fs::create_dir_all(worktree.parent().unwrap()).unwrap();
        git_text(std::path::Path::new(&base),&["update-ref",&format!("refs/awui/handoff/{id}"),"HEAD"]).await;
        git_text(std::path::Path::new(&base),&["worktree","add",&worktree.to_string_lossy(),"HEAD","--detach"]).await;
        if dirty {std::fs::write(worktree.join("new.txt"),"remote draft").unwrap();}
        let record=awui_core::bundle::Record{id:id.into(),computer:"A".into(),repo:PathBuf::from(&base),worktree,reference:format!("refs/awui/handoff/{id}"),created_at:if young{1_700_000_000_000}else{0}};
        let mut existing=awui_core::bundle::read_records(&records).await.unwrap_or_default();existing.push(record);awui_core::bundle::write_records(&records,existing).await.unwrap();
    }
    let sweep=awui_core::bundle::sweep(&records,1_700_000_001_000,7*86_400_000,None,false).await.unwrap();
    assert_eq!(sweep.removed.len(),1);assert_eq!(sweep.kept.len(),2);
    assert!(computers.root.join("b/repo/.awui/worktrees/continue-ho_dirty").exists());assert!(computers.root.join("b/repo/.awui/worktrees/continue-ho_young").exists());
    assert!(!computers.root.join("b/repo/.awui/worktrees/continue-ho_old").exists());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_change_on_a_linked_computer_arrives_while_connected() {
    let computers=Box::new(TwoComputers::start("overview-live").await);
    computers.link().await;
    let service=computers.a.app_state().computers().unwrap();
    // The first subscription answers with what is there already; only what follows is live.
    wait_for(||computers.a_client.computers().map(|reply|reply.computers[0].state==awui_client::ComputerState::Online),Duration::from_secs(5)).await;
    computers.session("b/allowed","before").await;
    let mut live=service.remotes.subscribe_overview();
    let native=computers.session("b/allowed","started while linked").await["sessionId"].as_str().unwrap().to_string();
    let arrived=async{loop{let event=live.recv().await.unwrap();if event["id"].as_str().is_some_and(|id|id.starts_with('@')&&id.ends_with(&native)){break event;}}};
    let event=tokio::time::timeout(Duration::from_secs(5),arrived).await.expect("the change never reached the other computer");
    assert_eq!(event["computer"]["name"],"B","{event}");
}
async fn overview_stream(server:&Server)->String {
    let origin=server.local_addr();
    tokio::task::spawn_blocking(move|| {
        let agent:ureq::Agent=ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into();
        let response=agent.get(format!("http://{origin}/api/overview/events")).call().unwrap();
        let buffer=&mut [0u8;8192];
        let mut parser=awui_api::FrameParser::new();
        let mut read=response.into_body().into_reader();
        loop {
            while let awui_api::ParseOutcome::Frame(frame)=parser.next().unwrap() {
                if frame.data.contains("computer")&&frame.data.contains("fake:") { return frame.data; }
            }
            let count=std::io::Read::read(&mut read,buffer).unwrap_or(0);
            if count==0 { break; }
            parser.push(&buffer[..count]).unwrap();
        }
        String::new()
    }).await.unwrap()
}
async fn start_l11(root:&PathBuf,side:&str,shell:&std::path::Path)->Server{
    let state=root.join(side).join("state");let config_dir=root.join(side).join("config");let home=root.join(side).join("home");
    for dir in [&state,&config_dir,&home]{std::fs::create_dir_all(dir).unwrap();}
    std::fs::write(config_dir.join("config.yml"),format!("link:\n  enabled: true\n  name: {}\n  reachable_on: 127.0.0.1:0\n  port: 0\n",side.to_uppercase())).unwrap();
    let env=Env::from_pairs(&[("HOST","127.0.0.1"),("PORT","0"),("HOME",home.to_str().unwrap()),("SHELL",shell.to_str().unwrap()),("AWUI_CONFIG_DIR",config_dir.to_str().unwrap()),("AWUI_STATE_DIR",state.to_str().unwrap()),("WORKSPACE_ROOTS",root.to_str().unwrap()),("AWUI_HERDR","0"),("AWUI_FAKE_DELAY_MS","0"),("AWUI_HARNESSES","fake"),("AWUI_TESTING","1")]);
    let config=load_config(&env,None).unwrap();let settings=awui_core::user_config::read_user_config(Some(&config_dir)).unwrap();
    let server=serve(config,settings,env).await.unwrap();
    let deadline=Instant::now()+Duration::from_secs(5);loop{let healthy={let server=Client::new(format!("http://{}",server.local_addr())).unwrap();call(move||server.health().is_ok()).await};if healthy{break;}assert!(Instant::now()<deadline,"health");tokio::time::sleep(Duration::from_millis(10)).await;}
    server
}

async fn l11_fixture(name:&str,ask_first:bool)->TwoComputers {
    let root=std::env::temp_dir().join(format!("awui-l11-{name}-{}",rand::random::<u64>()));
    for dir in ["b/allowed","outside/private","a/workspace"]{std::fs::create_dir_all(root.join(dir)).unwrap();}
    let shell=root.join("fake-shell.sh");
    // The poll-cancellation race uses a quiet child: output never completes a waiting poll.
    let script= if name=="poll-lease" { "#!/bin/sh\nexec cat\n" } else { "#!/bin/sh\nprintf 'started\\n' >> \"$HOME/spawns.log\"\nexec /bin/sh -i \"$@\"\n" };
    std::fs::write(&shell,script).unwrap();
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt as _; let mut mode=std::fs::metadata(&shell).unwrap().permissions();mode.set_mode(0o700);std::fs::set_permissions(&shell,mode).unwrap(); }
    let a=start_l11(&root,"a",&shell).await;let b=start_l11(&root,"b",&shell).await;
    let a_client=client(&a).await;let b_client=client(&b).await;
    let computers=TwoComputers{root,a,b,a_client,b_client};
    let folders=vec![computers.root.join("b").to_string_lossy().into_owned()];
    let code=computers.b_client.async_open_pairing(&PairingRequest{level:ComputerLevel::FullControl,folders,ttl:None}).await.unwrap();
    computers.a_client.async_link_computer(&code.code).await.unwrap();
    let b_peer=computers.b_client.async_computers().await.unwrap().computers.first().expect("B records A").id.clone();
    computers.b_client.async_patch_computer(&b_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{ask_first:Some(ask_first),..Default::default()}),..Default::default()}).await.unwrap();
    wait_for(||computers.a_client.computers().map(|reply|reply.computers.first().is_some_and(|computer|computer.state==awui_client::ComputerState::Online)),Duration::from_secs(5)).await;
    computers
}
async fn l11_workspace(server:&Server,folder:&std::path::Path)->String {
    client(server).await.open_workspace(folder.to_str().unwrap()).unwrap().id
}


async fn l11_open(computers:&TwoComputers,folder:&std::path::Path)->String {
    let workspace=l11_workspace(&computers.a,folder).await;
    computers.a_client.terminal_create_remote(&workspace,&awui_client::RemoteTerminalTarget{computer:computers.a_client.computers().unwrap().computers.first().expect("B linked").id.clone(),cwd:folder.to_string_lossy().into_owned(),client_request_id:None},80,24).unwrap().id
}

fn l11_spawn_count(computers:&TwoComputers)->usize {
    std::fs::read_to_string(computers.root.join("b/home/spawns.log")).map(|text|text.lines().count()).unwrap_or(0)
}


#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_terminal_echo_caps_and_typed_lifecycle(){
    let computers=l11_fixture("echo",false).await;
    let id=l11_open(&computers,&computers.root.join("b/allowed")).await;
    assert!(id.starts_with("term-"));
    until_local(||l11_spawn_count(&computers)==1,"target shell did not start").await;
    let workspace=l11_workspace(&computers.a,&computers.root.join("b/allowed")).await;
    let writer_client=computers.a_client.clone();let writer_workspace=workspace.clone();let writer_id=id.clone();
    let output=std::thread::spawn(move||{
        let (mut stream,stop)=awui_client::TerminalStream::open(&writer_client,&writer_workspace,&writer_id)?;
        writer_client.terminal_write(&writer_workspace,&writer_id,"printf 'l11-remote-echo\\n'\r")?;
        let until=Instant::now()+Duration::from_secs(8);let mut seen=String::new();
        while !seen.contains("l11-remote-echo") {
            assert!(Instant::now()<until,"remote echo did not arrive");
            match stream.next_frame()? {
                Some(frame)=>{if frame.event=="terminal"||frame.event=="replay"{seen.push_str(&frame.data);}},
                None=>std::thread::sleep(Duration::from_millis(20)),
            }
        }
        stop.shutdown();
        Ok::<_,awui_client::ClientError>(seen)
    }).join().unwrap().unwrap();
    assert!(output.contains("l11-remote-echo"));
    for _ in 0..3 { l11_open(&computers,&computers.root.join("b/allowed")).await; }
    until_local(||l11_spawn_count(&computers)==4,"four shells did not finish opening").await;
    assert_eq!(l11_spawn_count(&computers),4);
    let error=computers.a_client.terminal_create_remote(&workspace,&awui_client::RemoteTerminalTarget{computer:computers.a_client.computers().unwrap().computers.first().unwrap().id.clone(),cwd:computers.root.join("b/allowed").to_string_lossy().into_owned(),client_request_id:None},80,24).unwrap_err();
    assert!(error.to_string().contains("At most 4"),"{error}");
    let target_fp=fp_of_b(&computers).await;
    let service=computers.a.app_state().computers().unwrap();
    let list=service.call::<_,awui_link::protocol::TermListResponse>(&target_fp,awui_link::protocol::LinkMethod::TermList,&awui_link::protocol::EmptyRequest{}).await.unwrap();
    assert_eq!(list.terminals.len(),4);
    for terminal in list.terminals {
        service.call::<_,awui_link::protocol::EmptyResponse>(&target_fp,awui_link::protocol::LinkMethod::TermClose,&awui_link::protocol::TermCloseRequest{term_id:terminal.term_id,viewer_id:None}).await.unwrap();
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_see_sessions_outbound_grant_refuses_a_terminal_before_the_target(){
    let computers=l11_fixture("term-outbound",false).await;
    let workspace=l11_workspace(&computers.a,&computers.root.join("b/allowed")).await;
    let peer=computers.a_client.computers().unwrap().computers.first().unwrap().id.clone();
    let target=awui_client::RemoteTerminalTarget{computer:peer.clone(),cwd:computers.root.join("b/allowed").to_string_lossy().into_owned(),client_request_id:Some("term-outbound-key".into())};
    computers.a_client.async_patch_computer(&peer,&limit(Some(ComputerLevel::SeeSessions))).await.unwrap();
    let error=computers.a_client.terminal_create_remote(&workspace,&target,80,24).unwrap_err();
    assert!(error.to_string().contains("grant"),"a see-sessions outbound grant opened a terminal: {error}");
    assert_eq!(l11_spawn_count(&computers),0,"a refused linked terminal started a PTY");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_terminal_ask_denial_and_grants_never_spawn(){
    let computers=l11_fixture("denial",true).await;
    let workspace=l11_workspace(&computers.a,&computers.root.join("b/allowed")).await;
    let target=awui_client::RemoteTerminalTarget{computer:computers.a_client.computers().unwrap().computers.first().unwrap().id.clone(),cwd:computers.root.join("b/allowed").to_string_lossy().into_owned(),client_request_id:None};
    let pending=tokio::spawn({let client=computers.a_client.clone();let target=target.clone();let workspace=workspace.clone();async move{tokio::task::spawn_blocking(move||client.terminal_create_remote(&workspace,&target,80,24)).await.unwrap()}});
    let _b_peer=computers.b_client.computers().unwrap().computers.first().unwrap().id.clone();
    until_local(||computers.b_client.computers().map(|reply|!reply.approvals.is_empty()).unwrap_or(false),"target terminal approval was not raised").await;
    let request=computers.b_client.computers().unwrap();
    let deny=http(&computers.b,"POST",&format!("/api/computers/requests/{}/decline",request.approvals[0].id),Some(json!({}))).await;
    assert_eq!(deny.0,200,"{deny:?}");
    let pending=pending.await.unwrap().unwrap_err();
    assert!(pending.to_string().contains("denied")||pending.to_string().contains("approve")||pending.to_string().contains("owner"),"{pending}");
    assert_eq!(l11_spawn_count(&computers),0,"denied open started a PTY");
    let error=computers.a_client.terminal_create_remote(&workspace,&awui_client::RemoteTerminalTarget{computer:target.computer.clone(),cwd:computers.root.join("outside/private").to_string_lossy().into_owned(),client_request_id:None},80,24).unwrap_err();
    assert!(error.to_string().contains("granted")||error.to_string().contains("forbidden"),"{error}");
    assert_eq!(l11_spawn_count(&computers),0,"outside folder started a PTY");
    let peer=computers.a_client.computers().unwrap().computers.first().unwrap().id.clone();
    computers.a_client.async_patch_computer(&peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::RunAgents),..Default::default()}),outbound_limit:Some(Some(ComputerLevel::RunAgents)),..Default::default()}).await.unwrap();
    let b_peer=computers.b_client.computers().unwrap().computers.first().unwrap().id.clone();
    computers.b_client.async_patch_computer(&b_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{level:Some(ComputerLevel::RunAgents),..Default::default()}),..Default::default()}).await.unwrap();
    let error=computers.a_client.terminal_create_remote(&workspace,&target,80,24).unwrap_err();
    assert!(error.to_string().contains("term")||error.to_string().contains("grant")||error.to_string().contains("forbidden"),"{error}");
    assert_eq!(l11_spawn_count(&computers),0);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_terminal_detach_reaps_after_hour_and_attach_cancels(){
    let computers=l11_fixture("reap",false).await;
    let fp=fp_of_b(&computers).await;
    let a=computers.a.app_state().computers().unwrap();
    let b=computers.b.app_state().computers().unwrap();
    let id=l11_open(&computers,&computers.root.join("b/allowed")).await;
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    b.reap_terminals_at(now+3_600_001);
    assert!(b.terminal_lifecycle().is_empty(),"an unviewed remote shell did not reap after one hour");
    let second=l11_open(&computers,&computers.root.join("b/allowed")).await;
    let second_id=b.terminal_lifecycle()[0].0.clone();
    let attach=awui_link::protocol::TermAttachRequest{term_id:second_id.clone(),after_seq:0,viewer_id:"reopen-after-detach".into(),stream:None,wait:Some(false)};
    a.call::<_,awui_link::protocol::TermAttachResponse>(&fp,awui_link::protocol::LinkMethod::TermAttach,&attach).await.unwrap();
    assert_eq!(b.terminal_lifecycle().len(),1,"attach after a deadline opened another shell");
    assert_ne!(second, id);
    b.reap_terminals_at(now);
    assert_eq!(b.terminal_lifecycle().len(),1,"reattaching canceled the reap before its deadline");
    let another=awui_link::protocol::TermAttachRequest{term_id:second_id,after_seq:0,viewer_id:"poll-again".into(),stream:None,wait:Some(false)};
    a.call::<_,awui_link::protocol::TermAttachResponse>(&fp,awui_link::protocol::LinkMethod::TermAttach,&another).await.unwrap();
    let deadline=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64+3_600_001;
    b.reap_terminals_at(deadline);
    assert!(b.terminal_lifecycle().is_empty(),"last detached state: {:?}",b.terminal_lifecycle());
}




#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn cancelled_and_replaced_remote_polls_leave_no_target_viewer(){
    let computers=l11_fixture("poll-lease",false).await;
    let fp=fp_of_b(&computers).await;
    let a=computers.a.app_state().computers().unwrap();
    let b=computers.b.app_state().computers().unwrap();
    l11_open(&computers,&computers.root.join("b/allowed")).await;
    let target=b.terminal_lifecycle().into_iter().next().unwrap().0;
    let request=awui_link::protocol::TermAttachRequest{term_id:target.clone(),after_seq:0,viewer_id:"cancelled-lease".into(),stream:None,wait:Some(true)};
    let cancelled=tokio::spawn({let a=a.clone();let fp=fp.clone();let request=request.clone();async move{a.call::<_,awui_link::protocol::TermAttachResponse>(&fp,awui_link::protocol::LinkMethod::TermAttach,&request).await}});
    until_local(||b.terminal_lifecycle().iter().any(|(id,empty,detached)|id==&target&&!*empty&&!detached),"poll did not acquire its viewer").await;
    cancelled.abort();
    let _=cancelled.await;
    until_local(||b.terminal_lifecycle().iter().any(|(id,empty,detached)|id==&target&&*empty &&*detached),"cancelled poll kept its lease").await;

    let older=tokio::spawn({let a=a.clone();let fp=fp.clone();let request=request.clone();async move{a.call::<_,awui_link::protocol::TermAttachResponse>(&fp,awui_link::protocol::LinkMethod::TermAttach,&request).await}});
    until_local(||b.terminal_lifecycle().iter().any(|(id,empty,detached)|id==&target&&!*empty&&!detached),"older poll did not acquire its viewer").await;
    let newer=tokio::spawn({let a=a.clone();let fp=fp.clone();let request=request.clone();async move{a.call::<_,awui_link::protocol::TermAttachResponse>(&fp,awui_link::protocol::LinkMethod::TermAttach,&request).await}});
    until_local(||!older.is_finished(),"older poll should still await output while replaced").await;
    newer.abort();
    let _=newer.await;
    until_local(||b.terminal_lifecycle().iter().any(|(id,empty,detached)|id==&target&&!*empty&&!detached),"cancelled replacement detached the older viewer").await;
    older.abort();
    let _=older.await;
    until_local(||b.terminal_lifecycle().iter().any(|(id,empty,detached)|id==&target&&*empty&&*detached),"cancelled polls kept a target lease").await;
    b.reap_terminals_at(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64+3_600_001);
    assert!(b.terminal_lifecycle().is_empty(),"cancelled or replaced polls kept a target viewer");
}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_terminal_duplicate_open_is_one_pty_and_closed_receipt_is_final(){
    let computers=l11_fixture("idempotent",false).await;
    let workspace=l11_workspace(&computers.a,&computers.root.join("b/allowed")).await;
    let computer=computers.a_client.computers().unwrap().computers.first().unwrap().id.clone();
    let target=awui_client::RemoteTerminalTarget{computer,cwd:computers.root.join("b/allowed").to_string_lossy().into_owned(),client_request_id:Some("g3-same-open".into())};
    let mut opens=Vec::new();
    for _ in 0..8 {
        let client=computers.a_client.clone();let workspace=workspace.clone();let target=target.clone();
        opens.push(tokio::spawn(async move{tokio::task::spawn_blocking(move||client.terminal_create_remote(&workspace,&target,80,24)).await.unwrap()}));
    }
    let mut id=None;
    for open in opens { let answer=open.await.unwrap().unwrap();assert!(id.replace(answer.id.clone()).is_none_or(|previous|previous==answer.id)); }
    until_local(||l11_spawn_count(&computers)==1,"duplicate opens spawned more than one PTY").await;
    assert_eq!(l11_spawn_count(&computers),1);
    let fp=fp_of_b(&computers).await;
    let target_term=computers.b.app_state().computers().unwrap().terminal_lifecycle().into_iter().next().unwrap().0;
    computers.a.app_state().computers().unwrap().call::<_,awui_link::protocol::EmptyResponse>(&fp,awui_link::protocol::LinkMethod::TermClose,&awui_link::protocol::TermCloseRequest{term_id:target_term,viewer_id:None}).await.unwrap();
    let count=computers.b.app_state().terminals().count_for_test();
    assert_eq!(count,0,"target close left its PTY registered");
    let error=computers.a_client.terminal_create_remote(&workspace,&target,80,24).unwrap_err();
    assert!(error.to_string().contains("not_found"),"{error}");
    assert_eq!(l11_spawn_count(&computers),1);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn receipt_open_revalidates_revoked_folder_without_starting_a_shell(){
    let computers=l11_fixture("folder-revoked",false).await;
    let workspace=l11_workspace(&computers.a,&computers.root.join("b/allowed")).await;
    let computer=computers.a_client.computers().unwrap().computers.first().unwrap().id.clone();
    let target=awui_client::RemoteTerminalTarget{computer,cwd:computers.root.join("b/allowed").to_string_lossy().into_owned(),client_request_id:Some("g3-revoked-folder".into())};
    computers.a_client.terminal_create_remote(&workspace,&target,80,24).unwrap();
    until_local(||l11_spawn_count(&computers)==1,"receipt fixture did not record its initial shell").await;
    std::fs::create_dir_all(computers.root.join("b/not-granted")).unwrap();
    let b_peer=computers.b_client.computers().unwrap().computers.first().unwrap().id.clone();
    computers.b_client.async_patch_computer(&b_peer,&ComputerPatch{grant:Some(awui_client::GrantPatch{folders:Some(vec![computers.root.join("b/not-granted").to_string_lossy().into_owned()]),ask_first:Some(false),..Default::default()}),..Default::default()}).await.unwrap();
    let removed=computers.a_client.terminal_create_remote(&workspace,&target,80,24).unwrap_err();
    assert!(removed.to_string().contains("forbidden"),"{removed}");
    assert_eq!(l11_spawn_count(&computers),1,"the receipt bypassed the revoked path");
    let before=computers.b.app_state().terminals().count_for_test();
    let reopened=computers.a_client.terminal_create_remote(&workspace,&target,80,24).unwrap_err();
    assert!(reopened.to_string().contains("forbidden"),"{reopened}");
    assert_eq!(computers.b.app_state().terminals().count_for_test(),before);
    assert_eq!(l11_spawn_count(&computers),1);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn linked_terminal_replays_binary_pages_then_ordered_zero_exit(){
    use base64::{Engine as _,engine::general_purpose::STANDARD};
    use awui_link::protocol::*;
    let computers=l11_fixture("retained-events",false).await;
    let fp=fp_of_b(&computers).await;
    let service=computers.a.app_state().computers().unwrap();
    let folder=computers.root.join("b/allowed");
    let id=service.call::<_,TermOpenResponse>(&fp,LinkMethod::TermOpen,&TermOpenRequest{cwd:folder.to_string_lossy().into(),cols:80,rows:24,client_request_id:None}).await.unwrap().term_id;
    service.call::<_,EmptyResponse>(&fp,LinkMethod::TermInput,&TermInputRequest{term_id:id.clone(),data:STANDARD.encode("printf 'retained-zero-exit\\n'; head -c 2400000 /dev/zero; exit 0\r"),viewer_id:None}).await.unwrap();
    let mut attach=TermAttachRequest{term_id:id.clone(),after_seq:0,viewer_id:"retained-pages".into(),stream:None,wait:Some(false)};
    // Delay the first viewer so the target has retained, and evicted, a large queued stream.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let deadline=Instant::now()+Duration::from_secs(15);
    let mut binary=false;let mut after=0;let mut exit=None;let mut pages=0;let mut retained=0;let mut retained_gap=false;
    loop {
        let page=service.call::<_,TermAttachResponse>(&fp,LinkMethod::TermAttach,&attach).await.unwrap();
        assert!(page.fits_response(1));
        retained_gap|=page.gap;
        assert!(page.output.windows(2).all(|pair|pair[0].seq < pair[1].seq));
        assert!(page.output.iter().all(|frame|frame.seq > after));
        after=page.replayed;
        attach.after_seq=after;
        pages+=1;
        if page.output.is_empty() && exit.is_none() {
            assert!(Instant::now()<deadline,"binary stream did not end in a retained exit(0)");
            tokio::time::sleep(Duration::from_millis(10)).await;
            continue;
        }
        for frame in page.output {
            if frame.is_exit(){assert_eq!(frame.code,Some(0));exit=Some(frame.seq);continue;}
            assert!(exit.is_none(),"ordinary output followed exit(0)");
            let bytes=STANDARD.decode(&frame.data).unwrap();
            assert!(!bytes.is_empty());
            if bytes.contains(&0) { binary=true; }
            retained+=bytes.len();
        }
        service.call::<_,EmptyResponse>(&fp,LinkMethod::Ping,&EmptyRequest{}).await.unwrap();
        if exit.is_some() {break;}
        assert!(Instant::now()<deadline,"binary stream did not end in a retained exit(0)");
    }
    assert!(binary&&retained_gap,"binary={binary} gap={retained_gap}"); assert!(pages >= 2); assert!(retained>=800000);
    assert!(attach.after_seq == exit.unwrap(), "the consumed page includes the distinct pending zero-exit sequence");
    let repeat=service.call::<_,TermAttachResponse>(&fp,LinkMethod::TermAttach,&TermAttachRequest{after_seq:exit.unwrap(),..attach}).await.unwrap();
    assert!(repeat.output.is_empty()&&repeat.replayed==exit.unwrap());
    // The queued events survive a disconnected viewer and arrive through the SSE proxy exactly once.
    let workspace=l11_workspace(&computers.a,&folder).await;
    let proxy=computers.a_client.terminal_create_remote(&workspace,&awui_client::RemoteTerminalTarget{computer:computers.a_client.computers().unwrap().computers.first().unwrap().id.clone(),cwd:folder.to_string_lossy().into_owned(),client_request_id:None},80,24).unwrap().id;
    computers.a_client.terminal_write(&workspace,&proxy,"printf queued-proxy-marker; exit 0\r").unwrap();
    let stream=std::thread::spawn({let client=computers.a_client.clone();let workspace=workspace.clone();let proxy=proxy.clone();move||{
        let (mut stream,_stop)=awui_client::TerminalStream::open(&client,&workspace,&proxy).unwrap();
        let deadline=Instant::now()+Duration::from_secs(15);
        let mut text=String::new();
        while Instant::now()<deadline {match stream.next_frame().unwrap(){
            Some(frame) if frame.event=="exit"=>{let code=serde_json::from_str::<Value>(&frame.data).unwrap()["code"].as_i64();let printed=text.matches("queued-proxy-marker").count()-text.matches("printf queued-proxy-marker").count();assert!(printed==1&&code==Some(0),"printed {printed} times, code {code:?}: {text:?}");return true;},
            Some(frame) if frame.event=="terminal"||frame.event=="replay"=>text.push_str(serde_json::from_str::<Value>(&frame.data).unwrap()["text"].as_str().unwrap_or("")),
            _=>{},
        }}
        panic!("queued marker and exit not found in SSE: {text}");
    }}).join().unwrap();
    assert!(stream,"terminal code 0 did not reach SSE");    service.call::<_,EmptyResponse>(&fp,LinkMethod::Ping,&EmptyRequest{}).await.unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn awui_link_zero_disables_computers_despite_link_config() {
    // One server with link: enabled in config.yml but AWUI_LINK=0: the feature stays
    // unarmed, /api/computers says so, and no link listener or identity is made.
    let root=std::env::temp_dir().join(format!("awui-two-link-off-{}-{}",std::process::id(),rand::random::<u64>()));
    std::fs::create_dir_all(root.join("a/workspace")).unwrap();
    let server=start(&root,"link-off").await;
    let (status,answer)=get(&server,"/api/computers").await;
    assert_eq!(status,404,"{answer:?}");
    assert_eq!(answer["code"],"computers_off","{answer:?}");
    assert!(!root.join("a/state/link").exists(),"an off server made link state: {:?}",std::fs::read_dir(root.join("a/state/link")));
    server.shutdown();
    tokio::time::timeout(Duration::from_secs(10),server).await.unwrap().unwrap();
    let _=std::fs::remove_dir_all(&root);
}

fn adapter_workspace(root:&PathBuf,folder:&str)->awui_core::workspaces::WorkspaceInfo{let path=root.join(folder).canonicalize().unwrap();awui_core::workspaces::WorkspaceInfo{id:awui_core::workspaces::workspace_id(&path),name:path.file_name().map(|name|name.to_string_lossy().into_owned()).unwrap_or_default(),path:path.to_string_lossy().into_owned(),direnv:None}}
fn session_handle(server:&Server,session:&str)->std::sync::Arc<awui_harness::chats::Chat>{
    let native=session.split_once(':').map(|(_,native)|native).unwrap_or(session);
    server.app_state().chats().live_for("fake",native).expect("target live chat")
}
async fn settled(chat:&std::sync::Arc<awui_harness::chats::Chat>){let until=Instant::now()+Duration::from_secs(5);while chat.status()!=awui_harness::chats::Status::Idle{assert!(Instant::now()<until);tokio::time::sleep(Duration::from_millis(10)).await;}}
async fn settled_with_being_held(chat:&std::sync::Arc<awui_harness::chats::Chat>,text:&str){
    if text.contains("halfdone") {
        until_local(||chat.items().iter().any(|item|item["text"]==text),"halfdone tool").await;
    } else {settled(chat).await;}
}
fn item_text(item:&awui_client::ChatItem)->Option<String>{match item{awui_client::ChatItem::User(user)=>Some(user.text.clone()),_=>None}}
fn encoded_text(value:&str)->Option<String>{let value:Value=serde_json::from_str(value).ok()?;value.pointer("/item/text").or_else(||value.pointer("/text")).and_then(Value::as_str).map(str::to_string)}
/// How often a report woke its parent. The wake is sent after the task's result is stored, so the first is waited
/// for; a duplicate gets a moment to show itself.
async fn settled_wakes(parent:&awui_harness::chats::Chat,report:&str)->usize {
    let count=||parent.items().into_iter().filter(|item|item["kind"]=="user"&&item["text"].as_str().is_some_and(|text|text.contains(report))).count();
    let deadline=Instant::now()+Duration::from_secs(15);
    while count()==0&&Instant::now()<deadline{tokio::time::sleep(Duration::from_millis(20)).await;}
    tokio::time::sleep(Duration::from_millis(200)).await;
    count()
}
async fn wait_for(mut predicate:impl FnMut()->Result<bool,awui_client::ClientError>,timeout:Duration){let deadline=Instant::now()+timeout;loop{if predicate().unwrap_or(false){return;}assert!(Instant::now()<deadline,"condition did not settle");tokio::time::sleep(Duration::from_millis(20)).await;}}
async fn http(server:&Server,method:&str,path:&str,body:Option<Value>)->(u16,Value){request(server,method,path,body).await}
async fn get(server:&Server,path:&str)->(u16,Value){request(server,"GET",path,None).await}
async fn request(server:&Server,method:&str,path:&str,body:Option<Value>)->(u16,Value){
    let url=format!("http://{}{}",server.local_addr(),path);let method=method.to_string();let body=body.map(|body|body.to_string());
    tokio::task::spawn_blocking(move||{
                let agent:ureq::Agent=ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let answer=match method.as_str(){"POST"=>agent.post(&url).header("Content-Type","application/json").send(body.unwrap_or_else(||"{}".into())),"GET"=>agent.get(&url).call(),"PATCH"=>agent.patch(&url).header("Content-Type","application/json").send(body.unwrap_or_else(||"{}".into())),"DELETE"=>agent.delete(&url).call(),_=>unreachable!()}.unwrap();
        let status=answer.status().as_u16();let text=answer.into_body().read_to_string().unwrap();(status,serde_json::from_str(&text).unwrap_or_else(|_|json!({"raw":text})))
    }).await.unwrap()
}
