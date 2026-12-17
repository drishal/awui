//! Host routing parity: another computer owns its child's session, while local refusals stay local.
#[path = "fixtures/mod.rs"]
mod fixtures;

use awui_orchestrate::{
    HarnessId,
    lifecycle::{CallContext, ChildChatId, ChildHandle, ChildLaunch, ChildSettled, DelegateRequest, HostFuture, HostRouter, Orchestrator, RemoteHost},
    results::ChildItem,
    store::MemoryStore,
    ChatId, SessionId,
};
use fixtures::FakeHost;
use tokio::sync::watch;

#[derive(Clone, Default)]
struct RemoteFake(FakeHost);

impl RemoteFake {
    fn handle(&self, child: ChildChatId) -> ChildHandle {
        ChildHandle {
            chat_id: child.clone(),
            session_id: Some(SessionId::parse(format!("fake:{child}")).unwrap()),
            initial_send: true,
            isolated: None,
            computer_id: Some("0123456789abcdef".into()),
            computer_name: Some("Desk".into()),
            remote_task_id: Some("target-task-1".into()),
            harness_id: Some(HarnessId::parse("fake").unwrap()),
        }
    }
}

impl awui_orchestrate::lifecycle::ChatHost for RemoteFake {
    fn spawn(&self, launch: ChildLaunch) -> HostFuture<'_, ChildHandle> {
        self.0.launches.lock().unwrap().push(launch);
        let handle = self.handle(FakeHost::child(1));
        Box::pin(async move { Ok(handle) })
    }
    fn send(&self, child: &ChildChatId, prompt: &str) -> HostFuture<'_, ()> {
        self.0.prompts.lock().unwrap().push((child.clone(), prompt.to_string()));
        Box::pin(async { Ok(()) })
    }
    fn interrupt(&self, _child: &ChildChatId) -> HostFuture<'_, ()> { Box::pin(async { Ok(()) }) }
    fn items(&self, _child: &ChildChatId) -> HostFuture<'_, Vec<ChildItem>> { Box::pin(async { Ok(Vec::new()) }) }
    fn subscribe_settled(&self, _child: &ChildChatId) -> HostFuture<'_, watch::Receiver<Option<ChildSettled>>> {
        let (send, receive) = watch::channel(None);
        let _ = send;
        Box::pin(async move { Ok(receive) })
    }
}
impl RemoteHost for RemoteFake {
    fn matches_name(&self, name: &str) -> bool { name.eq_ignore_ascii_case("desk") }
    fn name(&self) -> String { "Desk".into() }
    fn owns(&self, child: &ChatId) -> bool { child == &FakeHost::child(1) }
    fn supports_read_only_open(&self, _harness: &HarnessId) -> bool { false }
    fn spawn(&self, launch: ChildLaunch) -> HostFuture<'_, ChildHandle> {
        self.0.launches.lock().unwrap().push(launch);
        let handle = self.handle(FakeHost::child(1));
        Box::pin(async move { Ok(handle) })
    }
    fn send(&self, child: &ChildChatId, prompt: &str) -> HostFuture<'_, ()> {
        self.0.prompts.lock().unwrap().push((child.clone(), prompt.to_string()));
        Box::pin(async { Ok(()) })
    }
    fn interrupt(&self, _child: &ChildChatId) -> HostFuture<'_, ()> { Box::pin(async { Ok(()) }) }
    fn items(&self, _child: &ChildChatId) -> HostFuture<'_, Vec<ChildItem>> { Box::pin(async { Ok(Vec::new()) }) }
    fn subscribe_settled(&self, _child: &ChildChatId) -> HostFuture<'_, watch::Receiver<Option<ChildSettled>>> {
        let (send, receive) = watch::channel(None);
        let _ = send;
        Box::pin(async move { Ok(receive) })
    }
    fn settled_status(&self, _child: &ChatId) -> Option<ChildSettled> { None }
    fn computer_id(&self, _child: &ChatId) -> Option<String> { Some("0123456789abcdef".into()) }
    fn computer_name(&self, _child: &ChatId) -> Option<String> { Some("Desk".into()) }
    fn remote_task(&self, _child: &ChatId) -> Option<String> { Some("target-task-1".into()) }
    fn activity_text(&self) -> Option<String> { None }
}

fn request(computer: Option<&str>) -> DelegateRequest {
    DelegateRequest {
        brief: "Inspect the project".into(), title: None, harness: None, model: None,
        thinking_level: None, role: None, access: None, isolation: None, write_scope: None,
        client_request_id: None, completion_group: None, notify: None, now: 1,
        computer: computer.map(str::to_string), folder: Some("Project".into()), link_origin: None,
    }
}

#[tokio::test]
async fn a_computer_launch_and_its_prompt_use_the_remote_host() {
    let local = FakeHost::default();
    let remote = RemoteFake::default();
    let router = HostRouter::new(local.clone());
    router.insert("0123456789abcdef".into(), std::sync::Arc::new(remote.clone()));
    let mut engine = Orchestrator::open(router, MemoryStore::default()).await.unwrap();
    let caller = CallContext::new("parent", Some("fake:parent"));
    let started = engine.spawn(caller.clone(), &request(Some("desk"))).await.unwrap();
    assert_eq!(started.task.host.as_deref(), Some("Desk"), "the target's resolved name reaches the task view");
    assert_eq!(remote.0.launches.lock().unwrap().len(), 1, "the target owns the new child");
    assert!(local.launches.lock().unwrap().is_empty(), "no local child is spawned");
    assert_eq!(remote.0.prompts.lock().unwrap().len(), 1, "the brief goes to the target's session");
}

#[tokio::test]
async fn local_read_only_capability_is_not_silently_replaced_by_a_remote_router() {
    #[derive(Clone)]
    struct ReadOnlyRefusal;
    impl awui_orchestrate::lifecycle::ChatHost for ReadOnlyRefusal {
        fn spawn(&self, _launch: ChildLaunch) -> HostFuture<'_, ChildHandle> { unreachable!("a refused launch never starts") }
        fn supports_read_only_open(&self, _harness: &HarnessId) -> bool { false }
        fn send(&self, _child: &ChildChatId, _prompt: &str) -> HostFuture<'_, ()> { unreachable!() }
        fn interrupt(&self, _child: &ChildChatId) -> HostFuture<'_, ()> { unreachable!() }
        fn items(&self, _child: &ChildChatId) -> HostFuture<'_, Vec<ChildItem>> { unreachable!() }
        fn subscribe_settled(&self, _child: &ChildChatId) -> HostFuture<'_, watch::Receiver<Option<ChildSettled>>> { unreachable!() }
    }
    let router = HostRouter::new(ReadOnlyRefusal);
    router.insert("0123456789abcdef".into(), std::sync::Arc::new(RemoteFake::default()));
    let mut engine = Orchestrator::open(router, MemoryStore::default()).await.unwrap();
    let request = DelegateRequest { access: Some(awui_orchestrate::Access::ReadOnly), ..request(None) };
    let error = engine.spawn(CallContext::new("parent", Some("fake:parent")), &request).await.unwrap_err();
    assert_eq!(error.code, "read_only_unsupported");
    assert!(error.message.contains("harness fake"), "no silent downgrade or cross-computer substitution: {error}");
}
