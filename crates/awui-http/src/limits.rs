//! Persisted run-reported subscription limits (`src/server/limits.ts`). A report
//! the harness made during a run survives a restart; quota reads refresh at most
//! once per minute behind ordinary reads, or in front of an explicit refresh.
// The adapters' native readers are the only quota source. Nothing is invented
// from token use, and no account metadata is sent back to a browser.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::Mutex as AsyncMutex;

const POLL_MS: i64 = 60_000;
const MAX_ACCOUNTS: usize = 200;

type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The server's cached answer. It is a snapshot: a reader never observes a
/// half-updated poll while another poll runs.
#[derive(Debug, Clone, Default)]
struct Current { at: Option<i64>, accounts: Vec<Value>, errors: Vec<String> }
/// The same answer in the wire's account form.
#[derive(Debug, Clone, Default)]
pub struct LimitsView { pub accounts: Vec<Value>, pub errors: Vec<String> }

pub struct Limits {
    reported: Arc<Mutex<BTreeMap<String, Value>>>,
    current: Arc<Mutex<Current>>,
    file: Option<PathBuf>,
    clock: Clock,
    /// One gate covers stale→refresh transitions and concurrent polls. It is
    /// never held while acquiring either short-lived state lock.
    poll: Arc<AsyncMutex<()>>,
}

impl Limits {
    pub fn open(state_dir: &Path) -> Self { Self::with_clock(Some(state_dir.join("limits.json")), Arc::new(now_ms)) }
    pub fn in_memory() -> Self { Self::with_clock(None, Arc::new(now_ms)) }
    pub fn with_clock(file: Option<PathBuf>, clock: Clock) -> Self {
        let accounts = file.as_ref().and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|text| serde_json::from_str::<Vec<Value>>(&text).ok()).unwrap_or_default();
        let mut reported = BTreeMap::new();
        for account in accounts.into_iter().filter(valid_account).take(MAX_ACCOUNTS) {
            let id = account.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            reported.insert(id, account);
        }
        Self { reported: Arc::new(Mutex::new(reported)), current: Arc::new(Mutex::new(Current::default())), file, clock, poll: Arc::new(AsyncMutex::new(())) }
    }

    /// A harness heard its limits during a run; save it even when no route asks.
    pub fn report(&self, account: &Value) {
        if !valid_account(account) { return; }
        let stored = {
            let Ok(mut reported) = self.reported.lock() else { return };
            let id = account.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            if reported.len() >= MAX_ACCOUNTS && !reported.contains_key(&id) {
                if let Some(oldest) = reported.iter().min_by_key(|(_, other)| epoch(other)).map(|(id, _)| id.clone()) {
                    reported.remove(&oldest);
                }
            }
            reported.insert(id, account.clone());
            Value::Array(reported.values().cloned().collect())
        };
        let Some(file) = &self.file else { return };
        // Native adapters call report synchronously; a tiny atomic write cannot
        // be a reason the response panics or loses its account result.
        if let Err(error) = write_json_now(file, &stored) { eprintln!("awui: could not save limits: {error}"); }
    }

    /// First and forced reads await the shared poll. Stale reads answer immediately
    /// and schedule it in the background instead of waiting for the native probe.
    pub async fn get_rest(self: &Arc<Self>, adapters: Arc<[Arc<dyn awui_harness::types::Adapter>]>) -> LimitsView { self.get_refresh(adapters, false).await }
    pub async fn get_refresh(self: &Arc<Self>, adapters: Arc<[Arc<dyn awui_harness::types::Adapter>]>, refresh: bool) -> LimitsView {
        let at = { self.current.lock().ok().and_then(|held| held.at) };
        let stale = at.is_none_or(|at| (self.clock)() - at > POLL_MS);
        if !refresh && !stale { return self.view(); }

        if let Ok(guard) = self.poll.clone().try_lock_owned() {
            if stale && at.is_some() && !refresh {
                let service = Arc::downgrade(self);
                // The app's Arc owns this service. The background weak reference
                // cannot retain it after shutdown, so no task can recreate it.
                tokio::spawn(async move {
                    let _guard = guard;
                    if let Some(service) = service.upgrade() { service.poll_native(&adapters).await; }
                });
                return self.view();
            }
            self.poll_native(&adapters).await;
            drop(guard);
            return self.view();
        }
        // Another reader (the startup warm or a forced refresh) owns the poll. A
        // stale ordinary read answers now; a first read or explicit refresh waits
        // for that same poll instead of starting a second one.
        if stale && at.is_some() && !refresh { return self.view(); }
        let _guard = self.poll.clone().lock_owned().await;
        self.view()
    }
    async fn poll_native(&self, adapters: &[Arc<dyn awui_harness::types::Adapter>]) -> LimitsView {
        let polled = read_adapters(adapters).await;
        if let Ok(mut held) = self.current.lock() { *held = Current { at: Some((self.clock)()), accounts: polled.accounts, errors: polled.errors }; }
        self.view()
    }
    /// Start the first poll off the startup path, as the reference's fire-and-forget
    /// warm does. A first ordinary read shares this poll; nothing waits on startup.
    pub fn warm(self: &Arc<Self>, adapters: Arc<[Arc<dyn awui_harness::types::Adapter>]>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        let service = Arc::downgrade(self);
        handle.spawn(async move {
            let Some(service) = service.upgrade() else { return };
            let Ok(_guard) = service.poll.clone().try_lock_owned() else { return };
            service.poll_native(&adapters).await;
        });
    }
    pub fn view(&self) -> LimitsView {
        let held = self.current.lock().ok();
        let (polled, errors) = held.as_ref().map(|held| (held.accounts.clone(), held.errors.clone())).unwrap_or_default();
        let mut by_id = BTreeMap::new();
        for account in polled.into_iter().filter(valid_account) {
            if let Some(id) = account.get("id").and_then(Value::as_str) { by_id.insert(id.to_string(), account); }
        }
        if let Ok(reported) = self.reported.lock() {
            for (id, other) in reported.iter() {
                let replace = by_id.get(id).is_none_or(|held| epoch(other) >= epoch(held));
                if replace { by_id.insert(id.clone(), other.clone()); }
            }
        }
        LimitsView { accounts: by_id.into_values().collect(), errors }
    }
}

fn epoch(value: &Value) -> i64 {
    value.get("at").and_then(Value::as_i64).unwrap_or_else(|| value.get("at").and_then(Value::as_f64).unwrap_or(0.0) as i64)
}
fn valid_account(account: &Value) -> bool {
    account.as_object().is_some() && account.get("id").and_then(Value::as_str).is_some_and(|id| !id.is_empty())
        && account.get("source").and_then(Value::as_str).is_some_and(|source| !source.is_empty())
        && account.get("windows").and_then(Value::as_array).is_some()
}

/// The existing trait returns one account, while the reference returns arrays.
/// Accept both real adapter forms rather than changing the harness trait here.
fn account_rows(raw: Value, harness: &str, display: &str) -> Vec<Value> {
    let candidates = match raw {
        Value::Array(values) => values,
        value => value.get("accounts").and_then(Value::as_array).cloned().unwrap_or_else(|| vec![value]),
    };
    candidates.into_iter().filter_map(|mut account| {
        if account.get("id").and_then(Value::as_str).is_none() { account["id"] = Value::String(harness.to_string()); }
        if account.get("source").and_then(Value::as_str).is_none() { account["source"] = Value::String(display.to_string()); }
        if account.get("provider").and_then(Value::as_str).is_none() { account["provider"] = Value::String(harness.to_string()); }
        if account.get("windows").and_then(Value::as_array).is_none() { account["windows"] = Value::Array(Vec::new()); }
        if account.get("at").is_none() { account["at"] = Value::from(0); }
        if account.get("limited").is_none() { account["limited"] = Value::Bool(false); }
        valid_account(&account).then_some(account)
    }).collect()
}

async fn read_adapters(adapters: &[Arc<dyn awui_harness::types::Adapter>]) -> LimitsView {
    let readers = adapters.iter().map(|adapter| {
        let name = adapter.display_name().to_string();
        let adapter = adapter.clone();
        (name, tokio::task::spawn_blocking(move || {
            let status = adapter.status();
            if !status.available { return Ok(None); }
            Ok::<_, String>(Some(adapter.usage_limits().map(|value| {
                account_rows(value, adapter.id(), adapter.display_name())
            }).unwrap_or_default()))
        }))
    }).collect::<Vec<_>>();
    let mut response = LimitsView::default();
    for (name, task) in readers {
        match task.await {
            Ok(Ok(Some(accounts))) => response.accounts.extend(accounts),
            Ok(Ok(None)) => {}
            Ok(Err(error)) => response.errors.push(error),
            Err(error) => response.errors.push(format!("{}: {}", name, error.to_string().lines().next().unwrap_or("read failed"))),
        }
    }
    response
}

/// Small subscription-scoped state files may be written synchronously, unlike
/// larger state updates. Private at creation, temp file then rename as usual.
fn write_json_now(file: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(parent) = file.parent() { std::fs::create_dir_all(parent)?; }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        out.write_all(&serde_json::to_vec(value).map_err(std::io::Error::other)?)?;
        out.flush()?;
    }
    #[cfg(not(unix))]
    std::fs::write(&tmp, serde_json::to_vec(value).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, file)
}
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|span| span.as_millis() as i64).unwrap_or(0) }

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Probe { calls: Arc<(Mutex<(usize, bool)>, std::sync::Condvar)> }
    impl Drop for Probe { fn drop(&mut self) { self.release(); } }
    impl Probe {
        fn new() -> Self { Self { calls: Arc::new((Mutex::new((0, false)), std::sync::Condvar::new())) } }
        fn calls(&self) -> usize { self.calls.0.lock().unwrap().0 }
        fn release(&self) { self.calls.0.lock().unwrap().1 = true; self.calls.1.notify_all(); }
        async fn reached(&self, expected: usize) {
            let probe = Arc::clone(&self.calls);
            tokio::task::spawn_blocking(move || {
                let (lock, wake) = &*probe;
                let mut held = lock.lock().unwrap();
                // One long wait: on a busy machine the probe's thread can take far longer than a few milliseconds to start.
                held = wake.wait_timeout_while(held, std::time::Duration::from_secs(10), |state| state.0 < expected).unwrap().0;
                assert!(held.0 >= expected, "probe did not start");
            }).await.unwrap();
        }
    }
    impl awui_harness::types::Adapter for Probe {
        fn id(&self) -> &str { "probe" }
        fn display_name(&self) -> &str { "Probe" }
        fn capabilities(&self) -> awui_harness::types::Capabilities { Default::default() }
        fn usage_limits(&self) -> Option<Value> {
            let (lock, wake) = &*self.calls;
            let mut held = lock.lock().unwrap();
            held.0 += 1; let call = held.0; wake.notify_all();
            while call == 2 && !held.1 { held = wake.wait_timeout(held, std::time::Duration::from_millis(100)).unwrap().0; }
            Some(serde_json::json!({"id":"probe", "source":"Probe", "at":call, "windows":[]}))
        }
        fn open(&self, _: Option<&str>, _: &std::path::Path, _: awui_harness::types::OpenChat) -> (Box<dyn awui_harness::types::LiveChat>, tokio::sync::mpsc::UnboundedReceiver<awui_harness::types::HarnessEvent>) { unreachable!() }
    }
    fn account(at: i64, provider: &str) -> Value {
        serde_json::json!({"id":"claude", "source":"Claude Code", "provider":provider, "at":at, "windows":[], "limited":false})
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_live_report_deduplicates_a_poll_and_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("awui-limits-{}", rand::random::<u64>()));
        let store = Limits::with_clock(Some(dir.join("limits.json")), Arc::new(|| 100));
        let newer = account(2000, "native");
        let current = store.current.clone();
        *current.lock().unwrap() = Current { at: Some(100), accounts: vec![account(1000, "poll")], errors: vec![] };
        store.report(&account(3000, "live"));
        assert_eq!(store.view().accounts, vec![account(3000, "live")]);
        let reopened = Limits::with_clock(Some(dir.join("limits.json")), Arc::new(|| 100));
        assert_eq!(reopened.view().accounts, vec![account(3000, "live")]);
        let _ = newer;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stale_reads_schedule_one_background_probe_without_waiting() {
        let at = Arc::new(std::sync::atomic::AtomicI64::new(0));
        let clock = { let at = at.clone(); Arc::new(move || at.load(std::sync::atomic::Ordering::Relaxed)) as Clock };
        let store = Arc::new(Limits::with_clock(None, clock));
        let probe = Probe::new();
        let adapter = Arc::new(probe.clone()) as Arc<dyn awui_harness::types::Adapter>;
        let adapters: Arc<[Arc<dyn awui_harness::types::Adapter>]> = vec![adapter].into();
        assert_eq!(store.get_refresh(adapters.clone(), false).await.accounts[0]["at"], 1);
        at.store(61_000, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(store.get_rest(adapters.clone()).await.accounts[0]["at"], 1);
        probe.reached(2).await;
        assert_eq!(store.get_rest(adapters.clone()).await.accounts[0]["at"], 1);
        assert_eq!(probe.calls(), 2);
        probe.release();
        let held = store.poll.lock().await;
        drop(held);
        assert_eq!(store.view().accounts[0]["at"], 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stale_reads_return_without_polling_and_an_explicit_refresh_shares_one_poll() {
        let at = Arc::new(std::sync::atomic::AtomicI64::new(0));
        let clock = { let at = at.clone(); Arc::new(move || at.load(std::sync::atomic::Ordering::Relaxed)) as Arc<dyn Fn() -> i64 + Send + Sync> };
        let store = Arc::new(Limits::with_clock(None, clock));
        assert_eq!(store.get_refresh([].into(), false).await.accounts.len(), 0);
        at.store(61_000, std::sync::atomic::Ordering::Relaxed);
        // The first native read has completed, so an ordinary next read is cached.
        assert_eq!(store.get_rest([].into()).await.accounts.len(), 0);
        let (left, right) = tokio::join!(store.get_refresh([].into(), true), store.get_refresh([].into(), false));
        assert_eq!(left.accounts, right.accounts);
    }

    #[derive(Clone)]
    struct Unavailable { calls: Arc<std::sync::atomic::AtomicUsize> }
    impl awui_harness::types::Adapter for Unavailable {
        fn id(&self) -> &str { "off" }
        fn display_name(&self) -> &str { "Off" }
        fn capabilities(&self) -> awui_harness::types::Capabilities { Default::default() }
        fn status(&self) -> awui_harness::types::HarnessStatus {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            awui_harness::types::HarnessStatus {
                id: "off".to_string(), display_name: "Off".to_string(), base_id: None, available: false,
                version: None, version_detail: None, reason: Some("missing".to_string()),
                warnings: Vec::new(), capabilities: Default::default(), overrides: Default::default(), accent: "link".to_string(),
            }
        }
        fn open(&self, _: Option<&str>, _: &std::path::Path, _: awui_harness::types::OpenChat) -> (Box<dyn awui_harness::types::LiveChat>, tokio::sync::mpsc::UnboundedReceiver<awui_harness::types::HarnessEvent>) { unreachable!() }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_unavailable_adapter_is_probed_once_and_yields_no_row_or_error() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let adapter = Arc::new(Unavailable { calls: calls.clone() }) as Arc<dyn awui_harness::types::Adapter>;
        let view = read_adapters(&[adapter]).await;
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(view.accounts.is_empty());
        assert!(view.errors.is_empty());
    }
    #[derive(Clone)]
    struct FirstProbe {
        calls: Arc<std::sync::atomic::AtomicUsize>,
        release: Arc<(Mutex<bool>, std::sync::Condvar)>,
    }
    impl awui_harness::types::Adapter for FirstProbe {
        fn id(&self) -> &str { "first" }
        fn display_name(&self) -> &str { "First" }
        fn capabilities(&self) -> awui_harness::types::Capabilities { Default::default() }
        fn usage_limits(&self) -> Option<Value> {
            let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            if call == 1 {
                let (lock, wake) = &*self.release;
                let mut released = lock.lock().unwrap();
                while !*released { released = wake.wait(released).unwrap(); }
            }
            Some(serde_json::json!({"id":"first", "source":"First", "at":call, "windows":[]}))
        }
        fn open(&self, _: Option<&str>, _: &std::path::Path, _: awui_harness::types::OpenChat) -> (Box<dyn awui_harness::types::LiveChat>, tokio::sync::mpsc::UnboundedReceiver<awui_harness::types::HarnessEvent>) { unreachable!() }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn warm_polls_in_background_and_the_first_read_shares_its_poll() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let adapter = Arc::new(FirstProbe { calls: calls.clone(), release: release.clone() }) as Arc<dyn awui_harness::types::Adapter>;
        let adapters: Arc<[Arc<dyn awui_harness::types::Adapter>]> = vec![adapter].into();
        let store = Arc::new(Limits::with_clock(None, Arc::new(|| 100)));
        let started = std::time::Instant::now();
        store.warm(adapters.clone());
        assert!(started.elapsed() < std::time::Duration::from_millis(250), "warm blocked its caller");
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while calls.load(std::sync::atomic::Ordering::SeqCst) == 0 { tokio::time::sleep(std::time::Duration::from_millis(5)).await; }
        }).await.expect("the background probe did not start");
        let reader = { let store = store.clone(); let adapters = adapters.clone(); tokio::spawn(async move { store.get_rest(adapters).await }) };
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(!reader.is_finished(), "the first read answered before the shared poll settled");
        {
            let (lock, wake) = &*release;
            *lock.lock().unwrap() = true;
            wake.notify_all();
        }
        let view = tokio::time::timeout(std::time::Duration::from_secs(2), reader).await.expect("the first read did not finish").unwrap();
        assert_eq!(view.accounts[0]["at"], 1);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1, "a second poll raced the startup warm");
    }
}
