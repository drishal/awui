//! Target-side approval queue: bounded owner cards, immutable decisions, and link-scoped grants.
//! Summaries name a method and a target only; prompt text and file bytes never enter this module.
use std::{collections::{BTreeMap,BTreeSet}, sync::{Arc,Mutex}};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

pub const MAX_PENDING: usize = 32;
pub const MAX_PER_NODE: usize = 4;
pub const APPROVAL_TTL_MS: i64 = 5 * 60_000;
pub const MAX_APPROVAL_SUMMARY: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Decision { AllowOnce, AllowForLink, Deny }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome { Allow, Deny, Expired }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict { Ok, NotFound, Limit }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    #[serde(rename = "peerName")] pub peer_name: String,
    #[serde(rename = "nodeId")] pub node_id: String,
    pub method: String,
    pub cap: String,
    pub summary: String,
    pub root: Option<String>,
    #[serde(rename = "createdAt")] pub created_at: i64,
    #[serde(rename = "expiresAt")] pub expires_at: i64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalAsk {
    pub node_id: String,
    pub peer_name: String,
    pub method: String,
    pub cap: String,
    pub root: Option<String>,
    pub summary: String,
}

// The holder and its granted set share one identity/equality check, so a link close
// revokes only this link's grants and drops no unrelated caller's pending question.
#[derive(Clone, Debug)]
pub struct LinkGrants {
    state: Arc<Mutex<Option<LinkState>>>,
}
#[derive(Debug)]
struct LinkState { node_id: Option<String>, caps: BTreeSet<(String, Option<String>)> }
impl Default for LinkGrants { fn default() -> Self { Self::new() } }
impl LinkGrants {
    pub fn new() -> Self { Self { state: Arc::new(Mutex::new(Some(LinkState { node_id: None, caps: BTreeSet::new() }))) } }
    fn held(&self, cap: &str, root: Option<&str>) -> bool {
        self.state.lock().ok().and_then(|state| state.as_ref().map(|state| state.caps.contains(&(cap.into(),root.map(str::to_string))))).unwrap_or(false)
    }
    fn grant(&self, cap: &str, root: Option<&str>) {
        if let Ok(mut state) = self.state.lock() && let Some(state) = state.as_mut() { state.caps.insert((cap.into(),root.map(str::to_string))); }
    }
    fn close(&self) { if let Ok(mut state) = self.state.lock() { *state = None; } }
    fn same_link(&self, other: &Self) -> bool { Arc::ptr_eq(&self.state, &other.state) }
}
struct Pending {
    approval: Approval,
    link: LinkGrants,
    waiters: Vec<(LinkGrants, broadcast::Sender<Outcome>)>,
}
#[derive(Clone)]
pub struct ApprovalQueue { pending: Arc<Mutex<BTreeMap<String, Pending>>> }
impl Default for ApprovalQueue { fn default() -> Self { Self::new() } }
impl ApprovalQueue {
    pub fn new() -> Self { Self { pending: Arc::new(Mutex::new(BTreeMap::new())) } }
    pub fn open_link(&self) -> LinkGrants { LinkGrants::new() }
    pub fn list(&self, now: i64) -> Vec<Approval> {
        self.prune(now);
        self.pending.lock().map(|pending| pending.values().map(|entry| entry.approval.clone()).collect()).unwrap_or_default()
    }
    /// Wait for a person. A duplicated scope joins the existing card, not a second card.
    /// Subscribe before awaiting a person. This ordering means a fast answer cannot be lost.
    /// Crate-visible so the HTTP owner routes subscribe before their answer, exactly as the wire does.
    pub fn watch(&self, link: &LinkGrants, info: &ApprovalAsk, now: i64) -> Option<broadcast::Receiver<Outcome>> {
        if let Some(node_id) = link.state.lock().ok().and_then(|state| state.as_ref().and_then(|state| state.node_id.clone()))
            && node_id != info.node_id { return None }
        if let Ok(mut state) = link.state.lock() && let Some(state) = state.as_mut() { state.node_id = Some(info.node_id.clone()); }
        if link.held(&info.cap, info.root.as_deref()) { return None }
        self.prune(now);
        let mut pending = self.pending.lock().unwrap_or_else(|error| error.into_inner());
        if pending.len() >= MAX_PENDING || pending.values().filter(|entry| entry.approval.node_id == info.node_id).count() >= MAX_PER_NODE { return None }
        let id = if let Some(entry) = pending.values().find(|entry| entry.approval.node_id == info.node_id && entry.approval.cap == info.cap && entry.approval.root == info.root) { entry.approval.id.clone() } else {
            let id = format!("ap_{}", hex(&rand::random::<[u8; 8]>()));
            debug_assert!(!pending.contains_key(&id));
            pending.insert(id.clone(), Pending { approval: Approval { id: id.clone(), peer_name: info.peer_name.clone(), node_id: info.node_id.clone(), method: info.method.clone(), cap: info.cap.clone(), summary: info.summary.chars().take(MAX_APPROVAL_SUMMARY).collect(), root: info.root.clone(), created_at: now, expires_at: now + APPROVAL_TTL_MS }, link: link.clone(), waiters: vec![] });
            id
        };
        let entry = pending.get_mut(&id).expect("waiter created its own card");
        let (sender, receiver) = broadcast::channel(1);
        entry.waiters.push((link.clone(), sender));
        Some(receiver)
    }
    /// Wait for a decision, an already-held grant, or an over-cap refusal.
    pub async fn ask(&self, link: &LinkGrants, info: ApprovalAsk, now: i64) -> Outcome {
        if link.held(&info.cap, info.root.as_deref()) { return Outcome::Allow }
        let Some(mut receiver) = self.watch(link, &info, now) else { return Outcome::Expired };
        receiver.recv().await.unwrap_or(Outcome::Expired)
    }
    pub fn decide(&self, id: &str, decision: Decision, now: i64) -> Verdict {
        self.prune(now);
        let mut pending = self.pending.lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = pending.get_mut(id) else { return Verdict::NotFound };
        let outcome = if decision == Decision::Deny { Outcome::Deny } else { Outcome::Allow };
        for waiter in entry.waiters.drain(..).map(|(_, waiter)| waiter ) { let _ = waiter.send(outcome); }
        if decision == Decision::AllowForLink { entry.link.grant(&entry.approval.cap, entry.approval.root.as_deref()); }
        pending.remove(id);
        Verdict::Ok
    }
    /// A closed link drops its grants and expires the calls it was waiting for.
    pub fn drop_link(&self, link: &LinkGrants) {
        link.close();
        self.pending.lock().unwrap_or_else(|error| error.into_inner()).retain(|_, entry| {
            for (_, waiter) in entry.waiters.iter().filter(|(owner, _)| owner.same_link(link)) { let _ = waiter.send(Outcome::Expired); }
            entry.waiters.retain(|(owner, _)| !owner.same_link(link));
            !entry.waiters.is_empty()
        });
    }
    fn prune(&self, now: i64) {
        self.pending.lock().unwrap_or_else(|error| error.into_inner()).retain(|_, entry| entry.approval.expires_at > now);
    }
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::node_id_of;
    fn info(node: usize) -> ApprovalAsk {
        let mut bytes = [0; 32]; bytes[0] = node as u8;
        ApprovalAsk { node_id: node_id_of(&bytes), peer_name: "leader".into(), method: "fs.write".into(), cap: "fs.write".into(), root: Some("/work".into()), summary: "fs.write /work".into() }
    }
    #[tokio::test]
    async fn all_duplicates_receive_the_decision_and_only_the_link_scope_is_granted() {
        let queue = ApprovalQueue::new(); let link = queue.open_link(); let other = queue.open_link();
        let mut first = queue.watch(&link, &info(3), 1).expect("pending first");
        let mut second = queue.watch(&other, &info(3), 1).expect("duplicate joins the first card");
        let id = queue.list(1)[0].id.clone();
        queue.decide(&id, Decision::AllowForLink, 1);
        assert_eq!(first.recv().await, Ok(Outcome::Allow));
        assert_eq!(second.recv().await, Ok(Outcome::Allow));
        assert!(!other.held("fs.write", Some("/work")), "an allow-for-link grant belongs to the raising link only");
        queue.drop_link(&link);
        assert!(!link.held("fs.write", Some("/work")));
    }
    #[test]
    fn the_queue_caps_waiters_and_expires_them() {
        let queue = ApprovalQueue::new(); let link = queue.open_link();
        for index in 0..MAX_PENDING {
            let info = ApprovalAsk { node_id: node_id_of(&[3; 32]), peer_name: "leader".into(), method: "fs.write".into(), cap: format!("cap.{index}"), summary: "path".into(), root: Some("/work".into()) };
            queue.pending.lock().unwrap().insert(index.to_string(), Pending { approval: Approval { id: index.to_string(), peer_name: info.peer_name, node_id: info.node_id, method: info.method, cap: info.cap, summary: info.summary, root: info.root, created_at: 1, expires_at: 2 }, link: link.clone(), waiters: vec![] });
        }
        assert_eq!(queue.list(1).len(), MAX_PENDING);
        assert!(queue.list(2).is_empty());
        assert_eq!(queue.decide("not-there", Decision::AllowOnce, 1), Verdict::NotFound);
        assert!(link.state.lock().unwrap().is_some());
    }
    #[tokio::test]
    async fn a_dropped_link_expires_only_its_waiters() {
        let queue = ApprovalQueue::new(); let raised = queue.open_link(); let other = queue.open_link();
        let mut first = queue.watch(&raised, &info(3), 1).expect("raised link subscribes");
        let mut second = queue.watch(&other, &info(3), 1).expect("other link subscribes");
        queue.drop_link(&raised);
        assert_eq!(first.recv().await, Ok(Outcome::Expired));
        assert!(tokio::time::timeout(std::time::Duration::from_millis(10),second.recv()).await.is_err(), "another link remains waiting");
        let id = queue.list(1)[0].id.clone();
        queue.decide(&id, Decision::AllowOnce, 1);
        assert_eq!(second.recv().await, Ok(Outcome::Allow));
    }
}
