//! Shared fake ChatHost: a real watch sender captures terminal events without a process.
use std::{collections::HashMap, sync::{Arc, Mutex}};
use awui_orchestrate::{lifecycle::*, results::ChildItem, SessionId, ChatId};
use tokio::sync::watch;

#[derive(Clone, Default)]
pub struct FakeHost {
    pub launches: Arc<Mutex<Vec<ChildLaunch>>>,
    pub prompts: Arc<Mutex<Vec<(ChatId, String)>>>,
    pub interrupts: Arc<Mutex<Vec<ChatId>>>,
    pub items: Arc<Mutex<HashMap<ChatId, Vec<ChildItem>>>>,
    pub answers: Arc<Mutex<HashMap<ChatId, String>>>,
    pub settled: Arc<Mutex<HashMap<ChatId, watch::Sender<Option<ChildSettled>>>>>,
}
impl FakeHost {
    pub fn child(index: usize) -> ChatId { ChatId::parse(format!("child-{index:04}")).unwrap() }
    pub fn prepare(&self, index: usize, items: Vec<ChildItem>) { self.items.lock().unwrap().insert(Self::child(index), items); }
}
impl ChatHost for FakeHost {
    fn spawn(&self, launch: ChildLaunch) -> HostFuture<'_, ChildHandle> {
        let next = self.prompts.lock().unwrap().len() + 1;
        let id = Self::child(next);
        assert_eq!(launch.harness_id.as_str(), "fake");
        self.launches.lock().unwrap().push(launch.clone());
        Box::pin(async move { Ok(ChildHandle { chat_id: id.clone(), session_id: Some(SessionId::parse(format!("fake:{id}")).unwrap()),isolated:None, computer_id: None, computer_name: None, remote_task_id: None, initial_send: true, harness_id: None }) })
    }
    fn send(&self, child: &ChatId, prompt: &str) -> HostFuture<'_, ()> {
        let child = child.clone();
        self.prompts.lock().unwrap().push((child.clone(), prompt.into()));
        let hold = prompt == "hold";
        let items = self.items.clone(); let subscriptions = self.settled.clone();
        Box::pin(async move {
            if !hold {
                let mut items = items.lock().unwrap();
                let items = items.entry(child.clone()).or_insert_with(Vec::new);
                items.push(ChildItem::assistant("Thorough report before a final numeric item."));
                items.push(ChildItem::assistant("23617"));
                drop(items);
                if let Some(subscription) = subscriptions.lock().unwrap().get(&child) { let _ = subscription.send(Some(ChildSettled::Done)); }
            }
            Ok(())
        })
    }
    fn interrupt(&self, child: &ChatId) -> HostFuture<'_, ()> {
        self.interrupts.lock().unwrap().push(child.clone());
        Box::pin(async { Ok(()) })
    }
    fn items(&self, child: &ChatId) -> HostFuture<'_, Vec<ChildItem>> {
        let items = self.items.lock().unwrap().get(child).cloned().unwrap_or_default();
        Box::pin(async move { Ok(items) })
    }
    fn subscribe_settled(&self, child: &ChatId) -> HostFuture<'_, watch::Receiver<Option<ChildSettled>>> {
        let initial = self.items.lock().unwrap().get(child).filter(|items| !items.is_empty()).map(|_| ChildSettled::Done);
        let (sender, receiver) = watch::channel(initial);
        self.settled.lock().unwrap().insert(child.clone(), sender);
        Box::pin(async move { Ok(receiver) })
    }
}
