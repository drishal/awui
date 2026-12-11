//! Target-side linked-computer reads against a real app and its deterministic fake harness.
//! No server socket is opened: the page is the trait output and the genuine chat streams.
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};

use awui_core::{config::{Env, load_config}, workspaces::Workspaces};
use awui_harness::{chats::{Chat, Chats, Status}, fake::FakeAdapter, types::Adapter};
use awui_http::{app::{AppOptions, AppState, build_app}, boards::Board, computers::local_host::LocalComputerHost, invites::InviteStore, terminal::Terminals};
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
    let options=AppOptions {config:config.clone(),web:Default::default(),secret:vec![7;32],password:None,user_config:None,env,version:"test".into(),terminals:Arc::new(Terminals::new()),workspaces:Arc::new(workspaces),chats,harnesses:vec![adapter.status()],adapters:vec![adapter.clone()],orchestration:None,trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("stacks.json"))),github:runner(),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),log:Arc::new(|_|{})};
    let state=build_app(options,InviteStore::open(None),Board::open(None),awui_core::saved_prompts::SavedPrompts::open(None)).1;
    Fixture{root,state,adapter}
}

impl Fixture {
    fn host(&self, folders: Vec<PathBuf>) -> LocalComputerHost {
        let mut grant=Grant::new(Level::SeeSessions);grant.folders=folders;
        LocalComputerHost::named(self.state.clone(),grant,"Desk")
    }
    async fn session(&self, project: &str, prompt: &str) -> Arc<Chat> {
        let workspace=self.state.workspaces().open(self.root.join(project).to_str().unwrap()).await.unwrap();
        let chat=self.state.chats().create(self.adapter.as_ref(),workspace);
        chat.send(prompt);settled(&chat).await;chat
    }
}
async fn settled(chat:&Arc<Chat>) {
    let start=Instant::now();
    while chat.status()!=Status::Idle {assert!(start.elapsed()<Duration::from_secs(8),"fake chat did not settle");tokio::time::sleep(Duration::from_millis(10)).await;}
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
    assert!(resumed.replay.is_empty(), "the genuine ring is authoritative: {head:?}");assert_eq!(resumed.response.seq,head);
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
    let head=chat.subscribe(None).0.last().unwrap().id;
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
