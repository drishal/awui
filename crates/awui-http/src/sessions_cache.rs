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
        // Join a build already running for this key, or start one.
        let (sender, waiting) = {
            let mut in_flight = self.inner.in_flight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(sender) = in_flight.get(key) {
                (sender.clone(), Some(sender.subscribe()))
            } else {
                let (sender, _) = watch::channel(None);
                in_flight.insert(key.to_string(), sender.clone());
                (sender, None)
            }
        };
        if let Some(mut waiting) = waiting {
            if waiting.wait_for(|value| value.is_some()).await.is_ok()
                && let Some(value) = waiting.borrow().clone()
            {
                return value;
            }
        }
        let generation = self.inner.generation.load(Ordering::SeqCst);
        let value = Arc::new(build().await);
        {
            let mut in_flight = self.inner.in_flight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if in_flight.get(key).is_some_and(|current| current.same_channel(&sender)) {
                in_flight.remove(key);
            }
        }
        let _ = sender.send(Some(value.clone()));
        if generation == self.inner.generation.load(Ordering::SeqCst)
            && let Ok(mut entries) = self.inner.entries.lock()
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
}
