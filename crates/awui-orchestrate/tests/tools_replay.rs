#[path = "fixtures/mod.rs"] mod fixtures;
use awui_orchestrate::{
    decisions::DecisionStore,
    lifecycle::{CallContext, Effect, Orchestrator},
    store::MemoryStore,
    tools::{dispatch, DispatchContext, ToolCall, ToolServices, MAX_WAIT_MS},
    residents::ResidentStore,
    residents::ResidentRecord,
    targets::{Choice, HarnessRow, ProfileRow, ProjectRow, Targets},
    roles::DelegationRole,
    TaskOutcome,
};
use fixtures::FakeHost;
use serde_json::json;

fn caller() -> CallContext { CallContext::new("parent", Some("fake:parent")) }
async fn engine() -> (FakeHost, Orchestrator<FakeHost, MemoryStore>) {
    let host = FakeHost::default();
    let engine = Orchestrator::open(host.clone(), MemoryStore::default()).await.unwrap();
    (host, engine)
}
fn row(id: &str, models: &[&str]) -> HarnessRow {
    HarnessRow { id: id.parse().unwrap(), name: format!("{id} agent"), available: true, reason: None, default_model: None, models: models.iter().map(|model| model.to_string()).collect(), hidden: Vec::new(), thinking_levels: Vec::new(), permission_modes: Some(vec!["ask".into(), "yolo".into()]) }
}
fn keeper() -> ProfileRow { ProfileRow { id: "b-keeper".into(), name: "keeper".into(), harness_id: "codex".parse().unwrap(), model: Some("gpt-6-luna".into()), thinking_level: None, permission_mode: None, role: Some("reviewer".into()), note: None, preferred: false, instructions: "Be strict.".into() } }
fn targets() -> Targets {
    Targets { harnesses: vec![row("fake", &["acme/good"]), row("codex", &["gpt-6-luna"])], profiles: vec![keeper()], projects: vec![ProjectRow { id: "p2".into(), name: "other".into(), path: "/other".into() }], name_projects: true }
}
fn call(name: &str, args: serde_json::Value) -> ToolCall { ToolCall::new(name, args) }

#[tokio::test]
async fn delegate_read_only_and_role_shape_live_works() {
    let (host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let context = DispatchContext::new(caller());
    let answer = dispatch(call("delegate_task", json!({"brief": "Inventory files", "access": "read-only", "title": "Inventory"})), &mut engine, &context, &mut services).await.unwrap();
    let id = answer.data["id"].as_str().unwrap();
    assert_eq!(id.len(), 8);
    assert!(answer.data["state"].is_string());
    let task = engine.ledger.task(&id.parse().unwrap()).unwrap();
    assert_eq!(task.access, Some(awui_orchestrate::Access::ReadOnly));
    assert!(host.launches.lock().unwrap()[0].read_only);
    assert!(host.prompts.lock().unwrap()[0].1.starts_with("Report in under ~300 lines; cite file:line; no edits."));
    assert!(answer.text.contains(MAX_WAIT_MS.to_string().as_str()) || answer.text.contains("Its report comes to you by itself when it finishes: end your turn now unless you have other work."));
    engine.flush_wakes().unwrap();
    assert!(engine.take_effects().iter().any(|effect| matches!(effect, Effect::Wake { .. })));
}

#[tokio::test]
async fn task_ids_pages_repeat_wait_and_repeated_delegation_work() {
    let (_host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let context = DispatchContext::new(caller());
    let args = json!({"brief": "hold", "clientRequestId": "same-request"});
    let started = dispatch(call("delegate_task", args.clone()), &mut engine, &context, &mut services).await.unwrap();
    let again = dispatch(call("delegate_task", args), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(started.data["id"], again.data["id"]);
    let id = started.data["id"].as_str().unwrap();
    let listed = dispatch(call("task_status", json!({})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(listed.data["tasks"].as_array().unwrap().len(), 1);
    let error = dispatch(call("task_status", json!({"taskId": "does-not-exist"})), &mut engine, &context, &mut services).await.unwrap_err();
    assert!(error.message.contains("Your live and recent tasks are:"));
    assert!(error.message.contains(id));
    let wait = dispatch(call("thread_wait", json!({"taskIds": [format!("{}", &id[..3])], "waitMs": 25_000})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(wait.data["tasks"].as_array().unwrap().len(), 1);
    let repeat = dispatch(call("thread_wait", json!({"taskIds": [&id[..3]], "waitMs": 25_000})), &mut engine, &context, &mut services).await.unwrap_err();
    assert_eq!(repeat.code, "wait_unchanged");
    assert!(repeat.message.contains("end your turn now unless you have other work"));
    let result = dispatch(call("task_status", json!({"taskId": &id[..3]})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(result.data["tasks"][0]["id"].as_str().unwrap(), id);
    let longer = dispatch(call("thread_wait", json!({"taskIds": [id], "waitMs": 25_001})), &mut engine, &context, &mut services).await.unwrap_err();
    assert_eq!(longer.code, "wait_too_long");
}

#[tokio::test]
async fn settled_result_pages_by_offset_and_cancel_interrupts_child() {
    let (_host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let context = DispatchContext::new(caller());
    let started = dispatch(call("delegate_task", json!({"brief": "inspect"})), &mut engine, &context, &mut services).await.unwrap();
    let id = started.data["id"].as_str().unwrap().to_string();
    let page = dispatch(call("thread_read", json!({"taskId": &id[..3], "offset": 4, "limit": 4})), &mut engine, &context, &mut services).await.unwrap();
    assert!(page.truncated);
    assert!(page.data["nextOffset"].as_u64().unwrap() > 4);
    let final_page = dispatch(call("thread_read", json!({"taskId": id, "offset": 60, "limit": 20_000})), &mut engine, &context, &mut services).await.unwrap();
    assert!(!final_page.truncated);
    let cancelled = dispatch(call("task_cancel", json!({"taskId": &id[..3]})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(cancelled.data["task"]["state"], "result_available");
}

#[tokio::test]
async fn thread_send_and_cancel_use_the_same_child_chat() {
    let (host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let context = DispatchContext::new(caller());
    let started = dispatch(call("delegate_task", json!({"brief": "hold"})), &mut engine, &context, &mut services).await.unwrap();
    let id = started.data["id"].as_str().unwrap();
    assert!(started.data["childChatId"].is_string());
    dispatch(call("thread_send", json!({"taskId": id, "text": "continue"})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(host.prompts.lock().unwrap().len(), 2);
    assert_eq!(host.prompts.lock().unwrap()[1].1, "continue");
    dispatch(call("task_cancel", json!({"taskId": id})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(engine.ledger.task(&id.parse().unwrap()).unwrap().outcome, Some(TaskOutcome::Cancelled));
    assert_eq!(host.interrupts.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_task_is_handed_over_once_and_never_from_a_worker_that_shares_the_tree() {
    let (host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let mut context = DispatchContext::new(caller());
    context.limits.max_children_per_chat = 1;
    let mut ask = async |engine: &mut Orchestrator<FakeHost, MemoryStore>, args: serde_json::Value| dispatch(call("delegate_task", args), engine, &context, &mut services).await;
    let writer = ask(&mut engine, json!({"brief": "hold", "access": "write"})).await.unwrap().data["id"].as_str().unwrap().to_string();
    let refused = ask(&mut engine, json!({"brief": "again", "replaces": writer})).await.unwrap_err();
    assert_eq!(refused.code, "unsafe_replace");
    assert!(engine.ledger.task(&writer.parse().unwrap()).unwrap().state.is_live(), "a refusal stops nothing");
    engine.cancel(&caller(), &writer.parse().unwrap()).await.unwrap();

    let reader = ask(&mut engine, json!({"brief": "hold", "access": "read-only"})).await.unwrap().data["id"].as_str().unwrap().to_string();
    let before = host.interrupts.lock().unwrap().len();
    // The chat is at its limit of one: the old task's place is the new one's.
    let args = json!({"brief": "hold on", "access": "read-only", "replaces": &reader[..4], "clientRequestId": "hand-over"});
    let next = ask(&mut engine, args.clone()).await.unwrap().data["id"].as_str().unwrap().to_string();
    assert_eq!(host.interrupts.lock().unwrap().len(), before + 1);
    assert_eq!(engine.ledger.task(&reader.parse().unwrap()).unwrap().outcome, Some(TaskOutcome::Cancelled));
    assert_eq!(engine.ledger.task(&next.parse().unwrap()).unwrap().replaces.as_ref().unwrap().as_str(), reader);
    assert_eq!(ask(&mut engine, args).await.unwrap().data["id"], next.as_str(), "a repeat is the same task");
    for id in [&next, &reader] { assert_eq!(ask(&mut engine, json!({"brief": "x", "access": "read-only", "replaces": id})).await.unwrap_err().code, "already_replaced"); }
}

#[tokio::test]
async fn a_recipe_drafts_an_ordinary_plan_and_starts_nothing() {
    let (host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let mut context = DispatchContext::new(caller());
    let tasks = serde_json::from_value(json!([{"id": "trace", "prompt": "Trace {{bug}}"}, {"id": "fix", "prompt": "Fix {{bug}}", "dependsOn": ["trace"]}])).unwrap();
    context.recipes = vec![awui_orchestrate::recipes::Recipe::new("Trace and fix", tasks, 1).unwrap()];
    let listed = dispatch(call("list_profiles", json!({})), &mut engine, &context, &mut services).await.unwrap();
    assert!(listed.text.contains("- recipe:trace-and-fix · trace → fix · inputs: bug"), "{}", listed.text);
    let draft = dispatch(call("plan_workers", json!({"action": "save", "recipe": "trace-and-fix", "inputs": {"bug": "the crash"}})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!((draft.data["state"].as_str(), draft.data["plan"]["tasks"][1]["prompt"].as_str(), draft.data["plan"]["title"].as_str()), (Some("draft"), Some("Fix the crash"), Some("Trace and fix")));
    assert!(host.prompts.lock().unwrap().is_empty());
    for (args, code) in [(json!({"action": "save", "recipe": "nope"}), "unknown_recipe"), (json!({"action": "save", "recipe": "trace-and-fix"}), "invalid_recipe"), (json!({"action": "confirm", "recipe": "trace-and-fix", "planId": "0123456789abcdef"}), "invalid_request")] {
        assert_eq!(dispatch(call("plan_workers", args), &mut engine, &context, &mut services).await.unwrap_err().code, code);
    }
}

#[tokio::test]
async fn read_only_brief_role_and_unsupported_decision_are_checked() {
    let (_host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let mut context = DispatchContext::new(caller());
    context.targets = targets();
    let bad = dispatch(call("delegate_task", json!({"brief": "Inspect", "model": "acme/missing"})), &mut engine, &context, &mut services).await.unwrap_err();
    assert!(bad.message.contains("acme/good"));
    assert!(dispatch(call("request_decision", json!({"question": "Proceed?", "decisionId": "approach"})), &mut engine, &context, &mut services).await.unwrap_err().code.contains("not_delegated"));
    services.decisions = Some(DecisionStore::memory());
    let start = dispatch(call("delegate_task", json!({"brief": "hold"})), &mut engine, &context, &mut services).await.unwrap();
    let mut child = DispatchContext::new(CallContext::new(start.data["childChatId"].as_str().unwrap(), Some("fake:parent")));
    child.caller.session_id = None;
    let first = dispatch(call("request_decision", json!({"question": "Proceed?", "decisionId": "approach"})), &mut engine, &child, &mut services).await.unwrap();
    assert!(first.data["gateRequest"]["id"].as_str().unwrap().starts_with("dc-"));
    let second = dispatch(call("request_decision", json!({"question": "Reworded question forbidden to ask twice", "decisionId": "approach"})), &mut engine, &child, &mut services).await.unwrap();
    assert_eq!(first.data["decision"]["id"], second.data["decision"]["id"]);
    assert_eq!(services.decisions.as_ref().unwrap().decisions().len(), 1);
}

type Opened = std::sync::Arc<std::sync::Mutex<Vec<(ResidentRecord, Option<Choice>, Option<String>)>>>;
fn opener(opened: &Opened) -> awui_orchestrate::tools::OpenResident {
    let opened = opened.clone();
    std::sync::Arc::new(move |record, choice, prompt| {
        let native = if record.native_id.is_empty() { format!("{}:own-{}", record.harness_id, record.name) } else { record.native_id.clone() };
        opened.lock().unwrap().push((record, choice, prompt));
        Box::pin(async move { Ok(native) })
    })
}
#[tokio::test]
async fn a_resident_gets_a_chat_of_its_own_and_keeps_it() {
    let (_host, mut engine) = engine().await;
    let mut context = DispatchContext::new(caller());
    context.targets = targets();
    let opened = Opened::default();
    let mut services = ToolServices { residents: Some(ResidentStore::memory()), open_resident: Some(opener(&opened)), ..Default::default() };
    let unknown = dispatch(call("resident_agent", json!({"name":"watcher"})), &mut engine, &context, &mut services).await.unwrap_err();
    assert!(unknown.message.contains("pass prompt"));
    let made = dispatch(call("resident_agent", json!({"name":"watcher", "prompt":"Inspect", "profile":"keeper", "note":{"key":"focus", "text":"Core only. apiKey=abc123XYZ456"}})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!((made.data["harnessId"].as_str(), made.data["nativeId"].as_str(), made.data["botId"].as_str()), (Some("codex"), Some("codex:own-watcher"), Some("b-keeper")));
    assert_eq!(services.residents.as_ref().unwrap().bound_by_name("watcher").unwrap().notes[0].text, "Core only. [redacted credential]");
    {
        let opened = opened.lock().unwrap();
        assert_eq!(opened.len(), 2, "opened, then prompted");
        assert_eq!(opened[0].1.as_ref().unwrap().model.as_deref(), Some("gpt-6-luna"));
        assert_eq!(opened[1].0.native_id, "codex:own-watcher");
        assert_eq!(opened[1].2.as_deref(), Some("You are keeper. Your standing instructions:\nBe strict.\n\nInspect\n\n[awui resident memory, redacted]\nfocus: Core only. [redacted credential]"));
    }
    dispatch(call("resident_agent", json!({"name":"watcher", "bot":null, "prompt":"Continue"})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(services.residents.as_ref().unwrap().bound_by_name("watcher").map(|record| record.bot_id.clone()), None);
    assert_eq!(opened.lock().unwrap().len(), 3);
    assert!(opened.lock().unwrap()[2].2.as_deref().unwrap().starts_with("Continue"));
    assert!(engine.ledger.tasks.is_empty());
}

#[tokio::test]
async fn a_delegation_reaches_the_harness_model_mode_and_project_it_names() {
    let (host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let mut context = DispatchContext::new(caller());
    context.targets = targets();
    dispatch(call("delegate_task", json!({"brief":"hold", "harness":"harness:codex", "model":"openai/gpt-6-luna", "permissionMode":"YOLO", "workspaceId":"p2", "writeScope":["src/**"]})), &mut engine, &context, &mut services).await.unwrap();
    let launch = host.launches.lock().unwrap()[0].clone();
    assert_eq!((launch.harness_id.as_str(), launch.model.as_deref(), launch.permission_mode.as_deref(), launch.workspace_path.as_str()), ("codex", Some("gpt-6-luna"), Some("yolo"), "/other"));
    let task = engine.ledger.tasks[0].clone();
    assert_eq!(task.workspace_path, "/other");
    assert!(task.scope.unwrap().scratch_dir.unwrap().starts_with("/other/.awui/scratch/"));

    let named = dispatch(call("delegate_task", json!({"brief":"hold the line", "profile":"keeper"})), &mut engine, &context, &mut services).await.unwrap();
    let task = engine.ledger.tasks[0].clone();
    assert_eq!((task.harness_id.as_str(), task.profile.as_deref(), task.role.as_str(), named.data["title"].as_str()), ("codex", Some("b-keeper"), "reviewer", Some("hold the line")));
    assert!(host.prompts.lock().unwrap().last().unwrap().1.contains("Be strict.\n\nThe task:\nhold the line"));

    for (arguments, code) in [
        (json!({"brief":"hold", "harness":"cursor"}), "unknown_harness"),
        (json!({"brief":"hold", "workspaceId":"nope"}), "unknown_project"),
        (json!({"brief":"hold", "access":"read-only", "permissionMode":"yolo"}), "invalid_request"),
        (json!({"brief":"hold", "computer":"desk", "profile":"keeper"}), "invalid_request"),
    ] {
        assert_eq!(dispatch(call("delegate_task", arguments), &mut engine, &context, &mut services).await.unwrap_err().code, code);
    }
    context.caller_kind = awui_orchestrate::tools::OrchCallerKind::ReadOnlyPermission;
    assert_eq!(dispatch(call("delegate_task", json!({"brief":"hold", "access":"write"})), &mut engine, &context, &mut services).await.unwrap_err().code, "caller_read_only");
    // The same over a link: only read-only work, and a role named alone goes with that limit for the other computer to hold.
    for arguments in [json!({"brief":"hold", "computer":"desk"}), json!({"brief":"hold", "computer":"desk", "role":"fixer", "access":"write"})] {
        assert_eq!(dispatch(call("delegate_task", arguments), &mut engine, &context, &mut services).await.unwrap_err().code, "caller_read_only");
    }
    for (arguments, decides, read_only) in [
        (json!({"brief":"hold", "computer":"desk", "role":"explorer"}), true, true),
        (json!({"brief":"hold", "computer":"desk", "role":"review", "harness":"codex", "access":"read-only"}), false, true),
    ] {
        dispatch(call("delegate_task", arguments), &mut engine, &context, &mut services).await.unwrap();
        let launch = host.launches.lock().unwrap().last().unwrap().clone();
        assert_eq!((launch.role_decides, launch.read_only), (decides, read_only));
    }
}

#[tokio::test]
async fn a_configured_role_starts_without_an_access_of_its_own_and_its_model_is_checked() {
    let (host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let mut context = DispatchContext::new(caller());
    context.targets = targets();
    let role: DelegationRole = serde_json::from_value(json!({"id":"explorer", "route":"look around", "harness":"fake", "model":"acme/good", "access":"write"})).unwrap();
    context.roles = vec![role];
    dispatch(call("delegate_task", json!({"brief":"hold", "role":"explorer"})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(host.launches.lock().unwrap()[0].model.as_deref(), Some("acme/good"));
    assert!(dispatch(call("delegate_task", json!({"brief":"hold", "role":"explorer", "harness":"fake"})), &mut engine, &context, &mut services).await.unwrap_err().message.contains("cannot be combined"));
    assert!(dispatch(call("list_profiles", json!({})), &mut engine, &context, &mut services).await.unwrap().text.contains("role:explorer · fake acme/good · write"));
}

#[tokio::test]
async fn the_listing_names_every_harness_profile_and_project() {
    let (_host, mut engine) = engine().await;
    let mut context = DispatchContext::new(caller());
    context.targets = targets();
    let listed = dispatch(call("list_profiles", json!({})), &mut engine, &context, &mut ToolServices::default()).await.unwrap();
    for line in ["- b-keeper · keeper · codex · gpt-6-luna · reviewer", "- harness:fake · fake agent · its own default model · models: acme/good · modes: ask, yolo", "- harness:codex ", "- p2 · other", "Delegation budget:"] {
        assert!(listed.text.contains(line), "{line} in\n{}", listed.text);
    }
    assert_eq!(listed.data["harnesses"][1]["models"], json!(["gpt-6-luna"]));
}

#[tokio::test]
async fn scoped_delegation_assigns_the_task_scratch_before_launch() {
    let (host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let context = DispatchContext::new(caller());
    let answer = dispatch(call("delegate_task", json!({"brief":"inspect", "writeScope":["src/**"]})), &mut engine, &context, &mut services).await.unwrap();
    let task = engine.ledger.task(&answer.data["id"].as_str().unwrap().parse().unwrap()).unwrap();
    let scope = task.scope.as_ref().unwrap();
    assert_eq!(scope.globs, ["src/**"]);
    assert_eq!(scope.scratch_dir.as_deref(), Some(format!("/work/.awui/scratch/{}", task.id).as_str()));
    assert!(scope.scratch_dir.as_ref().unwrap().contains(task.id.as_str()));
    assert_eq!(host.launches.lock().unwrap().len(), 1);
}

#[test]
fn resident_null_unbind_and_note_redaction_serde_are_kept() {
    let args: awui_orchestrate::tools::ResidentAgentArgs = serde_json::from_value(json!({"name":"keeper", "bot":null, "note":{"key":"focus","text":"Core only"}})).unwrap();
    assert_eq!(args.bot, Some(None));
    assert_eq!(args.note.unwrap().text, "Core only");
}
#[tokio::test]
async fn plans_persist_drafts_assign_workers_and_cancel() {
    let (_host, mut engine) = engine().await;
    let context = DispatchContext::new(caller());
    let mut services = ToolServices::default();
    let saved = dispatch(call("plan_workers", json!({"action":"save", "title":"Inventory", "tasks":[{"id":"inspect", "prompt":"inspect", "writeScope":[]}], "maxParallel":1})), &mut engine, &context, &mut services).await.unwrap();
    let id = saved.data["planId"].as_str().unwrap_or(saved.data["plan"]["id"].as_str().unwrap()).to_string();
    assert_eq!(services.plans.records.len(), 1);
    let confirmed = dispatch(call("plan_workers", json!({"action":"confirm", "planId":id})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(confirmed.data["state"], "running");
    assert!(engine.ledger.tasks.is_empty(), "confirming answers at once; the server starts the workers");
    let again = dispatch(call("plan_workers", json!({"action":"confirm", "planId":id})), &mut engine, &context, &mut services).await.unwrap_err();
    assert_eq!(again.code, "plan_not_draft");
    let cancelled = dispatch(call("plan_workers", json!({"action":"cancel", "planId":id})), &mut engine, &context, &mut services).await.unwrap();
    assert_eq!(cancelled.data["plan"]["status"], "cancelled");
}

#[tokio::test]
async fn listing_pages_reach_models_beyond_the_first_sixty_four() {
    let (_,mut engine)=engine().await;
    let mut context=DispatchContext::new(caller());
    context.targets=targets();
    context.targets.harnesses[0].models=(0..70).map(|i|format!("provider/model-{i}")).collect();
    let mut services=ToolServices::default();
    let first=dispatch(call("list_profiles",json!({"harness":"fake"})),&mut engine,&context,&mut services).await.unwrap();
    assert_eq!(first.data["nextOffset"],64);
    let last=dispatch(call("list_profiles",json!({"harness":"fake","offset":64})),&mut engine,&context,&mut services).await.unwrap();
    assert_eq!(last.data["models"][5],"provider/model-69");
    assert!(last.data["nextOffset"].is_null());
}
