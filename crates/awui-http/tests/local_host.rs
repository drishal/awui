//! Target-side linked-computer reads against a real app and its deterministic fake harness.
//! No server socket is opened: the page is the trait output and the genuine chat streams.
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};

use awui_core::{config::{Env, load_config}, workspaces::Workspaces};
use awui_harness::{chats::{Chat, Chats, Status}, fake::FakeAdapter, types::Adapter};
use awui_http::{app::{AppOptions, AppState, build_app}, boards::Board, computers::{Computers, LinkSettings, local_host::LocalComputerHost}, invites::InviteStore, orchestration::OrchestrationService, terminal::Terminals};
use awui_link::{grants::Grant, protocol::*};
use serde_json::json;

struct Fixture { root: PathBuf, state: AppState, adapter: Arc<dyn Adapter> }
impl Drop for Fixture { fn drop(&mut self) { let _=std::fs::remove_dir_all(&self.root); } }

async fn fixture() -> Fixture {
    let root=std::env::temp_dir().join(format!("awui-local-host-{}",rand::random::<u64>()));
    for dir in ["one","two","state"] {std::fs::create_dir_all(root.join(dir)).unwrap();}
    let env=Env::from_pairs(&[("HOME",root.to_str().unwrap()),("AWUI_CONFIG_DIR",""),("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),("WORKSPACE_ROOTS",root.to_str().unwrap()),("AWUI_HERDR","0"),("AWUI_FAKE_DELAY_MS","0")]);
    let config=load_config(&env,None).unwrap();
    let(workspaces,warnings)=Workspaces::create(std::slice::from_ref(&root),root.clone()).await;assert!(warnings.is_empty(),"{warnings:?}");

    let adapter:Arc<dyn Adapter>=Arc::new(FakeAdapter::default());
    let chats=Arc::new(Chats::new());chats.set_self();
    let runner=||awui_core::github::Runner::new("gh","git");
    let orchestration=OrchestrationService::open(chats.clone(),vec![adapter.clone()],&config.state_dir,4783,Arc::new(||(Default::default(),Vec::new())),Arc::new(|_|{})).await.unwrap();
    let options=AppOptions {config:config.clone(),web:Default::default(),secret:vec![7;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(Terminals::new()),workspaces:Arc::new(workspaces),chats,harnesses:vec![adapter.status(),FakeAdapter::new(Some("fake-no-seed"),Some("Fake No Seed")).status()],adapters:vec![adapter.clone(),Arc::new(FakeAdapter::new(Some("fake-no-seed"),Some("Fake No Seed"))) as Arc<dyn Adapter>],orchestration:Some(orchestration),trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("stacks.json"))),github:runner(),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};
    let state=build_app(options,InviteStore::open(None),Board::open(None),awui_core::saved_prompts::SavedPrompts::open(None)).1;
    let computers=Computers::open(state.clone(),LinkSettings{enabled:true,name:"Desk".into(),reachable_on:Some("127.0.0.1:0".into()),socket:"127.0.0.1:0".parse().unwrap()}).unwrap();
    state.set_computers(computers).unwrap();
    Fixture{root,state,adapter}
}

impl Fixture {
    fn host(&self, folders: Vec<PathBuf>) -> LocalComputerHost {
        let mut grant=Grant::new(Level::SeeSessions);grant.folders=folders;
        LocalComputerHost::named(self.state.clone(),grant,"Desk")
    }
    fn task_host(&self, caller:&str) -> LocalComputerHost {
        let mut grant=Grant::new(Level::RunAgents);grant.folders=vec![self.root.join("one")];grant.ceiling=Some(PermissionCeiling::AutoEdit);grant.max_tasks=Some(1);
        LocalComputerHost::named(self.state.clone(),grant,"Desk").with_caller(caller.into())
    }
    async fn session(&self, project: &str, prompt: &str) -> Arc<Chat> {
        let workspace=self.state.workspaces().open(self.root.join(project).to_str().unwrap()).await.unwrap();
        let chat=self.state.chats().create(self.adapter.as_ref(),workspace);
        chat.send(prompt);settled(&chat).await;chat
    }
}
/// Idle, and the run's last frame out: a chat reads idle a moment before it publishes that and its todos.
async fn settled(chat:&Arc<Chat>) {
    let start=Instant::now();
    while chat.status()!=Status::Idle||chat.subscribe(Some(chat.last_event_id().saturating_sub(1))).0.last().is_none_or(|frame|frame.event()["type"]!="todos") {assert!(start.elapsed()<Duration::from_secs(8),"fake chat did not settle");tokio::time::sleep(Duration::from_millis(10)).await;}
}
async fn task_settled(app:&Fixture,id:&str) {
    let child=app.state.chats().get(id).unwrap();
    settled(&child).await;
    let store=awui_core::orchestration_store::TaskStore::at(app.root.join("state/orchestration/tasks.json"));
    let deadline=Instant::now()+Duration::from_secs(8);
    loop {
        if store.load().await.unwrap().tasks.iter().any(|task|task.child_chat_id.as_ref().is_some_and(|child|child.as_str()==id)&&!task.state.is_live()){break;}
        assert!(Instant::now()<deadline,"the completed root did not reach the durable store");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
fn attach(session_id:&str,after_seq:Option<u64>)->SessionAttachRequest {SessionAttachRequest{session_id:session_id.into(),after_seq,stream:None}}
fn list(limit:Option<usize>)->SessionListRequest {SessionListRequest{limit}}
fn history(session_id:&str,tail:bool)->SessionHistoryRequest {SessionHistoryRequest{session_id:session_id.into(),tail,head_chars:None,tail_chars:None}}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn an_attach_reuses_one_live_chat_and_replays_after_its_cursor() {
    let app=fixture().await;let host=app.host(vec![app.root.clone()]);let chat=app.session("one","first").await;
    let sid=chat.session_id().unwrap();let first=host.attach_stream(attach(&sid,None)).await.unwrap();
    assert!(first.response.reset);assert_eq!(first.response.snapshot.session_id.as_deref(),Some(sid.as_str()));
    let head=first.replay.last().unwrap().id;
    let head_ids=first.replay.iter().map(|frame|frame.id).collect::<Vec<_>>();assert!(head_ids.windows(2).all(|window|window[0]<window[1]));
    let resumed=host.attach_stream(attach(&sid,Some(head))).await.unwrap();
    assert!(!resumed.response.reset);assert_eq!(resumed.response.remote_chat_id,first.response.remote_chat_id);assert_eq!(app.state.chats().live_for("fake",sid.strip_prefix("fake:").unwrap()).unwrap().chat_id,first.response.remote_chat_id,"one writer per native session");
    assert!(resumed.replay.is_empty(), "the genuine ring is authoritative: {head:?}, then {:?}",resumed.replay);assert_eq!(resumed.response.seq,head);
    drop(resumed.live);drop(head_ids);
    chat.send("second");settled(&chat).await;
    let after=host.attach_stream(attach(&sid,Some(head))).await.unwrap();
    assert_eq!(after.replay.first().map(|frame|frame.id),Some(head+1));assert!(after.replay.iter().map(|frame|frame.id).eq((head+1)..=after.response.seq));
    assert!(after.response.snapshot.items.is_empty(), "replay does not reconstruct a false full snapshot");
    assert_eq!(after.response.snapshot.capabilities.get("readOnly"),Some(&true));
    assert!(after.response.snapshot.capabilities.get("supportsProjectFolders")==Some(&true));
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_cursor_ahead_of_the_ring_returns_a_reset_snapshot() {
    let app=fixture().await;let host=app.host(vec![app.root.clone()]);let chat=app.session("one","cursor").await;
    let answer=host.attach_stream(attach(&chat.session_id().unwrap(),Some(u64::MAX))).await.unwrap();
    assert!(answer.response.reset);assert_ne!(answer.response.seq,u64::MAX);assert!(answer.replay.is_empty());
    assert!(!answer.response.snapshot.items.is_empty());
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_cold_attach_opens_one_native_session_then_only_attaches() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);let chat=app.session("one","Cold reopen").await;let sid=chat.session_id().unwrap();
    app.state.chats().remove(&chat.chat_id);chat.dispose("Reopen outside the harness");
    assert_eq!(app.state.chats().list().len(),0);
    let first=host.attach_stream(attach(&sid,None)).await.unwrap();
    assert_eq!(app.state.chats().list().len(),1);assert_ne!(first.response.remote_chat_id,chat.chat_id);
    let repeat=host.attach_stream(attach(&sid,None)).await.unwrap();
    assert_eq!(repeat.response.remote_chat_id,first.response.remote_chat_id);assert_eq!(app.state.chats().list().len(),1);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn an_expired_replay_cursor_forces_a_fresh_snapshot() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);let chat=app.session("one","ring start").await;
    let sid=chat.session_id().unwrap();chat.abort();
    for _ in 0..80 {chat.send("manycalls");settled(&chat).await;}
    let head=chat.last_event_id();
    assert!(head>4_096,"manycalls must truly cross the ring: {head}");
    let expired=host.attach_stream(attach(&sid,Some(1))).await.unwrap();
    assert!(expired.response.reset);assert!(expired.replay.is_empty());assert!(!expired.response.snapshot.items.is_empty());
    let on_ring=host.attach_stream(attach(&sid,Some(head))).await.unwrap();assert!(!on_ring.response.reset);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn listings_are_confined_to_the_grants_real_project_intersection() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);
    let allowed=app.session("one","Allowed project").await;let other=app.session("two","Outside project").await;
    let response=host.session_list(list(None)).await.unwrap();
    assert!(response.sessions.iter().all(|row|row.workspace_id==allowed.workspace.id), "{response:?}");
    assert!(response.sessions.iter().all(|row|!row.title.contains("Outside")));assert!(response.sessions.iter().any(|row|row.id==allowed.session_id().unwrap()));
    let _=other;assert!(response.workspaces.iter().all(|folder|folder.path.starts_with(app.root.join("one").to_str().unwrap())));
    let outside=SessionHistoryRequest{session_id:other.session_id().unwrap(),tail:false,head_chars:None,tail_chars:None};
    assert_eq!(host.session_history(outside).await.unwrap_err().code,ErrorCode::NotFound);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_session_list_page_is_sorted_bounded_and_titles_are_trimmed() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);
    let unsent=app.state.chats().create(app.adapter.as_ref(),app.state.workspaces().open(app.root.join("one").to_str().unwrap()).await.unwrap());
    let long="t".repeat(300);unsent.seed(vec![json!({"kind":"user","id":"long-user","text":long})]);unsent.mark_running();
    let listed=host.session_list(list(Some(0))).await.unwrap_err();assert_eq!(listed.code,ErrorCode::InvalidParams);
    let listed=host.session_list(list(Some(1))).await.unwrap();
    assert!(listed.sessions[0].title_within_bound());assert_eq!(listed.sessions.len(),1);
    assert_eq!(listed.sessions[0].title.chars().count(),80,"the genuine chat's own title is bounded by its source");
    let typed=host.session_list(list(Some(1))).await.unwrap();
    assert!(typed.sessions[0].title_within_bound());assert_eq!(typed.sessions.len(),1);
    let encoded=serde_json::to_vec(&typed).unwrap();assert!(encoded.len()<MAX_FRAME_BYTES);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn input_shapes_are_bounded_and_repeated_detach_is_harmless() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);let chat=app.session("one","Inputs").await;
    assert_eq!(host.session_attach(attach(&chat.session_id().unwrap(),Some(1))).await.unwrap_err().code,ErrorCode::Conflict);
    let valid=host.session_attach(attach(&chat.session_id().unwrap(),None)).await.unwrap();assert!(valid.reset);
    assert_eq!(host.session_attach(attach("",None)).await.unwrap_err().code,ErrorCode::InvalidParams);
    assert_eq!(host.session_history(history("no-native-prefix",false)).await.unwrap_err().code,ErrorCode::InvalidParams);
    assert_eq!(host.session_history(SessionHistoryRequest{session_id:chat.session_id().unwrap(),tail:false,head_chars:Some(0),tail_chars:None}).await.unwrap_err().code,ErrorCode::InvalidParams);
    assert!(host.session_detach(SessionDetachRequest{remote_chat_id:valid.remote_chat_id.clone()}).await.is_ok());
    assert!(host.session_detach(SessionDetachRequest{remote_chat_id:valid.remote_chat_id}).await.is_ok());
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn a_handover_lease_reads_recorded_history_without_opening_a_writer() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);let chat=app.session("one","Sent before lease").await;let sid=chat.session_id().unwrap();
    let native=sid.strip_prefix("fake:").unwrap().to_string();app.state.chats().remove(&chat.chat_id);chat.dispose("Handed to terminal");app.state.handovers().set(&sid,"fake --resume private-work");
    let before=app.state.chats().list().len();
    let mut read=host.attach_stream(attach(&sid,None)).await.unwrap();
    assert!(read.read_only);assert!(read.response.reset);assert!(matches!(read.live.try_recv(),Err(tokio::sync::broadcast::error::TryRecvError::Closed)));
    assert_eq!(app.state.chats().list().len(),before);assert!(app.state.chats().live_for("fake",&native).is_none());
    let wire=serde_json::to_string(&read.response.snapshot).unwrap();
    assert!(read.response.snapshot.extra.get("readOnly")==Some(&json!(true)));assert!(!wire.contains("private-work"));assert!(!wire.contains(app.root.to_str().unwrap()));
    let history=host.session_history(history(&sid,false)).await.unwrap();assert!(history.history.items.iter().any(|item|item["text"]=="Sent before lease"));
    assert_eq!(app.state.chats().list().len(),before);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn project_matching_uses_real_remotes_and_keeps_basename_fallback() {
    let app=fixture().await;let mut grant=Grant::new(Level::RunAgents);grant.folders=vec![app.root.clone()];let host=LocalComputerHost::named(app.state.clone(),grant,"Desk");
    for project in ["one","two"] {
        let args=vec!["init".into(),"-q".into()];awui_core::git::run(std::path::Path::new("git"),&app.root.join(project),&args,awui_core::git::Options::default()).await.unwrap();
    }
    let args=vec!["config".into(),"remote.origin.url".into(),"git@example.test:owner/awui.git".into()];
    awui_core::git::run(std::path::Path::new("git"),&app.root.join("one"),&args,awui_core::git::Options::default()).await.unwrap();
    let remote=host.projects_match(ProjectsMatchRequest{remote_urls:vec!["git@example.test:owner/awui".into()],basename:"one".into()}).await.unwrap();
    assert_eq!(remote.projects.iter().map(|project|project.name.as_str()).collect::<Vec<_>>(),vec!["one"]);
    let basename=host.projects_match(ProjectsMatchRequest{remote_urls:Vec::new(),basename:"two".into()}).await.unwrap();
    assert_eq!(basename.projects.iter().map(|project|project.name.as_str()).collect::<Vec<_>>(),vec!["two"]);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn no_read_permission_means_no_session_lookup_and_no_overview_rows() {
    let app=fixture().await;let chat=app.session("one","private session").await;
    let mut grant=Grant::new(Level::NotAllowed);grant.folders=vec![app.root.clone()];let host=LocalComputerHost::named(app.state.clone(),grant,"Desk");
    for error in [host.session_list(list(None)).await.unwrap_err(),host.session_history(history(&chat.session_id().unwrap(),false)).await.unwrap_err(),host.attach_stream(attach(&chat.session_id().unwrap(),None)).await.unwrap_err()] {assert_eq!(error.code,ErrorCode::Forbidden);}
    let overview=host.subscribe_overview_stream().await.unwrap();assert!(overview.response.replayed.is_empty());
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn an_overview_initial_page_is_metadata_only_and_has_a_true_replay_cursor() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);let workspace=app.state.workspaces().open(app.root.join("one").to_str().unwrap()).await.unwrap();
    let subscription=app.state.chats().create(app.adapter.as_ref(),workspace);app.state.chats().announce(&subscription);
    let overview=host.subscribe_overview_stream().await.unwrap();assert!(overview.response.reset);assert!(overview.response.replayed.iter().any(|event|event.summary.live_chat_id.as_deref()==Some(subscription.chat_id.as_str())),"{:?}",overview.response);
    assert!(overview.response.replayed.iter().all(|event|event.kind=="session"));assert_eq!(overview.response.cursor,app.state.chats().overview_head());
    let living=overview.live;drop(living);
    let info=host.link_info().await.unwrap();assert_eq!(info.proto,1);assert_eq!(info.name,"Desk");assert_eq!(info.capabilities,vec![Capability::Discover,Capability::SessionsRead]);assert!(info.harnesses.iter().any(|harness|harness.id=="fake"));
}

fn task_request(root:&std::path::Path,id:&str,brief:&str)->TaskOpenRequest {
    TaskOpenRequest{routing:TaskRouting{computer:None,folder:Some(root.join("one").to_string_lossy().into_owned())},launch:TaskLaunch{harness_id:"fake".into(),workspace_path:root.join("one").to_string_lossy().into_owned(),model:None,thinking_level:None,role:None,role_decides:false,isolation:TaskIsolation::None,read_only:true,write_scope:None},brief:Some(brief.into()),client_request_id:id.into(),remaining_depth:2,parent_title:Some("Leader".into())}
}
fn decision(id:&str,brief:&str)->TaskDecisionRequest {
    TaskDecisionRequest{remote_task_id:id.into(),decision:Decision{decision_id:brief.into(),question:"Approve this target?".into(),message:None,kind:DecisionKind::Confirm,options:Vec::new()}}
}
fn answer(id:&str)->TaskDecisionAnswerRequest {
    TaskDecisionAnswerRequest{remote_task_id:id.into(),decision_id:"approval".into(),answer:InteractionAnswer::Confirm{confirmed:false},outcome:Some("Denied".into()),denial_reason:Some("Not yours".into())}
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn task_open_enforces_harness_ceiling_and_max_tasks() {
    let app=fixture().await;
    let mut harness=Grant::new(Level::RunAgents);harness.folders=vec![app.root.join("one")];harness.harnesses=vec!["other".into()];
    let harness=LocalComputerHost::named(app.state.clone(),harness,"Desk").with_caller("caller-a".into());
    assert_eq!(harness.task_open(task_request(&app.root,"harness","halfdone")).await.unwrap_err().code,ErrorCode::Forbidden);
    let mut ceiling=Grant::new(Level::RunAgents);ceiling.folders=vec![app.root.join("one")];ceiling.ceiling=Some(PermissionCeiling::ReadOnly);
    let ceiling=LocalComputerHost::named(app.state.clone(),ceiling,"Desk").with_caller("caller-a".into());
    let mut write=task_request(&app.root,"ceiling","halfdone");write.launch.read_only=false;
    assert_eq!(ceiling.task_open(write).await.unwrap_err().code,ErrorCode::Forbidden);
    assert_eq!(app.state.chats().list().len(),0,"grant refusals cannot open a child");
    let owner=app.task_host("caller-a");
    let first=owner.task_open(task_request(&app.root,"live","report finished")).await.unwrap();
    task_settled(&app,&first.chat_id).await;
    assert_eq!(owner.task_open(task_request(&app.root,"live","report finished")).await.unwrap().remote_task_id,first.remote_task_id,"a completed retry is not a new child");
    let completed=awui_core::orchestration_store::TaskStore::at(app.root.join("state/orchestration/tasks.json")).load().await.unwrap();
    assert!(completed.tasks.iter().any(|task|task.id.to_string()==first.remote_task_id&&!task.state.is_live()),"the completed root must really settle before capacity can be reused");
    owner.task_open(task_request(&app.root,"second","halfdone")).await.unwrap();
    let saved=awui_core::orchestration_store::TaskStore::at(app.root.join("state/orchestration/tasks.json")).load().await.unwrap();
    assert_eq!(saved.tasks.iter().filter(|task|task.state.is_live()).count(),1,"a completed root releases its slot");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn completed_linked_root_releases_its_live_slot_before_a_dedup_retry() {
    let app=fixture().await;let host=app.task_host("caller-a");
    let first=host.task_open(task_request(&app.root,"completed","finished report")).await.unwrap();
    task_settled(&app,&first.chat_id).await;
    let again=host.task_open(task_request(&app.root,"completed","finished report")).await.unwrap();assert!(again.deduplicated);
    assert_eq!(again.remote_task_id,first.remote_task_id);assert_eq!(app.state.chats().list().len(),1);
    host.task_open(task_request(&app.root,"second","halfdone")).await.unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn another_fingerprint_cannot_attach_cancel_or_answer_a_linked_root() {
    let app=fixture().await;
    let owner=app.task_host("caller-a");let intruder=app.task_host("caller-b");
    let opened=owner.task_open(task_request(&app.root,"ownership","halfdone")).await.unwrap();
    let id=opened.remote_task_id.clone();
    for error in [
        intruder.task_attachment(&id).await.unwrap_err(),
        intruder.task_attach(TaskAttachRequest{remote_task_id:id.clone(),after_seq:None,stream:None}).await.unwrap_err(),
        intruder.task_cancel(TaskCancelRequest{remote_task_id:id.clone()}).await.unwrap_err(),
        intruder.task_decision(decision(&id,"approval")).await.unwrap_err(),
        intruder.task_decision_answer(answer(&id)).await.unwrap_err(),
    ] {assert_eq!(error.code,ErrorCode::NotFound,"{error:?}");}
    assert_eq!(owner.task_attachment(&id).await.unwrap(),opened.session_id.unwrap());
    let child=app.state.chats().get(&opened.chat_id).unwrap();assert_eq!(child.status(),Status::Running);
    assert_eq!(owner.task_decision(decision(&id,"approval")).await.unwrap().decision_id,"approval");
    owner.task_decision_answer(answer(&id)).await.unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn concurrent_same_caller_retries_deduplicate_before_the_live_root_cap() {
    let app=fixture().await;let host=app.task_host("caller-a");
    let mut running=tokio::task::JoinSet::new();
    for _ in 0..8 {let host=host.clone();let request=task_request(&app.root,"same-retry","halfdone");running.spawn(async move{host.task_open(request).await});}
    let responses=running.join_all().await.into_iter().collect::<Result<Vec<_>,_>>().unwrap();
    assert!(responses.iter().all(|response|response.remote_task_id==responses[0].remote_task_id&&response.chat_id==responses[0].chat_id));
    assert_eq!(responses.iter().filter(|response|response.deduplicated).count(),7);
    let request=awui_core::orchestration_store::TaskStore::at(app.root.join("state/orchestration/tasks.json")).load().await.unwrap();
    assert_eq!(request.tasks.len(),1,"concurrent retries cannot adopt multiple roots");
    assert_eq!(app.state.chats().list().len(),1,"concurrent retries cannot open multiple children");
    assert_eq!(host.task_open(task_request(&app.root,"another-live-task","halfdone")).await.unwrap_err().code,ErrorCode::Limit);
    host.task_cancel(TaskCancelRequest{remote_task_id:responses[0].remote_task_id.clone()}).await.unwrap();
    let retry=host.task_open(task_request(&app.root,"same-retry","halfdone")).await.unwrap();
    assert!(retry.deduplicated);assert_eq!(retry.remote_task_id,responses[0].remote_task_id);
    assert_eq!(app.state.chats().list().len(),1);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn the_history_tail_is_the_last_items_not_a_midstream_deduplicated_list() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);let chat=app.session("one","Tail first").await;let sid=chat.session_id().unwrap();
    let full=host.session_history(history(&sid,false)).await.unwrap();let tail=host.session_history(history(&sid,true)).await.unwrap();
    assert_eq!(tail.history.items,full.history.items);assert!(!tail.history.reset);assert!(tail.history.seq>0);
    let unimplemented=host.ping().await.unwrap_err();assert_eq!(unimplemented.code,ErrorCode::Unsupported);
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn read_only_replay_and_live_frames_share_redaction_masking_and_frame_bounds() {
    let app=fixture().await;let host=app.host(vec![app.root.join("one")]);
    let chat=app.session("one","Before attachment").await;let sid=chat.session_id().unwrap();
    let attachment=host.attach_stream(attach(&sid,None)).await.unwrap();
    let attachment=host.project_attachment(attachment).unwrap();
    assert!(attachment.replay.iter().all(|frame|!serde_json::to_string(&frame.event).unwrap().contains(app.root.to_str().unwrap())),"replay leaked the target workspace");
    let image=awui_core::image_store::remember_image("image/png",&base64::Engine::encode(&base64::engine::general_purpose::STANDARD,[1u8,2,3])).unwrap();
    let id=image["id"].as_str().unwrap().to_string();
    let image_event=(attachment.project)(json!({"type":"item","item":{"id":"picture","kind":"tool","path":format!("{}/docs/photo.png",chat.workspace.path),"images":[image]}})).unwrap().unwrap();
    assert_eq!(image_event["item"]["path"],"docs/photo.png");
    assert_eq!(image_event["item"]["images"][0]["mimeType"],"image/png");
    assert!(image_event["item"]["images"][0]["data"].as_str().is_some_and(|data|!data.is_empty()),"raster bytes must precede the size check");
    assert!(awui_core::image_store::remember_image("image/svg+xml",&base64::Engine::encode(&base64::engine::general_purpose::STANDARD,b"<svg/>")).is_none());
    let raster_only=(attachment.project)(json!({"type":"item","item":{"id":"svg","kind":"tool","images":[{"id":id,"mimeType":"image/svg+xml","data":"PHN2Zy8+","url":"https://example.invalid/image.svg"}]}})).unwrap().unwrap();
    assert!(raster_only["item"]["images"].as_array().unwrap().is_empty(),"non-raster content crossed the link");
    let request=(attachment.project)(json!({"type":"request","request":{"id":"later-secret","kind":"confirm","title":"Deploy private resource","message":"/private/request","createdAt":1,"options":["yes","no"]}})).unwrap();
    assert_eq!(request,None,"later interactive request leaked its body");
    let status=(attachment.project)(json!({"type":"status","status":"running","pending":[{"id":"later-secret","title":"Deploy private resource"}]})).unwrap().unwrap();
    assert_eq!(status["pending"],json!([]));
    let item=(attachment.project)(json!({"type":"item","item":{"id":"later-secret","kind":"request","request":{"id":"later-secret","kind":"confirm","title":"Deploy private resource","createdAt":1}}})).unwrap().unwrap();
    assert!(!item.to_string().contains("Deploy private resource"));
    let oversized=(attachment.project)(json!({"type":"item","item":{"id":"large","kind":"tool","images":[{"id":id,"mimeType":"image/png"}],"text":"x".repeat(MAX_FRAME_BYTES)}}));
    assert_eq!(oversized.unwrap_err().code,ErrorCode::Limit);
    let narrowed=LocalComputerHost::named(app.state.clone(),Grant::new(Level::NotAllowed),"Desk");
    assert_eq!(narrowed.session_list(list(None)).await.unwrap_err().code,ErrorCode::Forbidden);
    drop(attachment.live);
}

fn whole_seed_request(folder:&std::path::Path, harness:&str, payload:Option<WholeSeed>)->SessionOpenRequest {
    let folder=folder.canonicalize().unwrap();
    SessionOpenRequest { harness_id:harness.into(), workspace_id:awui_core::workspaces::workspace_id(&folder), workspace_path:folder.to_string_lossy().into_owned(), prompt:Some("carry on".into()), model:None, thinking_level:None, permission_mode:None, read_only:false, client_request_id:None, continued_upload_id:None, continuation_id:None, seed:payload }
}

fn plain_seed() -> WholeSeed {
    WholeSeed { from:"Fake".into(), project:"one".into(), title:Some("The source".into()), todos:Vec::new(), summary:None, count:1, turns:vec![SeedTurn { prompt:"first question".into(), images:Vec::new(), steps:vec![SeedStep::Text { text:"first answer".into(), thinking:String::new() }] }] }
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn session_open_seeds_a_native_handoff_and_sends_a_record_elsewhere(){
    let app=fixture().await;
    let mut grant=Grant::new(Level::RunAgents);grant.folders=vec![app.root.join("one")];
    let host=LocalComputerHost::named(app.state.clone(),grant,"Desk").with_caller("com-1".into());
    let native=host.session_open(whole_seed_request(&app.root.join("one"),"fake",Some(plain_seed()))).await.unwrap();
    let chat=app.state.chats().get(&native.chat_id).unwrap();
    assert_eq!(chat.session_id(),native.session_id);assert_eq!(chat.title(),"The source");
    let items=chat.items();
    assert!(items.iter().any(|item|item["kind"]=="user"&&item["text"]=="first question"),"{items:?}");
    assert!(items.iter().any(|item|item["kind"]=="assistant"&&item["text"]=="first answer"),"{items:?}");
    assert!(items.iter().any(|item|item["kind"]=="user"&&item["text"]=="carry on"),"the draft prompt still runs as the first new turn");

    // A target harness that cannot store turns takes the numbered record in the first prompt.
    let mut record=whole_seed_request(&app.root.join("one"),"fake-no-seed",Some(plain_seed()));
    record.client_request_id=Some("record-open-1".into());
    let opened=host.session_open(record).await.unwrap();
    let target=app.state.chats().get(&opened.chat_id).unwrap();assert_eq!(target.title(),"The source");
    let first=target.items().into_iter().find(|item|item["kind"]=="user").expect("record prompt");
    let text=first["text"].as_str().unwrap_or("");
    assert!(text.contains("[Turn 1]")&&text.contains("first question")&&text.contains("first answer")&&text.contains("carry on"),"{text}");
    let before=app.state.chats().live_for("fake",&native.session_id.unwrap().strip_prefix("fake:").unwrap().to_string()).unwrap().chat_id.clone();
    assert_eq!(before,native.chat_id,"the source session keeps its one live writer");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn session_open_refuses_an_oversized_or_malformed_seed(){
    let app=fixture().await;
    let mut grant=Grant::new(Level::RunAgents);grant.folders=vec![app.root.join("one")];
    let host=LocalComputerHost::named(app.state.clone(),grant,"Desk").with_caller("com-1".into());
    let mut huge=plain_seed();huge.turns[0].prompt="x".repeat(MAX_SEED_BYTES+10);huge.count=1;
    assert_eq!(host.session_open(whole_seed_request(&app.root.join("one"),"fake",Some(huge))).await.unwrap_err().code,ErrorCode::Limit);
    let mut wrong=plain_seed();wrong.count=2;
    assert_eq!(host.session_open(whole_seed_request(&app.root.join("one"),"fake",Some(wrong))).await.unwrap_err().code,ErrorCode::InvalidParams);
    let missing=SessionOpenRequest { seed:None, ..whole_seed_request(&app.root.join("one"),"fake",None) };
    let old=host.session_open(missing).await.unwrap();
    assert!(app.state.chats().get(&old.chat_id).unwrap().items().iter().any(|item|item["text"]=="carry on"),"old peers without a seed keep the briefing path");
    assert_eq!(app.state.chats().list().len(),1,"refusals created no chat");
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn handoff_source_serves_only_the_computer_and_continuation_id_that_created_it(){
    let app=fixture().await;
    let mut grant=Grant::new(Level::RunAgents);grant.folders=vec![app.root.join("one")];
    let host=LocalComputerHost::named(app.state.clone(),grant.clone(),"Desk").with_caller("target-a".into());
    let other=LocalComputerHost::named(app.state.clone(),grant,"Desk").with_caller("target-b".into());
    let chat=app.session("one","the first prompt").await;
    let source_native=chat.session_id().unwrap().strip_prefix("fake:").unwrap().to_string();
    chat.seed(vec![json!({"kind":"user","id":"u-1","text":"the folded first prompt"}),json!({"kind":"assistant","id":"a-1","text":"the folded first answer"}),json!({"kind":"user","id":"u-2","text":"the kept second prompt"})]);
    app.state.handoff_sources().add(awui_http::handoff_source::SourceRecord{
        continuation_id:"ho_one".into(), source_chat_id:chat.chat_id.clone(), source_harness:"fake".into(), source_native_id:source_native,
        cwd:app.root.join("one").to_string_lossy().into_owned(), from:"Fake".into(), computer:"target-a".into(), at:1,
    });
    let request=HandoffSourceRequest{continuation_id:"ho_one".into(),turn:Some(1),page:None,limit:None};
    let answer=host.handoff_source(request.clone()).await.expect("the right computer reads its own continuation");
    assert!(answer.text.contains("From Fake"),"{}",answer.text);
    assert!(answer.text.starts_with("From Fake · turn 1"),"{}",answer.text);
    assert_eq!(answer.items[0]["text"],"the folded first prompt");
    assert_eq!(answer.items[1]["text"],"the folded first answer");
    let refused=other.handoff_source(request).await.expect_err("another computer may not read it");
    assert_eq!(refused.code,ErrorCode::Forbidden,"{refused:?}");
    let unknown=host.handoff_source(HandoffSourceRequest{continuation_id:"ho_unknown".into(),turn:None,page:None,limit:None}).await.expect_err("an unknown continuation id reads nothing");
    assert_eq!(unknown.code,ErrorCode::Forbidden,"{unknown:?}");
    let missing=host.handoff_source(HandoffSourceRequest{continuation_id:"ho_one".into(),turn:Some(9),page:None,limit:None}).await.expect_err("a missing turn is refused");
    assert_eq!(missing.code,ErrorCode::NotFound,"{missing:?}");
    let page=host.handoff_source(HandoffSourceRequest{continuation_id:"ho_one".into(),turn:None,page:Some(1),limit:None}).await.expect("a page of the newest items");
    assert!(page.text.starts_with("From Fake\n\n2 items."),"{}",page.text);
    assert!(!page.truncated);
}
