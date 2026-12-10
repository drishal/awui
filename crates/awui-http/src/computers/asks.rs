//! The target owner's bounded ask-first cards. Asks never contain prompt text or file contents.
//! A decision answers the waiting link once; an injected clock expires it after five minutes.
use std::{collections::BTreeMap, sync::{Arc, Mutex}};
use serde::Serialize;
use awui_link::grants::Grant;
use awui_link::protocol::{Capability, ErrorCode, LinkError};
use crate::app::AppState;

pub const ASK_TTL_MS: i64 = 5 * 60 * 1000;
pub const MAX_PENDING: usize = 32;
pub const MAX_PER_COMPUTER: usize = 4;
type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub id: String,
    pub computer: String,
    pub capability: Capability,
    pub method: String,
    pub summary: String,
    pub created_at: i64,
    pub expires_at: i64,
}
#[derive(Clone,Copy,Debug,PartialEq)]
enum Answer{Allowed,Denied,Expired}
struct Pending { card: Ask, answer: tokio::sync::watch::Sender<Option<Answer>> }
struct Inner { pending: BTreeMap<String, Pending>, next: u64, clock: Clock }
/// The one target-side queue shared by all links to this application.
#[derive(Clone)]
pub struct AskQueue { inner: Arc<Mutex<Inner>> }
impl Default for AskQueue { fn default() -> Self { Self::new() } }
impl AskQueue {
    pub fn new() -> Self { Self::with_clock(Arc::new(crate::security::now_ms)) }
    pub fn with_clock(clock: Clock) -> Self { Self { inner: Arc::new(Mutex::new(Inner { pending: BTreeMap::new(), next: 0, clock })) } }
    fn now(inner: &Inner) -> i64 { (inner.clock)() }
    fn prune(inner: &mut Inner) {
        let now = Self::now(inner);
        inner.pending.retain(|_, pending| {
            if pending.card.expires_at > now { return true; }
            let _ = pending.answer.send(Some(Answer::Expired));
            false
        });
    }
    pub fn cards(&self) -> Vec<Ask> {
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        Self::prune(&mut inner);
        inner.pending.values().map(|pending| pending.card.clone()).collect()
    }
    pub fn decide(&self, id: &str, allowed: bool) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        Self::prune(&mut inner);
        let Some(pending) = inner.pending.remove(id) else { return false; };
        let _ = pending.answer.send(Some(if allowed {Answer::Allowed}else{Answer::Denied}));
        true
    }
    /// Wait for the local target owner, never for the linked caller.
    pub async fn ask(&self, caller: &str, capability: Capability, method: &str, summary: &str) -> Result<(), LinkError> {
        let mut answer = {
            let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            Self::prune(&mut inner);
            if inner.pending.len() >= MAX_PENDING || inner.pending.values().filter(|pending| pending.card.computer == caller).count() >= MAX_PER_COMPUTER {
                return Err(LinkError::new(ErrorCode::Limit, "This computer has too many pending approvals"));
            }
            if let Some(pending) = inner.pending.values().find(|pending| pending.card.computer == caller && pending.card.method == method && pending.card.capability == capability && pending.card.summary == summary) {
                pending.answer.subscribe()
            } else {
                inner.next += 1;
                let id = format!("ask-{}", inner.next);
                let now = Self::now(&inner);
                let card = Ask { id: id.clone(), computer: caller.into(), capability, method: method.into(), summary: summary.chars().take(300).collect(), created_at: now, expires_at: now + ASK_TTL_MS };
                let (answer, receiver) = tokio::sync::watch::channel(None);
                inner.pending.insert(id, Pending { card, answer });
                receiver
            }
        };
        // A periodic expiry is deliberate: a card fails closed even if nobody lists it again.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(ASK_TTL_MS as u64 + 100);
        loop {
            match *answer.borrow_and_update() {
                Some(Answer::Allowed)=>return Ok(()),
                Some(Answer::Denied)=>return Err(LinkError::new(ErrorCode::Forbidden,"The target owner did not approve this request")),
                Some(Answer::Expired)=>return Err(LinkError::new(ErrorCode::Timeout,"The approval expired after five minutes")),
                None=>{},
            }
            if tokio::time::timeout_at(deadline, answer.changed()).await.is_err() { self.prune_now(); return Err(LinkError::new(ErrorCode::Timeout, "The approval expired after five minutes")); }
        }
    }
    fn prune_now(&self) { let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner()); Self::prune(&mut inner); }
}

/// The cap gate used by filesystem, terminal, and handoff packages, with one shared queue.
pub(crate) async fn require_path(state: &AppState, grant: &Grant, caller: Option<&str>, capability: Capability, method: &str, path: &std::path::Path) -> Result<std::path::PathBuf, LinkError> {
    use awui_link::grants::Decision;
    match grant.check(capability, Some(path), &state.config().workspace_roots) {
        Decision::Allow => grant.resolve_path(path, &state.config().workspace_roots).map_err(|error| LinkError::new(ErrorCode::Forbidden, error.to_string())),
        Decision::Deny(error) => Err(LinkError::new(ErrorCode::Forbidden, error.to_string())),
        Decision::Ask { path, .. } => {
            state.computers().ok_or_else(|| LinkError::new(ErrorCode::Forbidden, "There is no target owner available for this approval"))?
                .asks.ask(caller.unwrap_or("unknown"), capability, method, &path.display().to_string()).await?;
            Ok(path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn an_unanswered_ask_expires_and_a_decision_is_first_answer_wins() {

        tokio::time::pause();
        let now = Arc::new(std::sync::atomic::AtomicI64::new(100));
        let clock = now.clone();
        let queue = AskQueue::with_clock(Arc::new(move || clock.load(std::sync::atomic::Ordering::SeqCst)));
        let wait = tokio::spawn({ let queue = queue.clone(); async move { queue.ask("computer-a", Capability::FsWrite, "fs.write", "/work/file").await } });
        tokio::task::yield_now().await;
        let cards = queue.cards();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].expires_at - cards[0].created_at, ASK_TTL_MS);
        assert_eq!(cards[0].summary, "/work/file");
        assert!(queue.decide(&cards[0].id, true));
        assert!(wait.await.unwrap().is_ok());
        assert!(!queue.decide(&cards[0].id, false));
        let wait = tokio::spawn({ let queue = queue.clone(); async move { queue.ask("computer-a", Capability::TermOpen, "term.open", "/work").await } });
        tokio::task::yield_now().await;
        now.store(100 + ASK_TTL_MS, std::sync::atomic::Ordering::SeqCst);
        assert!(queue.cards().is_empty());
        let before=tokio::time::Instant::now();
        tokio::time::advance(std::time::Duration::from_millis(ASK_TTL_MS as u64 + 101)).await;
        tokio::task::yield_now().await;
        assert_eq!(tokio::time::Instant::now().saturating_duration_since(before),std::time::Duration::from_millis(ASK_TTL_MS as u64 + 101));
        tokio::time::resume();
        assert_eq!(wait.await.unwrap().unwrap_err().code, ErrorCode::Timeout);
        assert!(queue.cards().is_empty());
    }

    #[tokio::test]
    async fn a_linked_computer_cannot_flood_the_owner_cards() {
        let queue = AskQueue::new();
        for index in 0..MAX_PER_COMPUTER { drop(tokio::spawn({ let queue = queue.clone(); async move { queue.ask("a", Capability::FsWrite, "fs.write", &format!("/{index}")).await } })); }
        tokio::task::yield_now().await;
        assert_eq!(queue.ask("a", Capability::FsWrite, "fs.write", "/limit").await.unwrap_err().code, ErrorCode::Limit);
    }
}