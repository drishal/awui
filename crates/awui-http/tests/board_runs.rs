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
    render_env:std::sync::Arc<std::sync::Mutex<Vec<Vec<(String,String)>>>>,
    handle: tokio::task::JoinHandle<()>,
}
impl Drop for App {
    fn drop(&mut self) {
        self.handle.abort();
        let _ = std::fs::remove_dir_all(std::path::Path::new(&self.state.config().state_dir));
    }
}
/// How long a wait may take before it counts as stuck. The Board store syncs every write to
/// disk, so on a machine that is also building, a turn that normally takes milliseconds takes seconds.
const PATIENCE: Duration = Duration::from_secs(60);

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
    let render_env=std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut fake=FakeAdapter::default().with_render_root(&state);fake.credential_recorder=Some(render_env.clone());
    let adapters: Vec<Arc<dyn Adapter>> = vec![
        Arc::new(fake),
        Arc::new(FakeAdapter::new(Some("fake-b"),Some("fake-b")).with_render_root(&state)),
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
        render_env,
        handle,
    }
}
async fn raw(app:&App,path:&str,headers:&[(&str,&str)])->(u16,String){
    let url=format!("{}{}",app.base,path);let headers=headers.iter().map(|(name,value)|((*name).to_string(),(*value).to_string())).collect::<Vec<_>>();
    tokio::task::spawn_blocking(move||{
        let agent=ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
        let mut request=ureq::http::Request::builder().method("GET").uri(url).header("Host","127.0.0.1");
        for (name,value) in headers {request=request.header(name,value);}
        let response=agent.run(request.body("").unwrap()).unwrap();let status=response.status().as_u16();
        let mut pending=Vec::new();let mut buf=[0u8;65536];
        if let Ok(count) = std::io::Read::read(&mut response.into_body().into_reader(),&mut buf) {pending.extend_from_slice(&buf[..count]);}
        (status,String::from_utf8_lossy(&pending).into_owned())
    }).await.unwrap()
}

async fn token_call(app:&App,path:&str,body:Value,token:&str)->(u16,Value){
    let url=format!("{}{}",app.base,path);let body=body.to_string();let token=token.to_string();
    tokio::task::spawn_blocking(move||{
        let agent=ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
        let response=agent.run(ureq::http::Request::builder().method("POST").uri(url).header("Host","127.0.0.1").header("Content-Type","application/json").header("X-Awui-Render-Token",token).body(body).unwrap()).unwrap();
        let status=response.status().as_u16();let body=response.into_body().read_to_string().unwrap_or_default();(status,serde_json::from_str(&body).unwrap_or(json!({"raw":body})))
    }).await.unwrap()
}

async fn call(app: &App, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let (status,body,_)=call_with_cookie(app,method,path,body,None).await;(status,body)
}
async fn call_with_cookie(app:&App,method:&str,path:&str,body:Option<Value>,cookie:Option<&str>)->(u16,Value,Option<String>){
    let url=format!("{}{}",app.base,path);let method=method.to_string();let body=body.map(|value|value.to_string());let cookie=cookie.map(str::to_string);
    tokio::task::spawn_blocking(move||{
        let agent=ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
        let mut request=ureq::http::Request::builder().method(ureq::http::Method::from_bytes(method.as_bytes()).unwrap()).uri(url).header("Host","127.0.0.1").header("Content-Type","application/json");
        if let Some(cookie)=cookie.as_deref(){request=request.header("Cookie",cookie);}
        let response=agent.run(request.body(body.unwrap_or_else(||"{}".into())).unwrap()).unwrap();
        let status=response.status().as_u16();let set_cookie=response.headers().get("set-cookie").and_then(|value|value.to_str().ok()).map(str::to_string);let text=response.into_body().read_to_string().unwrap_or_default();
        (status,serde_json::from_str(&text).unwrap_or(json!({"raw":text})),set_cookie)
    }).await.unwrap()
}
#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_running_projection_becomes_one_settled_record(){
    let app=fixture().await;let id=scenario(&app,"slow").await;
    let started=Instant::now();let seen=loop {
        let snapshot=call(&app,"GET",&format!("/api/rooms/{id}"),None).await.1;
        if let Some(run)=snapshot["records"].as_array().unwrap().iter().find(|row|row["kind"]=="bot_run"&&row["status"]=="running") {
            assert!(!run["id"].as_str().unwrap_or("").is_empty());tokio::time::sleep(Duration::from_millis(10)).await;break run["id"].as_str().unwrap().to_string();
        }
        assert!(started.elapsed()<Duration::from_secs(5),"no opening projection: {snapshot:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let finished=settle(&app,&id).await;
    let runs=finished["records"].as_array().unwrap().iter().filter(|row|row["id"]==seen).collect::<Vec<_>>();assert_eq!(runs.len(),1,"one id must settle in one record, not duplicate: {finished:?}");assert_eq!(runs[0]["status"],"done");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn render_route_bounds_documents_and_requires_its_own_chat_token(){
    let app=fixture().await;let opened=call(&app,"POST","/api/workspaces/open",Some(json!({"path":app.project}))).await.1;
    let chat=call(&app,"POST","/api/chats",Some(json!({"harnessId":"fake","workspaceId":opened["id"]}))).await.1;let id=chat["chatId"].as_str().unwrap();
    let request=app.render_env.lock().unwrap().last().unwrap().clone();
    let token=request.iter().find(|(name,_)|name=="AWUI_RENDER_TOKEN").unwrap().1.clone();
    let url=request.iter().find(|(name,_)|name=="AWUI_RENDER_URL").unwrap().1.clone();assert!(url.ends_with("/api/render"),"the render extension appends /call and /tools: {url}");
    let catalogue=request.iter().find(|(name,_)|name=="AWUI_RENDER_TOOLS_FILE").expect("the render catalogue path").1.clone();
    assert_eq!(std::path::Path::new(&catalogue),app.state.config().state_dir.join("render").join("tools.json"));
    assert_eq!(std::fs::read(&catalogue).unwrap(),include_bytes!("fixtures/render-tools.json"));
    assert_eq!(token_call(&app,&format!("/api/render/{id}"),json!({"html":"<html><h1>Saved</h1></html>","title":"Saved","height":400}),"invalid").await.0,403);
    let saved=token_call(&app,&format!("/api/render/{id}"),json!({"html":"<html><h1>Saved</h1></html>","title":"Saved","height":400}),&token).await;
    assert_eq!(saved.0,200,"{saved:?}");let render=saved.1["id"].as_str().unwrap();assert_eq!(render.len(),32);
    assert_eq!(call(&app,"POST",&format!("/api/chats/{id}/messages"),Some(json!({"text":"htmlrender"}))).await.0,202);
    let started=Instant::now();let render=loop{if let Some(id)=app.state.chats().get(id).and_then(|chat|chat.items().into_iter().find(|item|item["htmlRender"]["id"].is_string())).and_then(|item|item["htmlRender"]["id"].as_str().map(str::to_string)){break id;}assert!(started.elapsed()<PATIENCE,"no saved render link");tokio::time::sleep(Duration::from_millis(20)).await;};
    let (status,doc)=raw(&app,&format!("/api/chats/{id}/html-render/{render}"),&[]).await;assert_eq!(status,200,"doc body {doc}");assert!(doc.contains("Team report"));
    let oversized=token_call(&app,&format!("/api/render/{id}"),json!({"html":"x".repeat(512*1024+1),"title":"Too large","height":400}),&token).await;assert_eq!(oversized.0,400);
    let (status,_not_yours)=raw(&app,&format!("/api/chats/{}/html-render/{render}",awui_harness::chats::uuid_v4()),&[]).await;assert_eq!(status,404);
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn room_spend_and_daily_bot_caps_refuse_new_work_before_recording_it(){
    let app=fixture().await;let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;let created=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=created["room"]["id"].as_str().unwrap();
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await.0,202);let first=settle(&app,&id).await;let total=first["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="bot_run").map(|row|row["usage"]["cost"].as_f64().unwrap_or(0.0)).sum::<f64>();assert!(total>0.0,"{first:?}");assert!(total>0.0);
    let patch=call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"budgets":{"maxCost":total}}))).await;assert_eq!(patch.0,200,"{patch:?}");
    let refused=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await;assert_eq!(refused.0,429,"patch {patch:?} refused {refused:?}");assert_eq!(refused.1["code"],"budget_exceeded");
    assert!(refused.1["raw"].as_str().is_none_or(|raw|!raw.contains("roomtwice")));
    let rooms=call(&app,"GET",&format!("/api/rooms/{id}"),None).await;assert_eq!(rooms.1["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="user").count(),1,"no new user turn is recorded after the refusal: {rooms:?}");
    assert_eq!(call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"budgets":{"maxCost":null}}))).await.0,200);
    let patch=call(&app,"PATCH",&format!("/api/bots/{}",lead["id"].as_str().unwrap()),Some(json!({"maxInvocations":1}))).await;assert_eq!(patch.0,200,"{patch:?}");
    let refused=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await;assert_eq!(refused.0,429,"{refused:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn priced_spend_survives_an_unpriced_run_at_the_bot_and_room_caps(){
    let app=fixture().await;
    let lead=bot(&app,"Atlas","fake").await;
    let scout=bot(&app,"Scout","fake-b").await;
    let created=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;
    let id=created["room"]["id"].as_str().unwrap().to_string();
    let lead_id=lead["id"].as_str().unwrap().to_string();
    let lead_member=created["room"]["members"].as_array().unwrap().iter().find(|member|member["botId"].as_str()==Some(lead_id.as_str())).unwrap()["id"].as_str().unwrap().to_string();
    let run=|name:&str,cost:Value|{let unpriced=if cost.is_null(){1}else{0};json!({"kind":"bot_run","id":name,"turnId":format!("turn-{name}"),"memberId":lead_member.clone(),"invocationId":format!("inv-{name}"),"status":"done","model":"fake/echo","items":[],"usage":{"turns":1,"steps":1,"input":1,"cachedInput":0,"cacheWrite":0,"output":1,"cost":cost,"unpriced":unpriced}})};
    app.state.boards().try_append_records(&id,vec![run("priced",json!(0.04)),run("unpriced",Value::Null)]).unwrap();
    let patched=call(&app,"PATCH",&format!("/api/bots/{lead_id}"),Some(json!({"maxCost":0.04}))).await;assert_eq!(patched.0,200,"{patched:?}");
    let refused=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[lead_member.clone()]}))).await;
    assert_eq!(refused.0,429,"a priced run followed by an unpriced one must still reach the bot's cap: {refused:?}");
    assert_eq!(refused.1["code"],"budget_exceeded");
    assert_eq!(call(&app,"PATCH",&format!("/api/bots/{lead_id}"),Some(json!({"maxCost":null}))).await.0,200);
    let patched=call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"budgets":{"maxCost":0.04}}))).await;assert_eq!(patched.0,200,"{patched:?}");
    let refused=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await;
    assert_eq!(refused.0,429,"an unpriced run must not erase the room's priced total: {refused:?}");
    assert_eq!(call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"budgets":{"maxCost":null}}))).await.0,200);
    let patched=call(&app,"PATCH",&format!("/api/bots/{lead_id}"),Some(json!({"maxInvocations":2}))).await;assert_eq!(patched.0,200,"{patched:?}");
    let refused=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[lead_member.clone()]}))).await;
    assert_eq!(refused.0,429,"both runs count as invocations, priced or not: {refused:?}");
    assert!(app.state.chats().list().is_empty(),"a budget refusal starts no harness chat");
    assert_eq!(call(&app,"PATCH",&format!("/api/bots/{lead_id}"),Some(json!({"maxInvocations":null,"maxCost":0.05}))).await.0,200);
    let accepted=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[lead_member.clone()]}))).await;
    assert_eq!(accepted.0,202,"$0.04 is under a $0.05 cap even beside an unpriced run: {accepted:?}");
    settle(&app,&id).await;
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn adding_and_choosing_a_lead_is_validated_and_durable(){
    let app=fixture().await;let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;let created=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=created["room"]["id"].as_str().unwrap();
    let added=call(&app,"POST",&format!("/api/rooms/{id}/members"),Some(json!({"botId":scout["id"],"handle":"reader","consultable":true,"canLead":true,"consultants":[created["room"]["members"][0]["id"]]}))).await;assert_eq!(added.0,200,"{added:?}");
    let member=added.1["room"]["members"].as_array().unwrap().iter().find(|member|member["handle"]=="reader").unwrap();let id_of_member=member["id"].as_str().unwrap();
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/members"),Some(json!({"botId":scout["id"],"handle":"reader"}))).await.0,409);
    let lead_id=call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"leadMemberId":id_of_member}))).await;assert_eq!(lead_id.0,200,"{lead_id:?}");assert_eq!(lead_id.1["room"]["leadMemberId"],id_of_member,"{lead_id:?}");
    assert_eq!(call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"leadMemberId":"not-a-member"}))).await.1["code"],"unknown_member");
    assert_eq!(call(&app,"PATCH",&format!("/api/rooms/{id}/members/{id_of_member}"),Some(json!({"canLead":false}))).await.0,200);
    let view=app.state.boards().room(id).unwrap();assert!(view.lead_member_id.is_none(),"disabling the current lead must clear the lead id");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn creating_a_room_keeps_the_selected_bot_as_its_lead(){
    let app=fixture().await;let first=bot(&app,"First Pick","fake").await;let marked=bot(&app,"Marked Lead","fake-b").await;
    let (_,workspace)=call(&app,"POST","/api/workspaces/open",Some(json!({"path":app.project}))).await;
    let created=call(&app,"POST","/api/rooms",Some(json!({"name":"Lead Room","workspaceId":workspace["id"],"leadBotId":marked["id"],"members":[{"botId":first["id"],"handle":"first-pick"},{"botId":marked["id"],"handle":"marked-lead"}]}))).await;
    assert_eq!(created.0,201,"{created:?}");
    let selected=created.1["room"]["members"].as_array().unwrap().iter().find(|member|member["botId"]==marked["id"]).unwrap()["id"].clone();
    assert_eq!(created.1["room"]["leadMemberId"],selected,"{created:?}");
    assert_eq!(app.state.boards().room(created.1["room"]["id"].as_str().unwrap()).unwrap().lead_member_id.as_deref(),selected.as_str());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn room_events_use_event_ids_and_replay_missed_work_without_a_second_snapshot(){
    let app=fixture().await;let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;let created=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=created["room"]["id"].as_str().unwrap();
    let (status,initial)=raw(&app,&format!("/api/rooms/{id}/events"),&[]).await;assert_eq!(status,200);assert!(initial.contains("\"type\":\"snapshot\""));
    let cursor=initial.lines().filter_map(|line|line.strip_prefix("id: ")).filter_map(|id|id.parse::<u64>().ok()).max().unwrap_or(0);
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await.0,202);
    let snapshot=settle(&app,&id).await;assert!(snapshot["records"].as_array().unwrap().iter().any(|record|record["kind"]=="bot_run"&&record["status"]=="done"));
    let (status,replayed)=raw(&app,&format!("/api/rooms/{id}/events?lastEventId={cursor}"),&[]).await;assert_eq!(status,200,"{replayed}");assert!(!replayed.contains("\"type\":\"snapshot\""));assert!(replayed.contains("\"type\":\"record\""));assert!(replayed.contains("bot_run"));assert!(!replayed.contains("\"kind\":\"user\",\"text\":\"# awui Board room"));assert!(!replayed.contains("\"type\":\"item\",\"item\":{\"kind\":\"user\""));
    let (status,recovered)=raw(&app,&format!("/api/rooms/{id}/events?lastEventId=9999999"),&[]).await;assert_eq!(status,200);assert!(recovered.contains("\"type\":\"snapshot\""),"an invalid cursor must force a full snapshot");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn busy_members_cannot_be_edited_and_retry_ids_replay_original_turns(){
    let app=fixture().await;
    let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;let created=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=created["room"]["id"].as_str().unwrap();
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"slow","mentions":[]}))).await.0,202);
    let started=Instant::now();while app.state.chats().list().into_iter().all(|chat|chat.status()!=awui_harness::chats::Status::Running){assert!(started.elapsed()<Duration::from_secs(5));tokio::time::sleep(Duration::from_millis(10)).await;}
    let member_id=created["room"]["members"][0]["id"].as_str().unwrap();
    assert_eq!(call(&app,"PATCH",&format!("/api/bots/{}",lead["id"].as_str().unwrap()),Some(json!({"name":"Renamed"}))).await.0,409);
    assert_eq!(call(&app,"DELETE",&format!("/api/rooms/{id}/members/{member_id}"),None).await.0,409);
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/members/{member_id}/reset"),None).await.0,409);
    assert_eq!(call(&app,"PATCH",&format!("/api/rooms/{id}/members/{member_id}"),Some(json!({"enabled":false}))).await.0,409);
    assert_eq!(call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"archived":true}))).await.0,409);
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/stop"),None).await.0,200);settle(&app,&id).await;
    let queued=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"slow","clientId":"retry-one","mentions":[]}))).await;assert_eq!(queued.0,202,"{queued:?}");
    let retried=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"changed","clientId":"retry-one","mentions":[]}))).await;assert_eq!(retried.0,202);assert_eq!(retried.1["turn"]["id"],queued.1["turn"]["id"]);
    settle(&app,&id).await;
    let after=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"another","clientId":"retry-one","mentions":[]}))).await;assert_eq!(after.1["turn"]["id"],queued.1["turn"]["id"]);
    let next=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"ask","clientId":"new-question","mentions":[]}))).await;assert_eq!(next.0,202,"{next:?}");
    let started=Instant::now();loop{let snapshot=call(&app,"GET",&format!("/api/rooms/{id}"),None).await.1;if snapshot["activeTurn"]["state"]=="waiting_for_user"{assert!(!snapshot["pending"].as_array().unwrap().is_empty());break;}assert!(started.elapsed()<Duration::from_secs(6),"waiting state absent {snapshot:?}");tokio::time::sleep(Duration::from_millis(15)).await;}
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/stop"),None).await.0,200);let stopped=settle(&app,&id).await;assert!(stopped["pending"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn a_timeout_prunes_a_pending_request(){
    let app=fixture().await;
    let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;let created=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=created["room"]["id"].as_str().unwrap();
    assert_eq!(call(&app,"PATCH",&format!("/api/rooms/{id}"),Some(json!({"budgets":{"turnWallClockMs":3000}}))).await.0,200);
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"ask","mentions":[]}))).await.0,202);
    first_pending(&app,&id).await;let snapshot=settle(&app,&id).await;assert!(snapshot["pending"].as_array().unwrap().is_empty());
    assert!(snapshot["records"].as_array().unwrap().iter().any(|row|row["kind"]=="bot_run"&&row["status"]=="stopped"),"{snapshot:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn mentions_are_validated_before_spending_any_work(){
    let app=fixture().await;
    let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;let created=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=created["room"]["id"].as_str().unwrap();let member=created["room"]["members"][0]["id"].as_str().unwrap();
    let duplicate=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[member,member]}))).await;assert_eq!(duplicate.0,400);assert_eq!(duplicate.1["code"],"duplicate_mentions");
    let unknown=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":["nobody"]}))).await;assert_eq!(unknown.0,400);assert_eq!(unknown.1["code"],"unknown_member");
    assert_eq!(call(&app,"PATCH",&format!("/api/rooms/{id}/members/{member}"),Some(json!({"enabled":false}))).await.0,200);
    let disabled=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[member]}))).await;assert_eq!(disabled.0,400);assert_eq!(disabled.1["code"],"disabled_member");
    assert!(app.state.chats().list().is_empty());
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn pinned_pages_survive_restart_and_page_guests_cannot_reach_chats(){
    let app=fixture().await;
    let lead=bot(&app,"Atlas","fake").await;let opened=call(&app,"POST","/api/workspaces/open",Some(json!({"path":app.project}))).await.1;let workspace=opened["id"].as_str().unwrap();
    let chat=call(&app,"POST","/api/chats",Some(json!({"harnessId":"fake","workspaceId":workspace}))).await.1;let chat_id=chat["chatId"].as_str().unwrap();
    let sent=call(&app,"POST",&format!("/api/chats/{chat_id}/messages"),Some(json!({"text":"htmlrender"}))).await;assert_eq!(sent.0,202,"{sent:?}");
    let started=Instant::now();let render_id=loop{if let Some(id)=app.state.chats().get(chat_id).and_then(|chat|chat.items().into_iter().find(|item|item["htmlRender"]["id"].is_string())).and_then(|item|item["htmlRender"]["id"].as_str().map(str::to_string)){break id;}assert!(started.elapsed()<PATIENCE,"no rendered page: {:?}",app.state.chats().get(chat_id).map(|chat|chat.items()));tokio::time::sleep(Duration::from_millis(20)).await;};
    let pin=call(&app,"POST","/api/pages",Some(json!({"owner":{"kind":"bot","id":lead["id"]},"renderId":render_id,"chatId":chat_id}))).await;assert_eq!(pin.0,201,"{pin:?}");
    let pages=call(&app,"GET",&format!("/api/team-pages/bot/{}",lead["id"].as_str().unwrap()),None).await;assert_eq!(pages.1["pages"][0]["renderId"],render_id);
    let doc=call(&app,"GET",&format!("/api/pages/bot/{}/document/{render_id}",lead["id"].as_str().unwrap()),None).await;assert_eq!(doc.0,200,"{doc:?}");assert!(doc.1["raw"].as_str().unwrap_or("").contains("Team report"));
    // The picture of a version answers to the pin as the document does: an owned one gets as far as its body.
    for (id,status) in [(render_id.to_string(),400),("0".repeat(32),404)]{let picture=call(&app,"POST",&format!("/api/pages/bot/{}/document/{id}/preview",lead["id"].as_str().unwrap()),Some(json!({}))).await;assert_eq!(picture.0,status,"{picture:?}");}
    let share=call(&app,"POST",&format!("/api/pages/bot/{}/{render_id}/guests",lead["id"].as_str().unwrap()),None).await;assert_eq!(share.0,201,"{share:?}");
    let guest_id=share.1["guest"]["id"].as_str().unwrap();let token=share.1["url"].as_str().unwrap().trim_start_matches("/page-guest/");
    let redeem=call_with_cookie(&app,"POST","/api/page-guest/redeem",Some(json!({"token":token})),None).await;assert_eq!(redeem.0,200,"{redeem:?}");
    let cookie=redeem.2.unwrap().split(';').next().unwrap().to_string();
    let guest=call_with_cookie(&app,"GET","/api/page-guest",None,Some(&cookie)).await;assert_eq!(guest.0,200,"{guest:?}");assert_eq!(guest.1["page"]["renderId"],render_id);
    let guest_history=call_with_cookie(&app,"GET","/api/guest/history",None,Some(&cookie)).await;assert_eq!(guest_history.0,403,"a page guest must never be redirected to a chat");
    let doc_guest=call_with_cookie(&app,"GET",&format!("/api/page-guest/document/{render_id}"),None,Some(&cookie)).await;assert_eq!(doc_guest.0,200);
    let before=std::fs::read_to_string(app.state.config().state_dir.join("pinned-pages.json")).unwrap();assert!(before.contains("Team report"));
    let revoked=call(&app,"DELETE",&format!("/api/pages/bot/{}/{render_id}/guests/{guest_id}",lead["id"].as_str().unwrap()),None).await;assert_eq!(revoked.0,200);assert!(call_with_cookie(&app,"GET","/api/page-guest",None,Some(&cookie)).await.0==410);
    let removed=call(&app,"DELETE",&format!("/api/pages/bot/{}/{render_id}",lead["id"].as_str().unwrap()),None).await;assert_eq!(removed.0,200,"{removed:?}");assert!(call(&app,"GET",&format!("/api/team-pages/bot/{}",lead["id"].as_str().unwrap()),None).await.1["pages"].as_array().unwrap().is_empty());
    assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(app.state.config().state_dir.join("pinned-pages.json")).unwrap()).unwrap()["pages"].as_array().unwrap().len(),0);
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
        assert!(started.elapsed()<PATIENCE,"request never arrived: {snapshot:?}");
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
            started.elapsed() < PATIENCE,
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
            started.elapsed() < PATIENCE,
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
    let initial=raw(&app,&format!("/api/rooms/{id}/events"),&[]).await.1;
    let cursor=initial.lines().filter_map(|line|line.strip_prefix("id: ")).filter_map(|id|id.parse::<u64>().ok()).max().unwrap_or(0);
    let first=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"ask","mentions":[]}))).await;assert_eq!(first.0,202,"{first:?}");
    let second=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await;assert_eq!(second.0,202,"{second:?}");
    // The first turn waits for its answer, so the second is queued however slowly it was accepted.
    let waiting=first_pending(&app,id).await;let request_id=waiting["id"].as_str().unwrap();
    let queued_seen=call(&app,"GET",&format!("/api/rooms/{id}"),None).await.1["queued"].as_array().map_or(0,Vec::len);
    // A turn event says which turn the room is working on, so the queued one has none yet: a client would drop "Working" for it.
    let events=raw(&app,&format!("/api/rooms/{id}/events?lastEventId={cursor}"),&[]).await.1;
    let turns=events.lines().filter_map(|line|line.strip_prefix("data: ")).filter_map(|data|serde_json::from_str::<Value>(data).ok()).filter(|event|event["type"]=="turn").collect::<Vec<_>>();
    assert!(!turns.is_empty()&&turns.iter().all(|event|event["turn"]["id"]==first.1["turn"]["id"]),"{turns:?}");
    let answered=call(&app,"POST",&format!("/api/rooms/{id}/requests/{request_id}/answer"),Some(json!({"answer":{"kind":"confirm","confirmed":true}}))).await;assert_eq!(answered.0,200,"{answered:?}");
    let started=Instant::now();
    let snapshot=loop {
        let current=call(&app,"GET",&format!("/api/rooms/{id}"),None).await.1;
        if current["activeTurn"].is_null(){break current;}
        assert!(started.elapsed()<PATIENCE,"serial turns stalled {current:?}");tokio::time::sleep(Duration::from_millis(30)).await;
    };
    assert!(queued_seen>=1,"a second turn must queue behind the first");assert_eq!(snapshot["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="user").count(),2);assert_eq!(snapshot["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="bot_run"&&row["status"]=="done").count(),2,"{snapshot:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_aborts_live_work_and_clears_the_queue(){
    let app=fixture().await;let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;
    let room=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=room["room"]["id"].as_str().unwrap();
    let sent=call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"halfdone","mentions":[]}))).await;assert_eq!(sent.0,202,"{sent:?}; stored room {:?}",app.state.boards().room(id));
    let started=Instant::now();
    loop { if call(&app,"GET",&format!("/api/rooms/{id}"),None).await.1["activeTurn"]["state"]=="running" { break; } assert!(started.elapsed()<PATIENCE,"the slow Board scenario must remain observable");tokio::time::sleep(Duration::from_millis(10)).await; }
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await.0,202);
    let queued=call(&app,"GET",&format!("/api/rooms/{id}"),None).await.1;assert_eq!(queued["queued"].as_array().unwrap().len(),1,"{queued:?}");
    // The turn counts as running before its chat has been opened, so the chat is waited for as well.
    while app.state.boards().active_room_chat(id).is_none_or(|chat|chat.status()!=awui_harness::chats::Status::Running) {
        assert!(started.elapsed()<PATIENCE,"the room's chat never ran");tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let stopped=call(&app,"POST",&format!("/api/rooms/{id}/stop"),None).await;assert_eq!(stopped.0,200,"{stopped:?}");
    let snapshot=settle(&app,&id).await;assert!(snapshot["queued"].as_array().unwrap().is_empty());assert!(snapshot["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="bot_run").all(|row|row["status"]=="stopped"),"{snapshot:?}");
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn room_run_adds_a_render_to_its_existing_pin(){
    let app=fixture().await;
    let lead=bot(&app,"Atlas","fake").await;let scout=bot(&app,"Scout","fake-b").await;
    let created=room(&app,lead["id"].as_str().unwrap(),scout["id"].as_str().unwrap()).await;let id=created["room"]["id"].as_str().unwrap();
    let opened=call(&app,"POST","/api/workspaces/open",Some(json!({"path":app.project}))).await.1;
    let chat=call(&app,"POST","/api/chats",Some(json!({"harnessId":"fake","workspaceId":opened["id"]}))).await.1;let chat_id=chat["chatId"].as_str().unwrap();
    call(&app,"POST",&format!("/api/chats/{chat_id}/messages"),Some(json!({"text":"htmlrender"}))).await;
    let started=Instant::now();let render_id=loop{if let Some(id)=app.state.chats().get(chat_id).and_then(|chat|chat.items().into_iter().find(|item|item["htmlRender"]["id"].is_string())).and_then(|item|item["htmlRender"]["id"].as_str().map(str::to_string)){break id;}assert!(started.elapsed()<PATIENCE);tokio::time::sleep(Duration::from_millis(20)).await;};
    let pinned=call(&app,"POST","/api/pages",Some(json!({"owner":{"kind":"room","id":id},"renderId":render_id,"chatId":chat_id}))).await;assert_eq!(pinned.0,201,"{pinned:?}");
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomwork","mentions":[]}))).await.0,202);
    let snapshot=settle(&app,&id).await;assert!(snapshot["records"].as_array().unwrap().iter().all(|row|row["status"]!="failed"),"{snapshot:?}");
    let page=call(&app,"GET",&format!("/api/team-pages/room/{id}"),None).await;assert_eq!(page.1["pages"][0]["versions"].as_array().unwrap().len(),2,"a room render joins its existing title-bound pin: {page:?}");
    assert_eq!(page.1["pages"][0]["versions"][1]["source"],"room");
    assert_eq!(call(&app,"POST",&format!("/api/rooms/{id}/messages"),Some(json!({"text":"roomtwice","mentions":[]}))).await.0,202);settle(&app,&id).await;
    let page=call(&app,"GET",&format!("/api/team-pages/room/{id}"),None).await;assert_eq!(page.1["pages"][0]["versions"].as_array().unwrap().len(),2,"ordinary work must not add versions");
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
