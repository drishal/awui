#[path = "fixtures/mod.rs"]
mod fixtures;

use fixtures::FakeHost;
use awui_orchestrate::{lifecycle::{CallContext, DelegateRequest, Effect, Orchestrator}, results::ChildItem, store::MemoryStore, TaskState, TaskOutcome, RequestId};

fn caller() -> CallContext { CallContext::new("parent", Some("fake:parent")) }
fn request(request_id: &str, group: Option<&str>) -> DelegateRequest {
    DelegateRequest { brief: "inspect the parser fixtures".into(), title: Some("Inspect fixtures".into()), harness: None, model: None, thinking_level: None, role: None, access: None, isolation: None, write_scope: None, client_request_id: Some(RequestId::parse(request_id).unwrap()), completion_group: group.map(String::from), notify: None, now: 100, computer: None, folder: None, link_origin: None }
}
async fn engine() -> (FakeHost, MemoryStore, Orchestrator<FakeHost, MemoryStore>) {
    let host = FakeHost::default(); let store = MemoryStore::default(); let engine = Orchestrator::open(host.clone(), store.clone()).await.unwrap();
    (host, store, engine)
}
fn wakes(engine: &Orchestrator<FakeHost, MemoryStore>) -> Vec<String> {
    engine.effects.iter().filter_map(|event| match event { Effect::Wake { text, .. } => Some(text.clone()), _ => None }).collect()
}

#[tokio::test]
async fn duplicate_delegation_spawns_one_child_even_after_settle() {
    let (host, _, mut engine) = engine().await;
    let first = engine.spawn(caller(), &request("duplicate", None)).await.unwrap();
    let id = first.task.id.clone();
    let again = engine.spawn(caller(), &request("duplicate", None)).await.unwrap();
    assert_eq!(again.task.id, id);
    assert!(again.deduplicated);
    assert_eq!(engine.ledger.tasks.len(), 1);
    assert_eq!(host.prompts.lock().unwrap().len(), 1);
    assert_eq!(first.task.state, TaskState::ResultAvailable);
    assert_eq!(engine.ledger.task(&id).unwrap().result.as_ref().unwrap().final_text, "Thorough report before a final numeric item.\n\n23617");
}

#[tokio::test]
async fn an_excessive_depth_never_spawns_a_child_or_underflows_the_remaining_budget() {
    let (host, _, mut engine) = engine().await;
    let mut parent=caller();parent.remaining_depth=Some(0);
    let error=engine.spawn(parent,&request("too-deep",None)).await.unwrap_err();
    assert_eq!(error.code,"max_depth");
    assert!(engine.ledger.tasks.is_empty());assert!(host.launches.lock().unwrap().is_empty());
    let mut parent=caller();parent.depth=u32::MAX;parent.remaining_depth=Some(0);
    let error=engine.spawn(parent,&request("overflow",None)).await.unwrap_err();
    assert_eq!(error.code,"max_depth");
    assert!(engine.ledger.tasks.is_empty());assert!(host.launches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cancel_interrupts_the_child_and_terminal_settle_does_not_become_done() {
    let (host, _, mut engine) = engine().await;
    let slow = DelegateRequest { brief: "hold".into(), client_request_id: None, ..request("cancel", None) };
    let first = engine.spawn(caller(), &slow).await.unwrap();
    assert_eq!(first.task.state, TaskState::Working);
    engine.cancel(&caller(), &first.task.id).await.unwrap();
    assert_eq!(host.interrupts.lock().unwrap().as_slice(), &[first.task.child_chat_id.clone().unwrap()]);
    let task = engine.ledger.task(&first.task.id).unwrap();
    assert_eq!(task.state, TaskState::ResultAvailable);
    assert_eq!(task.outcome, Some(TaskOutcome::Cancelled));
    engine.settle(&first.task.id, TaskOutcome::Done, None, None).await.unwrap();
    assert_eq!(engine.ledger.task(&first.task.id).unwrap().outcome, Some(TaskOutcome::Cancelled));
}

#[tokio::test]
async fn blocked_group_wakes_once_after_all_members_settle_and_status_cannot_cancel_it() {
    let (_, _, mut engine) = engine().await;
    let fast = engine.spawn(caller(), &request("fast", Some("union"))).await.unwrap();
    let slow = DelegateRequest { brief: "hold".into(), client_request_id: None, .. request("slow", Some("union")) };
    let slow = engine.spawn(caller(), &slow).await.unwrap();
    assert!(wakes(&engine).is_empty());
    assert!(wakes(&engine).is_empty());
    assert_eq!(engine.flush_wakes().unwrap(), 0, "group members are not all ready");
    engine.settle(&slow.task.id, TaskOutcome::Done, None, None).await.unwrap();
    assert_eq!(engine.flush_wakes().unwrap(), 1);
    assert_eq!(wakes(&engine).len(), 1);
    let text = wakes(&engine)[0].clone();
    assert!(text.contains(fast.task.id.as_str()));
    assert!(text.contains(slow.task.id.as_str()));
    assert_eq!(engine.flush_wakes().unwrap(), 0);
    let before = engine.status(&caller());
    assert_eq!(before.len(), 2);
    assert_eq!(engine.flush_wakes().unwrap(), 0, "a status read never consumes a wake");
}

#[tokio::test]
async fn interrupted_report_recovers_and_is_woken_once_per_store_reopen() {
    let (host, store, mut engine) = engine().await;
    let pending = DelegateRequest { brief: "hold".into(), client_request_id: Some(RequestId::parse("interrupted").unwrap()), .. request("interrupted", None) };
    let started = engine.spawn(caller(), &pending).await.unwrap();
    assert_eq!(engine.ledger.task(&started.task.id).unwrap().outcome, None);
    engine.recover().await.unwrap();
    let id = started.task.id.clone();
    let task = engine.ledger.task(&id).unwrap();
    assert_eq!(task.outcome, Some(TaskOutcome::Interrupted));
    assert!(task.wake.pending_since.is_some());
    // Opening a parent recovers the stored pointer; it never reopens the dead child implicitly.
    let reopened = Orchestrator::open(host.clone(), store.clone()).await.unwrap();
    assert_eq!(reopened.ledger.task(&id).unwrap().outcome, Some(TaskOutcome::Interrupted));
}

#[tokio::test]
async fn huge_answer_round_trips_at_character_offsets_without_u16_slicing() {
    let (host, _, mut engine) = engine().await;
    let text = format!("{}{}", include_str!("fixtures/long-report.txt"), "Detailed report evidence.\n".repeat(1_400));
    let child = FakeHost::child(1);
    host.items.lock().unwrap().insert(child, vec![ChildItem::assistant(text.clone())]);
    let brief = DelegateRequest { brief: "hold".into(), client_request_id: None, ..request("long", None) };
    let started = engine.spawn(caller(), &brief).await.unwrap();
    engine.settle(&started.task.id, TaskOutcome::Done, None, None).await.unwrap();
    let id = started.task.id.clone();
    let mut collected = String::new(); let mut offset = 0;
    loop {
        let page = engine.read(&caller(), &id, offset, Some(8_000)).await.unwrap();
        collected.push_str(&page.text);
        offset = match page.next_offset { Some(next) => next, None => break };
    }
    let stored = &engine.ledger.task(&id).unwrap().result.as_ref().unwrap().final_text;
    assert!(stored.chars().count() <= 20_000);
    assert!(stored.len() > 10_000);
    assert_eq!(collected, *stored);
    assert!(engine.ledger.task(&id).unwrap().wake.delivered_at.is_some(), "a final explicit page and a delivered wake both consumed the result");
}

#[tokio::test]
async fn final_report_includes_prior_thorough_item_not_only_a_numeric_answer() {
    let (_, _, mut engine) = engine().await;
    let id = engine.spawn(caller(), &request("numeric", None)).await.unwrap().task.id;
    assert_eq!(engine.ledger.task(&id).unwrap().result.as_ref().unwrap().final_text, "Thorough report before a final numeric item.\n\n23617");
    let first = engine.read(&caller(), &id, 0, None).await.unwrap();
    assert!(first.returned_final_result());
    assert_eq!(first.text, engine.ledger.task(&id).unwrap().result.as_ref().unwrap().final_text);
}
fn host_unused() -> FakeHost { FakeHost::default() }
