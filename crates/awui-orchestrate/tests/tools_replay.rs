#[path = "fixtures/mod.rs"] mod fixtures;
use awui_orchestrate::{
    decisions::DecisionStore,
    lifecycle::{CallContext, Effect, Orchestrator},
    store::MemoryStore,
    tools::{dispatch, DispatchContext, ToolCall, ToolServices, MAX_WAIT_MS},
    residents::ResidentStore,
    residents::ResidentRecord,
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
async fn read_only_brief_role_and_unsupported_decision_are_checked() {
    let (_host, mut engine) = engine().await;
    let mut services = ToolServices::default();
    let mut context = DispatchContext::new(caller());
    context.models.push(awui_orchestrate::roles::ModelEntry { harness: "fake".parse().unwrap(), id: "acme/good".into() });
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

static RESUMES: std::sync::Mutex<std::vec::Vec<String>> = std::sync::Mutex::new(Vec::new());
fn resume_native(record: &ResidentRecord, prompt: Option<&str>) -> std::pin::Pin<Box<dyn std::future::Future<Output=Result<(), awui_orchestrate::lifecycle::OrchestrationError>> + Send + 'static>> {
    let note = format!("{} {}", record.native_id, prompt.unwrap_or(""));
    RESUMES.lock().unwrap().push(note);
    Box::pin(async { Ok(()) })
}
#[tokio::test]
async fn resident_tool_reuses_store_and_redacts_then_unbinds() {
    let (_host, mut engine) = engine().await;
    let context = DispatchContext::new(caller());
    let mut services = ToolServices { residents: Some(ResidentStore::memory()), resume_resident: Some(resume_native), ..Default::default() };
    dispatch(call("resident_agent", json!({"name":"watcher", "prompt":"Inspect", "bot":"keeper", "note":{"key":"focus", "text":"Core only. apiKey=abc123XYZ456"}})), &mut engine, &context, &mut services).await.unwrap();
    let store = services.residents.as_ref().unwrap();
    let record = store.bound_by_name("watcher").unwrap();
    assert_eq!(record.native_id, "fake:parent");
    assert_eq!(record.notes[0].text, "Core only. [redacted credential]");
    dispatch(call("resident_agent", json!({"name":"watcher", "bot":null, "prompt":"Continue"})), &mut engine, &context, &mut services).await.unwrap();
    let record = services.residents.as_ref().unwrap().by_name(&awui_orchestrate::residents::ResidentCaller { chat_id: "parent".parse().unwrap(), session_id: Some("fake:parent".parse().unwrap()) }, "watcher").unwrap();
    assert_eq!(record.bot_id, None);
    assert_eq!(RESUMES.lock().unwrap().len(), 2);
    assert!(engine.ledger.tasks.is_empty());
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
