//! A two-second reuse of the sidebar's `/api/sessions` answer, with single-flight and
//! invalidation. It mirrors the reference's `sessionsCache` (src/server/app.ts): concurrent
//! reads of the same query share one walk of every harness store, and any change a sidebar
//! draws (a chat's status, title, session or disposal; a mark or order write; an icon pick;
//! a handover) clears the cache so the next GET sees it. The same lifetime also holds the raw
//! recent-session listings that search, browse and usage read: those still apply hidden rules,
//! marks and workspace resolution fresh on every request, so only the expensive store walk is
//! shared.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use awui_harness::types::SessionRow;
use serde_json::Value;
use tokio::sync::watch;

/// How long an unchanged listing is reused.
const TTL: Duration = Duration::from_secs(2);
/// While herdr is wired its panes go stale within a second; hold the list no longer.
const HERDR_TTL: Duration = Duration::from_secs(1);
/// The most distinct queries kept; the oldest drops first.
const MAX_ENTRIES: usize = 64;
/// The most raw harness listings kept: one per live adapter, limit and set of roots.
const MAX_LISTINGS: usize = 32;

struct Cached<T> {
    at: Instant,
    value: Arc<T>,
}

struct Shared<T> {
    entries: Mutex<Vec<(String, Cached<T>)>>,
    in_flight: Mutex<HashMap<String, watch::Sender<Option<Arc<T>>>>>,
    generation: AtomicU64,
    max_entries: usize,
}

/// One reusable map: a short TTL per key, single-flight builds, and one invalidation clear.
#[derive(Clone)]
struct FlightCache<T> {
    inner: Arc<Shared<T>>,
}

impl<T> FlightCache<T> {
    fn new(max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Shared {
                entries: Mutex::new(Vec::new()),
                in_flight: Mutex::new(HashMap::new()),
                generation: AtomicU64::new(0),
                max_entries,
            }),
        }
    }

    /// Drop every cached answer and let a build in progress finish without storing it. A
    /// request after the change starts its own build instead of joining one that began before it.
    fn invalidate(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut entries) = self.inner.entries.lock() {
            entries.clear();
        }
        let mut in_flight = self.inner.in_flight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        in_flight.clear();
    }
}

/// One running build. Dropping it, finished or with its request, takes it out of the map, so nobody waits on it.
struct Building<T> {
    inner: Arc<Shared<T>>,
    key: String,
    sender: watch::Sender<Option<Arc<T>>>,
}

impl<T> Drop for Building<T> {
    fn drop(&mut self) {
        let mut in_flight = self.inner.in_flight.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if in_flight.get(&self.key).is_some_and(|current| current.same_channel(&self.sender)) {
            in_flight.remove(&self.key);
        }
    }
}

impl<T: Send + Sync + 'static> FlightCache<T> {
    /// The cached answer for `key`, or the one shared build. A mutation during the build
    /// makes its answer go to the callers that joined it but not into the cache.
    async fn get_or_build<F, Fut>(&self, key: &str, ttl: Duration, build: F) -> Arc<T>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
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
            while entries.len() > self.inner.max_entries {
                entries.remove(0);
            }
        }
        value
    }
}

#[derive(Clone)]
pub struct SessionsCache {
    values: FlightCache<Value>,
    listings: FlightCache<Vec<SessionRow>>,
}

impl Default for SessionsCache {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionsCache {
    pub fn new() -> Self {
        Self {
            values: FlightCache::new(MAX_ENTRIES),
            listings: FlightCache::new(MAX_LISTINGS),
        }
    }

    /// Drop every cached answer and raw listing, and let a build in progress finish without
    /// storing it. A request after the change starts its own build instead of joining one
    /// that began before it.
    pub fn invalidate(&self) {
        self.values.invalidate();
        self.listings.invalidate();
    }

    /// The cached answer for `key`, or the one shared build. A mutation during the build
    /// makes its answer go to the callers that joined it but not into the cache.
    pub async fn get_or_build<F, Fut>(&self, key: &str, herdr: bool, build: F) -> Arc<Value>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Value>,
    {
        let ttl = if herdr { HERDR_TTL } else { TTL };
        self.values.get_or_build(key, ttl, build).await
    }

    /// One harness's `recent_sessions` answer, shared for the two-second window. The caller
    /// still applies hidden rules, marks, live chats and workspace resolution on every use.
    pub async fn listing_or_build<F, Fut>(&self, key: &str, build: F) -> Arc<Vec<SessionRow>>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Vec<SessionRow>>,
    {
        self.listings.get_or_build(key, TTL, build).await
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

    fn listed(native_id: &str) -> Vec<SessionRow> {
        vec![SessionRow { native_id: native_id.to_string(), title: "Saved".into(), cwd: Some("/w".into()), updated_at: Some(1) }]
    }

    #[tokio::test]
    async fn listings_are_shared_bounded_and_invalidated_with_the_sidebar_answer() {
        let cache = SessionsCache::new();
        let builds = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let cache = cache.clone();
            let builds = builds.clone();
            tasks.push(tokio::spawn(async move {
                cache.listing_or_build("slow:200", || async move { builds.fetch_add(1, Ordering::SeqCst); tokio::task::yield_now().await; listed("s1") }).await
            }));
        }
        tokio::task::yield_now().await;
        for task in tasks {
            assert_eq!(task.await.unwrap()[0].native_id, "s1");
        }
        assert_eq!(builds.load(Ordering::SeqCst), 1, "concurrent readers share one harness walk");
        let again_builds = builds.clone();
        let again = cache.listing_or_build("slow:200", move || async move { again_builds.fetch_add(1, Ordering::SeqCst); listed("other") }).await;
        assert_eq!(again[0].native_id, "s1");
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        cache.invalidate();
        let fresh_builds = builds.clone();
        let fresh = cache.listing_or_build("slow:200", move || async move { fresh_builds.fetch_add(1, Ordering::SeqCst); listed("s2") }).await;
        assert_eq!(fresh[0].native_id, "s2");
        assert_eq!(builds.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn many_listings_stay_within_the_entry_bound() {
        let cache = FlightCache::<usize>::new(2);
        for key in 0..4 {
            let value = cache.get_or_build(&key.to_string(), Duration::from_secs(60), || async move { key }).await;
            assert_eq!(*value, key);
        }
        // Keys 2 and 3 remain cached; keys 0 and 1 fell out and build again.
        let builds = Arc::new(AtomicUsize::new(0));
        for key in [2usize, 3] {
            let builds = builds.clone();
            let value = cache.get_or_build(&key.to_string(), Duration::from_secs(60), move || async move { builds.fetch_add(1, Ordering::SeqCst); key }).await;
            assert_eq!(*value, key);
        }
        assert_eq!(builds.load(Ordering::SeqCst), 0, "keys 2 and 3 stayed cached");
        for key in [0usize, 1] {
            let builds = builds.clone();
            let value = cache.get_or_build(&key.to_string(), Duration::from_secs(60), move || async move { builds.fetch_add(1, Ordering::SeqCst); key }).await;
            assert_eq!(*value, key);
        }
        assert_eq!(builds.load(Ordering::SeqCst), 2, "keys 0 and 1 had fallen out");
    }
}
