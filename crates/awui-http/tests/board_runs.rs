//! Real room turns and consultations through the fake adapters, no model CLI.
use awui_harness::{chats::Chats, fake::FakeAdapter, types::Adapter};
use awui_http::{
    app::{AppOptions, AppState, build_app},
    boards::Board,
    invites::InviteStore,
};
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

struct App {
    base: String,
    state: AppState,
    project: std::path::PathBuf,
    handle: tokio::task::JoinHandle<()>,
}
impl Drop for App {
    fn drop(&mut self) {
        self.handle.abort();
        let _ = std::fs::remove_dir_all(std::path::Path::new(&self.state.config().state_dir));
    }
}
async fn fixture() -> App {
    let root = std::env::temp_dir().join(format!("awui-wp6-board-runs-{}", rand::random::<u64>()));
    let project = root.join("project");
    let state = root.join("state");
    std::fs::create_dir_all(&project).unwrap();
    let env = awui_core::config::Env::from_pairs(&[
        ("HOME", root.to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_STATE_DIR", state.to_str().unwrap()),
        ("WORKSPACE_ROOTS", root.to_str().unwrap()),
        ("AWUI_HERDR", "0"),
        ("AWUI_FAKE_DELAY_MS", "0"),
    ]);
    let config = awui_core::config::load_config(&env, None).unwrap();
    let chats = Arc::new(Chats::new());
    chats.set_self();
    let adapters: Vec<Arc<dyn Adapter>> = vec![
        Arc::new(FakeAdapter::default()),
        Arc::new(FakeAdapter::new(Some("fake-b"), Some("fake-b"))),
    ];
    let (workspaces, _) =
        awui_core::workspaces::Workspaces::create(&[root.clone()], root.clone()).await;
    let runner = || awui_core::github::Runner::new("gh", "git");
    let options = AppOptions {
        config: config.clone(),
        web: Default::default(),
        secret: vec![1; 32],
        password: None,
        user_config: None,
        env,
        version: "test".into(),
        terminals: Arc::new(awui_http::terminal::Terminals::new()),
        workspaces: Arc::new(workspaces),
        chats,
        harnesses: adapters.iter().map(|adapter| adapter.status()).collect(),
        adapters,
        github: runner(),
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(
            runner(),
            &root.join("stacks.json"),
        )),
        orchestration: None,
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
        log: Arc::new(|_| {}),
    };
    let (router, state) = build_app(
        options,
        InviteStore::open(None),
        Board::open(Some(state.join("boards.json"))),
        awui_core::saved_prompts::SavedPrompts::open(None),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    App {
        base,
        state,
        project,
        handle,
    }
}
async fn call(app: &App, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let url = format!("{}{}", app.base, path);
    let method = method.to_string();
    let body = body.map(|value| value.to_string());
    tokio::task::spawn_blocking(move || {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .new_agent();
        let response = agent
            .run(
                ureq::http::Request::builder()
                    .method(ureq::http::Method::from_bytes(method.as_bytes()).unwrap())
                    .uri(url)
                    .header("Host", "127.0.0.1")
                    .header("Content-Type", "application/json")
                    .body(body.unwrap_or_else(|| "{}".into()))
                    .unwrap(),
            )
            .unwrap();
        let status = response.status().as_u16();
        let text = response.into_body().read_to_string().unwrap_or_default();
        (
            status,
            serde_json::from_str(&text).unwrap_or(json!({"raw":text})),
        )
    })
    .await
    .unwrap()
}
async fn scenario(app:&App,text:&str)->String{
    let lead=bot(app,"Atlas","fake").await;let scout=bot(app,"Scout","fake-b").await;
    let room=room(app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;
    let id=room["room"]["id"].as_str().unwrap();
    let status=call(app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":text,"mentions":[]}))).await;
    assert_eq!(status.0,202,"{status:?}");id.to_string()
}
async fn first_pending(app:&App,id:&str)->Value{
    let started=Instant::now();
    loop {
        let snapshot=call(app,"GET",&format!("/api/rooms/{id}"),None).await.1;
        if let Some(request)=snapshot["pending"].as_array().and_then(|rows|rows.first()){return request.clone();}
        assert!(snapshot["activeTurn"].is_object(),"the run settled without a request: {snapshot:?}");
        assert!(started.elapsed()<Duration::from_secs(10),"request never arrived: {snapshot:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
async fn bot(app: &App, name: &str, harness: &str) -> Value {
    let status = call(
        app,
        "POST",
        "/api/bots",
        Some(json!({"name":name,"harnessId":harness,"role":"researcher"})),
    )
    .await;
    assert_eq!(status.0, 201, "{:?}", status);
    status.1
}
async fn room(app: &App, first: &str, second: &str) -> Value {
    let (_, workspace) = call(
        app,
        "POST",
        "/api/workspaces/open",
        Some(json!({"path":app.project})),
    )
    .await;
    assert!(workspace["id"].is_string());
    let id = workspace["id"].as_str().unwrap();
    let room=call(app,"POST","/api/rooms",Some(json!({"name":"Research","workspaceId":id,"members":[{"botId":first,"handle":"atlas","canLead":true,"rank":0},{"botId":second,"handle":"scout","rank":1,"consultable":true}]}))).await;
    assert_eq!(room.0, 201, "{:?}", room);
    room.1
}
async fn settle(app: &App, id: &str) -> Value {
    let started = Instant::now();
    loop {
        let snapshot = call(app, "GET", &format!("/api/rooms/{id}"), None).await.1;
        if snapshot["activeTurn"].is_null() {
            return snapshot;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "room still running: {snapshot:?} {events:?}",
            events = app
                .state
                .chats()
                .list()
                .into_iter()
                .map(|chat| (chat.harness_id.clone(), chat.status(), chat.items()))
                .collect::<Vec<_>>()
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}
async fn consultancies(app: &App) -> (String, Value) {
    let lead = bot(app, "Atlas", "fake").await;
    let other = bot(app, "Scout", "fake-b").await;
    let room = room(
        app,
        lead["id"].as_str().unwrap(),
        other["id"].as_str().unwrap(),
    )
    .await;
    let id = room["room"]["id"].as_str().unwrap().to_string();
    let lead_member = room["room"]["members"][0]["id"].as_str().unwrap();
    let other_member = room["room"]["members"][1]["id"].as_str().unwrap();
    let status = call(
        app,
        "PATCH",
        &format!("/api/rooms/{id}/members/{lead_member}"),
        Some(json!({"consultants":[other_member]})),
    )
    .await;
    assert_eq!(status.0, 200, "{status:?}");
    let sent = call(
        app,
        "POST",
        &format!("/api/rooms/{id}/messages"),
        Some(json!({"text":"consult","mentions":[]})),
    )
    .await;
    assert_eq!(sent.0, 202, "{sent:?}");
    let started = Instant::now();
    loop {
        let snapshot = call(app, "GET", &format!("/api/rooms/{id}"), None).await.1;
        if snapshot["activeTurn"].is_null() {
            return (id.to_string(), snapshot);
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "consultation stalled {snapshot:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_room_uses_primary_and_consultation_chats_serially() {
    let app = fixture().await;
    let (id, snapshot) = consultancies(&app).await;
    let disk = std::fs::read_to_string(
        app.state
            .config()
            .state_dir
            .join("boards/rooms")
            .join(&id)
            .join("records.jsonl"),
    )
    .unwrap_or_default();
    assert_eq!(
        snapshot["activeTurn"],
        Value::Null,
        "snapshot {snapshot:?}\ndisk {disk}"
    );
    let records = snapshot["records"].as_array().unwrap();
    let runs = records
        .iter()
        .filter(|record| record["kind"] == "bot_run")
        .collect::<Vec<_>>();
    assert_eq!(runs.len(), 3, "{records:?}\ndisk {disk}");
    assert!(
        records
            .iter()
            .any(|record| record["kind"] == "consultation" && record["outcome"] == "answered"),
        "{records:?}"
    );
    assert!(
        runs.first().unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] != "assistant"),
        "control output must never flash an answer"
    );
    assert!(runs.iter().any(|record| record["consultOf"].is_string()));
    for record in runs {
        assert!(record["usage"]["output"].as_i64().is_some());
        assert!(record["turnId"].is_string());
    }
    let persisted = std::fs::read_to_string(
        app.state
            .config()
            .state_dir
            .join("boards/rooms")
            .join(id)
            .join("records.jsonl"),
    )
    .unwrap();
    assert!(persisted.contains("bot_run"));
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approval_is_answered_exactly_once_on_its_namespaced_chat(){
    let app=fixture().await;let id=scenario(&app,"ask").await;
    let pending=first_pending(&app,&id).await;let request_id=pending["id"].as_str().unwrap();
    let response=call(&app,"POST",&format!("/api/rooms/{id}/requests/{request_id}/answer"),Some(json!({"answer":{"kind":"confirm","confirmed":true}}))).await;
    assert_eq!(response.0,200,"{response:?}");
    let snapshot=settle(&app,&id).await;assert!(snapshot["records"].as_array().unwrap().iter().any(|row|row["items"].as_array().is_some_and(|items|items.iter().any(|item|item["text"]=="Approved path."))),"{snapshot:?}");
    let second=call(&app,"POST",&format!("/api/rooms/{id}/requests/{request_id}/answer"),Some(json!({"answer":{"kind":"confirm","confirmed":true}}))).await;assert_eq!(second.0,409);assert_eq!(second.1["code"],"request_resolved");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_form_is_retrieved_and_answered_through_the_room_route(){
    let app=fixture().await;let id=scenario(&app,"formquestion").await;
    let pending=first_pending(&app,&id).await;let request_id=pending["id"].as_str().unwrap();
    let form=call(&app,"GET",&format!("/api/rooms/{id}/requests/{request_id}/form"),None).await;assert_eq!(form.0,200,"{form:?}");assert!(form.1["raw"].as_str().unwrap_or("").contains("Which models are safe to delete?"));
    let response=call(&app,"POST",&format!("/api/rooms/{id}/requests/{request_id}/answer"),Some(json!({"answer":{"kind":"form","data":{"count":2,"notes":"Keep evidence"}}}))).await;assert_eq!(response.0,200,"{response:?}");
    let snapshot=settle(&app,&id).await;assert!(snapshot["records"].as_array().unwrap().iter().any(|row|row["items"].as_array().is_some_and(|items|items.iter().any(|item|item["text"].as_str().unwrap_or("").contains("Keep evidence")))),"{snapshot:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_turns_run_one_at_a_time_even_when_two_writers_race(){
    let app=fixture().await;let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;
    let room=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=room["room"]["id"].as_str().unwrap();
    let first=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"slow","mentions":[]}))).await;assert_eq!(first.0,202,"{first:?}");
    let second=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await;assert_eq!(second.0,202,"{second:?}");
    let mut queued_seen=0;let started=Instant::now();
    let snapshot=loop {
        let current=call(&app,"GET",&format!("/api/rooms/{id}"),None).await.1;
        queued_seen=queued_seen.max(current["queued"].as_array().map_or(0,Vec::len));
        if current["activeTurn"].is_null(){break current;}
        assert!(started.elapsed()<Duration::from_secs(20),"serial turns stalled {current:?}");tokio::time::sleep(Duration::from_millis(30)).await;
    };
    assert!(queued_seen>=1,"a second turn must queue behind the first");assert_eq!(snapshot["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="user").count(),2);assert_eq!(snapshot["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="bot_run"&&row["status"]=="done").count(),2,"{snapshot:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_aborts_live_work_and_clears_the_queue(){
    let app=fixture().await;let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;
    let room=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=room["room"]["id"].as_str().unwrap();
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"slow","mentions":[]}))).await.0,202);
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await.0,202);
    let stopped=call(&app,"POST",&format!("/api/rooms/{id}/stop"),None).await;assert_eq!(stopped.0,200,"{stopped:?}");
    let snapshot=settle(&app,&id).await;assert!(snapshot["queued"].as_array().unwrap().is_empty());assert!(snapshot["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="bot_run").all(|row|row["status"]=="stopped"),"{snapshot:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_zero_invocation_budget_runs_no_model_work(){
    let app=fixture().await;let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;
    let room=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=room["room"]["id"].as_str().unwrap();
    let patched=call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"budgets":{"maxInvocations":0}}))).await;assert_eq!(patched.0,200,"{patched:?}");
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await.0,202);
    let snapshot=settle(&app,&id).await;
    assert!(app.state.chats().list().is_empty(),"no paid child may start at the cap");assert!(snapshot["records"].as_array().unwrap().iter().any(|row|row["kind"]=="notice"&&row["text"].as_str().unwrap_or("").contains("invocation cap")),"{snapshot:?}");
    assert_eq!(snapshot["usage"]["steps"],0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_membership_reuses_its_native_session() {
    let app = fixture().await;
    let lead = bot(&app, "Atlas", "fake").await;
    let other = bot(&app, "Scout", "fake-b").await;
    let room = room(
        &app,
        lead["id"].as_str().unwrap(),
        other["id"].as_str().unwrap(),
    )
    .await;
    let id = room["room"]["id"].as_str().unwrap();
    for _ in 0..2 {
        assert_eq!(
            call(
                &app,
                "POST",
                &format!("/api/rooms/{id}/messages"),
                Some(json!({"text":"roomtwice","mentions":[]}))
            )
            .await
            .0,
            202
        );
        settle(&app, id).await;
    }
    let stored = app.state.boards().room(id).unwrap();
    let member = stored.members[0].clone();
    let first = member.native_session.clone().unwrap();
    assert_eq!(
        app.state
            .chats()
            .list()
            .into_iter()
            .filter(|chat| chat.is_hidden() && chat.has_session(&first.native_id))
            .count(),
        1,
        "native session must remain in the registry"
    );
    let before = app
        .state
        .chats()
        .live_for("fake", &first.native_id)
        .map(|chat| chat.chat_id.clone());
    let third = call(
        &app,
        "POST",
        &format!("/api/rooms/{id}/messages"),
        Some(json!({"text":"roomtwice","mentions":[]})),
    )
    .await;
    assert_eq!(third.0, 202);
    settle(&app, id).await;
    let after = app
        .state
        .chats()
        .live_for("fake", &first.native_id)
        .map(|chat| chat.chat_id.clone());
    assert_eq!(
        before, after,
        "two invocations must resume the same native membership"
    );
    let (status, reset) = call(
        &app,
        "POST",
        &format!("/api/rooms/{id}/members/{}/reset", member.id),
        None,
    )
    .await;
    assert_eq!(status, 200, "{reset:?}");
    let reset_member = app.state.boards().room(id).unwrap().members[0].clone();
    assert!(reset_member.native_session.is_none());
    assert!(app.state.boards().room(id).unwrap().tombstones.contains(&first));
    assert!(app.state.chats().live_for("fake",&first.native_id).is_none(),"reset must release the old native writer");
    assert!(app.state.chats().list().iter().all(|chat|!chat.is_hidden()||!chat.has_session(&first.native_id)));
}
