//! A two-second reuse of the sidebar's `/api/sessions` answer, with single-flight and
//! invalidation. It mirrors the reference's `sessionsCache` (src/server/app.ts): concurrent
//! reads of the same query share one walk of every harness store, and any change a sidebar
//! draws (a chat's status, title, session or disposal; a mark or order write; an icon pick;
//! a handover) clears the cache so the next GET sees it.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::watch;

/// How long an unchanged listing is reused.
const TTL: Duration = Duration::from_secs(2);
/// While herdr is wired its panes go stale within a second; hold the list no longer.
const HERDR_TTL: Duration = Duration::from_secs(1);
/// The most distinct queries kept; the oldest drops first.
const MAX_ENTRIES: usize = 64;

struct Cached {
    at: Instant,
    value: Arc<Value>,
}

#[derive(Clone)]
pub struct SessionsCache {
    inner: Arc<Inner>,
}

struct Inner {
    entries: Mutex<Vec<(String, Cached)>>,
    in_flight: Mutex<HashMap<String, watch::Sender<Option<Arc<Value>>>>>,
    generation: AtomicU64,
}

/// One running build. Dropping it, finished or with its request, takes it out of the map, so nobody waits on it.
struct Building {
    inner: Arc<Inner>,
    key: String,
    sender: watch::Sender<Option<Arc<Value>>>,
}

impl Drop for Building {
    fn drop(&mut self) {
        let mut in_flight = self.inner.in_flight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if in_flight.get(&self.key).is_some_and(|current| current.same_channel(&self.sender)) {
            in_flight.remove(&self.key);
        }
    }
}

impl Default for SessionsCache {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionsCache {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                entries: Mutex::new(Vec::new()),
                in_flight: Mutex::new(HashMap::new()),
                generation: AtomicU64::new(0),
            }),
        }
    }

    /// Drop every cached answer and let a build in progress finish without storing it. A
    /// request after the change starts its own build instead of joining one that began before it.
    pub fn invalidate(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut entries) = self.inner.entries.lock() {
            entries.clear();
        }
        let mut in_flight = self.inner.in_flight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        in_flight.clear();
    }

    /// The cached answer for `key`, or the one shared build. A mutation during the build
    /// makes its answer go to the callers that joined it but not into the cache.
    pub async fn get_or_build<F, Fut>(&self, key: &str, herdr: bool, build: F) -> Arc<Value>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Value>,
    {
        let ttl = if herdr { HERDR_TTL } else { TTL };
        if let Ok(mut entries) = self.inner.entries.lock()
            && let Some(at) = entries.iter().position(|(name, _)| name == key)
        {
            let (name, cached) = entries.remove(at);
            if cached.at.elapsed() < ttl {
                let value = cached.value;
                entries.push((name, Cached { at: cached.at, value: value.clone() }));
                return value;
            }
        }
        // Join a build already running for this key, or start one. A reader whose build was dropped with its
        // request (the page reloaded) sees the channel close, and the next one through builds.
        let mut build = Some(build);
        let (building, value, generation) = loop {
            let joined = {
                let mut in_flight = self.inner.in_flight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                match in_flight.get(key) {
                    Some(sender) => Err(sender.subscribe()),
                    None => {
                        let (sender, _) = watch::channel(None);
                        in_flight.insert(key.to_string(), sender.clone());
                        Ok(Building { inner: self.inner.clone(), key: key.to_string(), sender })
                    }
                }
            };
            match joined {
                Err(mut waiting) => {
                    if let Ok(value) = waiting.wait_for(Option::is_some).await
                        && let Some(value) = value.clone()
                    {
                        return value;
                    }
                }
                Ok(building) => {
                    let generation = self.inner.generation.load(Ordering::SeqCst);
                    let build = build.take().expect("a request builds once and then returns");
                    break (building, Arc::new(build().await), generation);
                }
            }
        };
        let _ = building.sender.send(Some(value.clone()));
        // Checked under the lock `invalidate` clears under, so a change cannot land between the check and the push.
        if let Ok(mut entries) = self.inner.entries.lock()
            && generation == self.inner.generation.load(Ordering::SeqCst)
        {
            entries.retain(|(name, _)| name != key);
            entries.push((key.to_string(), Cached { at: Instant::now(), value: value.clone() }));
            while entries.len() > MAX_ENTRIES {
                entries.remove(0);
            }
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;

    #[tokio::test]
    async fn concurrent_reads_share_one_build_and_a_change_forces_the_next_one() {
        let cache = SessionsCache::new();
        let builds = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let cache = cache.clone();
            let builds = builds.clone();
            tasks.push(tokio::spawn(async move {
                cache.get_or_build("path", false, || async { builds.fetch_add(1, Ordering::SeqCst); tokio::task::yield_now().await; json!({"ok": true}) }).await
            }));
        }
        tokio::task::yield_now().await;
        for task in tasks {
            assert_eq!(task.await.unwrap()["ok"], true);
        }
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        let again = cache.get_or_build("path", false, || async { builds.fetch_add(1, Ordering::SeqCst); json!({"ok": false}) }).await;
        assert_eq!(again["ok"], true);
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        cache.invalidate();
        let fresh = cache.get_or_build("path", false, || async { builds.fetch_add(1, Ordering::SeqCst); json!({"ok": "new"}) }).await;
        assert_eq!(fresh["ok"], "new");
        assert_eq!(builds.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_reader_who_leaves_mid_build_strands_nobody() {
        let cache = SessionsCache::new();
        let leaver = { let cache = cache.clone(); tokio::spawn(async move { cache.get_or_build("path", false, std::future::pending::<Value>).await }) };
        tokio::task::yield_now().await;
        let waiter = { let cache = cache.clone(); tokio::spawn(async move { cache.get_or_build("path", false, || async { json!("built") }).await }) };
        tokio::task::yield_now().await;
        leaver.abort();
        let value = tokio::time::timeout(Duration::from_secs(5), waiter).await.expect("the waiter builds its own").unwrap();
        assert_eq!(*value, json!("built"));
    }
}
