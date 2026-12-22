//! Scheduled runtime acceptance against the real router, fake harness, and Board queue.
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use awui_core::config::{Env, load_config};
use awui_core::workspaces::{WorkspaceInfo, Workspaces};
use awui_harness::chats::{Chat, Chats, Status};
use awui_harness::fake::FakeAdapter;
use awui_harness::types::Adapter;
use awui_http::app::{AppOptions, AppState, build_app};
use awui_http::assets::WebAssets;
use awui_http::boards::{Board, MemberRecord};
use awui_http::routine_runner::verdict;
use awui_http::routines::Outcome;
use awui_http::terminal::Terminals;
use serde_json::json;

struct Fixture {
    root: PathBuf,
    state: AppState,
    workspace: WorkspaceInfo,
}
impl Drop for Fixture { fn drop(&mut self) { let _=std::fs::remove_dir_all(&self.root); } }
fn runner()->awui_core::github::Runner { awui_core::github::Runner::new("gh","git") }

async fn fixture()->Fixture {
    let root=std::env::temp_dir().join(format!("awui-runtime-targets-{}",rand::random::<u64>()));
    for dir in ["repo","home","state"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
    let env=Env::from_pairs(&[
        ("HOME",root.join("home").to_str().unwrap()),("AWUI_CONFIG_DIR",""),
        ("AWUI_STATE_DIR",root.join("state").to_str().unwrap()),("WORKSPACE_ROOTS",root.join("repo").to_str().unwrap()),
        ("AWUI_FAKE_DELAY_MS","0"),
    ]);
    let config=load_config(&env,None).unwrap();
    let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port=listener.local_addr().unwrap().port();
    drop(listener);
    let(workspaces,warnings)=Workspaces::create(&[root.join("repo")],root.join("home")).await;
    assert!(warnings.is_empty());
    let workspaces=Arc::new(workspaces);
    let workspace=workspaces.open(root.join("repo").to_str().unwrap()).await.unwrap();
    let adapter:Arc<dyn Adapter>=Arc::new(FakeAdapter::new(Some("fake"),None));
    let chats=Arc::new(Chats::new());chats.set_self();
    let options=AppOptions {
        config:config.clone(),web:WebAssets::default(),secret:vec![7;32],password:None,user_config:None,env,
        version:"test".into(),terminals:Arc::new(Terminals::new()),workspaces,chats:chats.clone(),
        harnesses:vec![adapter.status()],adapters:vec![adapter.clone()],github:runner(),
        orchestration:Some(awui_http::orchestration::OrchestrationService::open(chats,vec![adapter],&config.state_dir,port,Arc::new(||(Default::default(),Vec::new())),Arc::new(|_|{})).await.unwrap()),
        trees:Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks:Arc::new(awui_core::stacks::PrStacks::open(runner(),&config.state_dir.join("pr-stacks.json"))),
        log:Arc::new(|_|{}),normalizer_transport:Arc::new(awui_http::normalizer::UreqTransport),
    };
    let board=Board::open(None);
    board.create_bot("Atlas","fake",&serde_json::Map::new()).unwrap();
    let state=build_app(options,awui_http::invites::InviteStore::open(None),board,awui_core::saved_prompts::SavedPrompts::open(None)).1;
    Fixture{root,state,workspace}
}

impl Fixture {
    async fn save_routine(&self,id:&str,room_id:Option<String>,bot_id:Option<String>)->awui_http::routines::Routine {
        self.state.routines().lock().await.save(serde_json::from_value(json!({
            "id":id,"name":"Night","prompt":"Review today's commits","harnessId":"fake",
            "workspaceId":self.workspace.id,"cadence":{"kind":"hourly","minute":59},"roomId":room_id,"botId":bot_id
        })).unwrap(),0).await.unwrap()
    }
}
fn lead(app:&Fixture)->MemberRecord {
    let bot=app.state.boards().bots().into_iter().next().unwrap();
    MemberRecord{id:"lead".into(),bot_id:bot.id.clone(),handle:"atlas".into(),rank:0,can_lead:true,consultable:true,consultants:Vec::new(),enabled:true,native_session:None,delivered_seq:0,session_revision:0}
}
async fn settled(chat:&Arc<Chat>) {
    let began=Instant::now();
    while chat.status()!=Status::Idle {
        assert!(began.elapsed()<Duration::from_secs(5),"fake harness did not settle");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn due_claim_then_launch_and_settle_through_fake() {
    let app=fixture().await;
    let routine=app.save_routine("due",None,None).await;
    let claimed=app.state.routines().lock().await.mark_ran(&routine.id,routine.next_run_at,routine.next_run_at.unwrap()).await.unwrap();
    assert_eq!(claimed.runs,1);
    assert!(app.state.routines().lock().await.mark_ran(&routine.id,routine.next_run_at,routine.next_run_at.unwrap()).await.is_none());
    let launched=awui_http::runtime_runs::run_now(&app.state,&routine,&routine.prompt).await.unwrap();
    let chat=app.state.chats().get(launched.chat_id.as_deref().unwrap()).unwrap();
    settled(&chat).await;
    assert_eq!(verdict(&chat).0,Outcome::Posted);
    assert_eq!(launched.room_id,None);
    assert!(chat.bot_identity().is_none());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_bot_target_owns_its_native_session() {
    let app=fixture().await;
    let bot_id=app.state.boards().bots().into_iter().next().unwrap().id;
    let routine=app.save_routine("bot",None,Some(bot_id.clone())).await;
    let launched=awui_http::runtime_runs::run_now(&app.state,&routine,&routine.prompt).await.unwrap();
    let chat=app.state.chats().get(launched.chat_id.as_deref().unwrap()).unwrap();
    settled(&chat).await;
    let died=Instant::now();
    let session=loop {
        if let Some(session)=chat.session_id(){break session}
        assert!(died.elapsed()<Duration::from_secs(5));
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(verdict(&chat).0,Outcome::Posted);
    assert_eq!(chat.bot_identity().map(|identity|identity.0),Some(bot_id.clone()));
    let began=Instant::now();
    while app.state.session_marks().get(&session).and_then(|marks|marks.bot)!=Some(bot_id.clone()) {
        assert!(began.elapsed()<Duration::from_secs(5),"bot session was not tagged");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_room_target_posts_into_the_board_queue_without_opening_a_chat() {
    let app=fixture().await;
    let room=app.state.boards().create_room("Night work",None,"project","repo",&app.workspace.path,&[lead(&app)]).unwrap();
    let routine=app.save_routine("room",Some(room.id.clone()),None).await;
    let before=app.state.chats().list().len();
    let launched=awui_http::runtime_runs::run_now(&app.state,&routine,"What got done today?").await.unwrap();
    assert_eq!(launched.room_id.as_deref(),Some(room.id.as_str()));
    assert!(launched.chat_id.is_none());
    assert_eq!(app.state.chats().list().len(),before);
    let began=Instant::now();
    loop {
        let(records,active,_,_,_)=app.state.boards().runtime_of(&room.id);
        if active.is_none() && records.iter().any(|record|record["kind"]=="user"&&record["text"]=="What got done today?") {break}
        assert!(began.elapsed()<Duration::from_secs(5),"room did not settle: {records:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let runs=app.state.routine_runs().lock().await.list(Some("room"),1);
    assert!(runs.iter().any(|run|run.outcome==Outcome::Posted));
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn owner_heartbeat_reuses_exact_chat_and_missing_owner_is_skipped() {
    let app=fixture().await;
    let adapter=app.state.adapter_for("fake").unwrap();
    let owner=app.state.chats().create(adapter.as_ref(),app.workspace.clone());
    owner.send("continue this owner");
    settled(&owner).await;
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let native=owner.session_id().unwrap().strip_prefix("fake:").unwrap().to_string();
    let beat=app.state.heartbeats().lock().await.save(("fake",&native,&owner.workspace.path),"Pulse","silent",300_000,None,now-360_000).await.unwrap();
    let chats_before=app.state.chats().list().len();
    assert!(awui_http::runtime_runs::start_due_heartbeats(&app.state,now).await.contains(&beat.id));
    assert!(awui_http::runtime_runs::start_due_heartbeats(&app.state,now).await.is_empty(),"the same slot cannot start twice");
    settled(&owner).await;
    let texts=owner.items().into_iter().filter(|item|item["kind"]=="user").map(|item|item["text"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
    assert!(texts.contains(&"silent".to_string()),"{texts:?}");
    assert_eq!(app.state.chats().list().len(),chats_before);
    let stored=app.state.heartbeats().lock().await.get(&beat.id).unwrap();
    assert_eq!(stored.last_run_outcome,Some(Outcome::Launched));

    let orphan=app.state.heartbeats().lock().await.save(("fake","vanished-session",&owner.workspace.path),"Orphan","x",300_000,None,now-360_000).await.unwrap();
    let _=awui_http::runtime_runs::start_due_heartbeats(&app.state,now+400_000).await;
    let missing=app.state.heartbeats().lock().await.get(&orphan.id).unwrap();
    assert_eq!(missing.last_run_outcome,Some(Outcome::Skipped));
    assert!(missing.last_run_detail.unwrap().contains("no longer exists"));
    assert!(awui_http::runtime_runs::start_due_heartbeats(&app.state,now+400_000).await.is_empty());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn closed_owner_resumes_the_same_native_session_and_busy_owner_spends_its_slot() {
    let app=fixture().await;
    let adapter=app.state.adapter_for("fake").unwrap();
    let owner=app.state.chats().create(adapter.as_ref(),app.workspace.clone());
    owner.send("first");
    settled(&owner).await;
    let native=owner.session_id().unwrap().strip_prefix("fake:").unwrap().to_string();
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let beat=app.state.heartbeats().lock().await.save(("fake",&native,&owner.workspace.path),"Revive","silent",300_000,None,now-360_000).await.unwrap();
    app.state.chats().remove(&owner.chat_id);
    assert!(awui_http::runtime_runs::start_due_heartbeats(&app.state,now).await.contains(&beat.id));
    let revived=app.state.chats().live_for("fake",&native).expect("exact saved session reopened");
    settled(&revived).await;
    assert_ne!(revived.chat_id,owner.chat_id);
    assert!(revived.items().iter().any(|item|item["kind"]=="user"&&item["text"]=="silent"));

    revived.send("unfinished");
    let began=Instant::now();
    while revived.status()!=Status::Running {assert!(began.elapsed()<Duration::from_secs(2),"resumed write did not start");tokio::time::sleep(Duration::from_millis(10)).await;}
    let busy=app.state.heartbeats().lock().await.save(("fake",&native,&revived.workspace.path),"Busy","second",300_000,Some(1),now-360_000).await.unwrap();
    assert!(awui_http::runtime_runs::start_due_heartbeats(&app.state,now+300_000).await.is_empty());
    assert!(awui_http::runtime_runs::start_due_heartbeats(&app.state,now+600_000).await.is_empty(), "halted slot cannot reappear");
    assert!(awui_http::runtime_runs::start_due_heartbeats(&app.state,now).await.is_empty());
    assert_eq!(app.state.heartbeats().lock().await.get(&busy.id).unwrap().last_run_detail.as_deref(),Some("its chat is busy"));
    let _=app.state.chats().remove(&owner.chat_id);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn missed_grace_never_opens_an_agent_and_a_future_slot_retries() {
    let app=fixture().await;
    let mut input:awui_http::routines::RoutineInput=serde_json::from_value(json!({
        "id":"late","name":"Late","prompt":"run","harnessId":"fake","workspaceId":app.workspace.id,
        "cadence":{"kind":"hourly","minute":30},"timezone":"UTC","graceMinutes":60
    })).unwrap();
    let at=chrono::DateTime::<chrono::Utc>::from_timestamp(2_000_000_000,0).unwrap().timestamp_millis();
    let routine=app.state.routines().lock().await.save(input.clone(),at).await.unwrap();
    let late=routine.next_run_at.unwrap()+5*3_600_000;
    let before=app.state.chats().list().len();
    assert!(awui_http::runtime_runs::start_due(&app.state,late).await.is_empty());
    assert_eq!(app.state.chats().list().len(),before);
    let missed=app.state.routines().lock().await.get("late").unwrap();
    assert_eq!(missed.last_run_outcome,Some(Outcome::Skipped));
    assert!(missed.last_run_detail.unwrap().contains("grace 60 min"));
    input.enabled=false;
    let stopped=app.state.routines().lock().await.save(input.clone(),late).await.unwrap();
    assert!(awui_http::runtime_runs::start_due(&app.state,stopped.next_run_at.unwrap()).await.is_empty(),"a disabled routine cannot run");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn unknown_bot_closes_one_run_and_opens_no_surviving_chat() {
    let app=fixture().await;
    let routine=app.save_routine("settings",None,Some("missing-bot".into())).await;
    assert!(awui_http::runtime_runs::run_now(&app.state,&routine,&routine.prompt).await.is_err());
    assert!(app.state.chats().list().is_empty());
    let runs=app.state.routine_runs().lock().await.list(Some("settings"),1);
    assert_eq!(runs[0].outcome,Outcome::Failed);
    assert_eq!(app.state.routines().lock().await.get("settings").unwrap().last_run_outcome,Some(Outcome::Failed));
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn unfinished_history_fails_once_on_startup_without_touching_finished_records() {
    let root=std::env::temp_dir().join(format!("awui-restart-{}",rand::random::<u64>()));std::fs::create_dir_all(&root).unwrap();
    let file=root.join("routine-runs.json");
    let before=json!({"runs":[
        {"id":"unfinished","routineId":"r","name":"Night","startedAt":1,"endedAt":null,"outcome":"launched","chatId":"c","sessionId":"fake:one"},
        {"id":"finished","routineId":"r","name":"Night","startedAt":1,"endedAt":2,"outcome":"posted","detail":"still done"}
    ],"hidden":["fake:one"]});
    std::fs::write(&file,before.to_string()).unwrap();
    let recovered=awui_http::routines::RoutineRuns::open(&root).await;
    assert_eq!(recovered.list(None,2).into_iter().find(|run|run.id=="unfinished").unwrap().outcome,Outcome::Failed);
    let once:serde_json::Value=serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let _=awui_http::routines::RoutineRuns::open(&root).await;
    let again:serde_json::Value=serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(once,again);
    assert_eq!(again["runs"][1]["endedAt"],2);
    assert_eq!(again["runs"][1]["detail"],"still done");
    assert!(recovered.is_hidden("fake:one"));
    let _=std::fs::remove_dir_all(&root);
}

/// One thread, so nothing the server left to the background has run before the routine does.
#[tokio::test(flavor="current_thread")]
async fn a_run_started_as_the_server_starts_stays_in_its_history(){
    let app=fixture().await;
    let routine=app.save_routine("early",None,Some("missing-bot".into())).await;
    let mut held=app.state.routine_runs().lock().await;
    let run=held.start(&routine,1).await.unwrap();
    drop(held);
    for _ in 0..20 { tokio::time::sleep(std::time::Duration::from_millis(5)).await; }
    assert_eq!(app.state.routine_runs().lock().await.list(Some("early"),1).first().map(|kept|kept.id.clone()),Some(run.id));
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn failures_before_a_launch_have_real_history_reasons(){
    let app=fixture().await;
    for (id,harness,workspace) in [("no-harness","not-a-harness",app.workspace.id.clone()),("no-workspace","fake","not-open".to_string())] {
        let routine:awui_http::routines::Routine=serde_json::from_value(json!({
            "id":id,"name":id,"prompt":"go","harnessId":harness,"workspaceId":workspace,"cadence":{"kind":"hourly","minute":30}
        })).unwrap();
        app.state.routines().lock().await.save(serde_json::from_value(json!({
            "id":id,"name":id,"prompt":"go","harnessId":harness,"workspaceId":workspace,"cadence":{"kind":"hourly","minute":30}
        })).unwrap(),0).await.unwrap();
        assert!(awui_http::runtime_runs::run_now(&app.state,&routine,&routine.prompt).await.is_err());
        let runs=app.state.routine_runs().lock().await.list(Some(id),1);
        assert_eq!(runs.len(),1);
        assert_eq!(runs[0].outcome,Outcome::Failed);
        assert!(runs[0].ended_at.is_some());
        assert_eq!(app.state.routines().lock().await.get(id).unwrap().last_run_outcome,Some(Outcome::Failed));
    }
}
