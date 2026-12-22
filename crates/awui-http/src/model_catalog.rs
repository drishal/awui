//! The start screen's models, levels and default per harness and project (`src/server/model-catalog.ts`).
//!
//! Asking a harness costs a spawn (Pi 1.5 s, omp up to 5 s, Hermes more), and it ran on every look at the
//! start screen. One answer per harness and project is kept instead and served at once, whatever its age:
//! past `FRESH` the same look also starts one refresh behind it. Answers are saved in the state folder, so
//! a restart serves the last ones, and the first look at a project fills in the other harnesses behind
//! itself, one spawn at a time. A refresh that fails or lists nothing keeps the last answer.
//!
//! The file is this server's own rather than the reference's `model-catalog.json`: an answer here also
//! holds the permission modes a fresh chat may start in, which the reference would drop on its next save.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use awui_harness::types::Adapter;
use serde_json::{Map, Value, json};

/// Past this, the answer is still served, and a refresh starts behind it.
const FRESH: Duration = Duration::from_secs(60);
/// A harness that could not answer is not asked again in the background before this: each ask is a spawn.
const MISS: Duration = Duration::from_secs(600);
/// Projects × harnesses kept and saved; the least recently asked goes first.
const MAX_ENTRIES: usize = 96;
/// Hermes lists ~400 models; this bounds one saved answer.
const MAX_MODELS: usize = 2000;
/// How many projects a restart refreshes behind its start: the ones looked at last.
const MAX_WARM_PROJECTS: usize = 3;

#[derive(Clone)]
struct Entry {
    answer: Value,
    /// When the harness was asked for this answer, in epoch milliseconds.
    at: i64,
    /// When it was last looked at: the eviction order.
    used: i64,
}

#[derive(Default)]
struct Held {
    entries: HashMap<String, Entry>,
    missed: HashMap<String, i64>,
    asking: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
}

struct Inner {
    file: Option<PathBuf>,
    held: Mutex<Held>,
    warming: tokio::sync::Mutex<()>,
    saving: Mutex<()>,
}

#[derive(Clone)]
pub struct ModelCatalog(Arc<Inner>);

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as i64).unwrap_or(0)
}

fn key_of(harness: &str, cwd: &Path) -> String {
    format!("{harness}\0{}", cwd.display())
}

impl ModelCatalog {
    /// `None` keeps answers in memory only.
    pub fn open(file: Option<PathBuf>) -> ModelCatalog {
        let saved = file.as_ref()
            .and_then(|file| std::fs::read(file).ok())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .filter(|saved| saved["version"] == 1);
        let mut entries = HashMap::new();
        for (key, saved) in saved.as_ref().and_then(|saved| saved["entries"].as_object()).into_iter().flatten() {
            // The file is ours, but an older or hand-edited one must not reach a client malformed.
            let Some(answer) = clean(saved["answer"].clone()) else { continue };
            let at = saved["at"].as_i64().unwrap_or(0);
            entries.insert(key.clone(), Entry { answer, at, used: saved["used"].as_i64().unwrap_or(at) });
        }
        ModelCatalog(Arc::new(Inner { file, held: Mutex::new(Held { entries, ..Held::default() }), warming: Default::default(), saving: Mutex::new(()) }))
    }

    /// The answer for `adapter` in `cwd`: the kept one at once, else the harness's, waited for. `refresh`
    /// asks the harness now. `None` when it has nothing to say.
    pub async fn get(&self, adapter: Arc<dyn Adapter>, cwd: &Path, refresh: bool) -> Option<Value> {
        let key = key_of(adapter.id(), cwd);
        let kept = self.held().entries.get_mut(&key).map(|entry| {
            entry.used = now_ms();
            entry.clone()
        });
        if let Some(entry) = &kept && !refresh {
            if now_ms() - entry.at >= FRESH.as_millis() as i64 && !self.missed(&key) {
                let (catalog, cwd) = (self.clone(), cwd.to_path_buf());
                tokio::spawn(async move { catalog.ask(adapter, &cwd, false).await });
            }
            return Some(entry.answer.clone());
        }
        if refresh { adapter.forget_models(); }
        self.ask(adapter, cwd, refresh).await.or_else(|| kept.map(|entry| entry.answer))
    }

    /// Fill in the answers `cwd` has none of yet, one harness at a time behind everything else.
    pub fn warm(&self, adapters: Vec<Arc<dyn Adapter>>, cwd: &Path) {
        let wanted = adapters.into_iter().filter(|adapter| {
            let key = key_of(adapter.id(), cwd);
            !self.held().entries.contains_key(&key) && !self.missed(&key)
        }).map(|adapter| (adapter, cwd.to_path_buf())).collect();
        self.ask_behind(wanted);
    }

    /// Refresh the kept answers of the projects looked at last, so a restart names the current models at the
    /// first look instead of the last run's.
    pub fn warm_saved(&self, adapters: Vec<Arc<dyn Adapter>>) {
        let mut looks = self.held().entries.iter().filter_map(|(key, entry)| Some((entry.used, key.split_once('\0')?.1.to_string()))).collect::<Vec<_>>();
        looks.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
        let mut projects: Vec<String> = Vec::new();
        for (_, cwd) in looks {
            if projects.len() == MAX_WARM_PROJECTS { break }
            if !projects.contains(&cwd) { projects.push(cwd); }
        }
        let stale = now_ms() - FRESH.as_millis() as i64;
        let wanted = projects.iter().map(PathBuf::from).filter(|cwd| cwd.is_dir())
            .flat_map(|cwd| adapters.iter().map(move |adapter| (Arc::clone(adapter), cwd.clone())))
            .filter(|(adapter, cwd)| self.held().entries.get(&key_of(adapter.id(), cwd)).is_some_and(|entry| entry.at <= stale))
            .collect();
        self.ask_behind(wanted);
    }

    fn ask_behind(&self, wanted: Vec<(Arc<dyn Adapter>, PathBuf)>) {
        if wanted.is_empty() || tokio::runtime::Handle::try_current().is_err() { return }
        let catalog = self.clone();
        tokio::spawn(async move {
            let _one_at_a_time = catalog.0.warming.lock().await;
            for (adapter, cwd) in wanted { catalog.ask(adapter, &cwd, false).await; }
        });
    }

    /// One ask per harness and project at a time. A second caller waits for the first and takes its answer,
    /// except a refresh, which wants the harness asked after it was pressed.
    async fn ask(&self, adapter: Arc<dyn Adapter>, cwd: &Path, refresh: bool) -> Option<Value> {
        let key = key_of(adapter.id(), cwd);
        let turn = Arc::clone(self.held().asking.entry(key.clone()).or_default());
        let before = self.held().entries.get(&key).map(|entry| entry.at);
        let joined = turn.try_lock().is_err();
        let _turn = turn.lock().await;
        if joined && !refresh
            && let Some(entry) = self.held().entries.get(&key)
            && Some(entry.at) != before
        {
            return Some(entry.answer.clone());
        }
        let at = now_ms();
        let folder = cwd.to_path_buf();
        let answer = tokio::task::spawn_blocking(move || read(adapter.as_ref(), &folder)).await.ok().flatten();
        let listed = answer.as_ref().is_some_and(|answer| answer["models"].as_array().is_some_and(|models| !models.is_empty()));
        {
            let mut held = self.held();
            if !listed {
                // An empty list is a harness still starting or signed out: shown, never kept over a real one.
                held.missed.insert(key.clone(), at);
                return held.entries.get(&key).map(|entry| entry.answer.clone()).or(answer);
            }
            held.missed.remove(&key);
            held.entries.insert(key, Entry { answer: answer.clone().unwrap_or_default(), at, used: now_ms() });
            while held.entries.len() > MAX_ENTRIES {
                let Some(oldest) = held.entries.iter().min_by_key(|(_, entry)| entry.used).map(|(key, _)| key.clone()) else { break };
                held.entries.remove(&oldest);
                held.asking.remove(&oldest);
            }
        }
        let saving = self.clone();
        let _ = tokio::task::spawn_blocking(move || saving.save()).await;
        answer
    }

    fn missed(&self, key: &str) -> bool {
        self.held().missed.get(key).is_some_and(|at| now_ms() - at < MISS.as_millis() as i64)
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save(&self) {
        let Some(file) = &self.0.file else { return };
        // Writes are queued, and each takes the entries only when its turn comes, so the newest lands last.
        let _queued = self.0.saving.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let entries = self.held().entries.iter().map(|(key, entry)| (key.clone(), json!({ "answer": entry.answer, "at": entry.at, "used": entry.used }))).collect::<Map<_, _>>();
        let _ = awui_core::state::write_json_sync(file, &json!({ "version": 1, "entries": entries }));
    }
}

/// What the harness says, with the default model filled in when its catalog did not carry one (asking twice
/// can be a second spawn).
fn read(adapter: &dyn Adapter, cwd: &Path) -> Option<Value> {
    let mut answer = clean(adapter.project_catalog(cwd)?)?;
    if answer.get("defaultModel").is_none() {
        answer["defaultModel"] = adapter.default_model(cwd).unwrap_or(Value::Null);
    }
    Some(answer)
}

fn clean(mut answer: Value) -> Option<Value> {
    let fields = answer.as_object_mut()?;
    fields.get_mut("models")?.as_array_mut()?.truncate(MAX_MODELS);
    Some(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_harness::fake::FakeAdapter;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The fake harness with a catalog of its own, counting how often it is asked.
    struct Asked { inner: FakeAdapter, asks: AtomicUsize, empty: std::sync::atomic::AtomicBool }
    impl Asked {
        fn new() -> Arc<Asked> { Arc::new(Asked { inner: FakeAdapter::default(), asks: AtomicUsize::new(0), empty: Default::default() }) }
        fn asks(&self) -> usize { self.asks.load(Ordering::SeqCst) }
    }
    impl Adapter for Asked {
        fn id(&self) -> &str { "asked" }
        fn display_name(&self) -> &str { "Asked" }
        fn capabilities(&self) -> awui_harness::types::Capabilities { self.inner.capabilities() }
        fn status(&self) -> awui_harness::types::HarnessStatus { self.inner.status() }
        fn open(&self, resume: Option<&str>, cwd: &Path, options: awui_harness::types::OpenChat) -> (Box<dyn awui_harness::types::LiveChat>, tokio::sync::mpsc::UnboundedReceiver<awui_harness::types::HarnessEvent>) { Adapter::open(&self.inner, resume, cwd, options) }
        fn project_catalog(&self, _cwd: &Path) -> Option<Value> {
            let ask = self.asks.fetch_add(1, Ordering::SeqCst) + 1;
            if self.empty.load(Ordering::SeqCst) { return Some(json!({ "models": [] })) }
            Some(json!({ "models": [{ "key": format!("m/{ask}") }], "defaultModel": null }))
        }
    }

    fn first(answer: &Option<Value>) -> &str { answer.as_ref().unwrap()["models"][0]["key"].as_str().unwrap() }
    fn age(catalog: &ModelCatalog) { for entry in catalog.held().entries.values_mut() { entry.at = 0; } }

    #[tokio::test]
    async fn a_kept_answer_is_served_at_once_and_refreshed_behind_when_stale() {
        let (catalog, asked) = (ModelCatalog::open(None), Asked::new());
        let cwd = Path::new("/project");
        assert_eq!(first(&catalog.get(asked.clone(), cwd, false).await), "m/1");
        assert_eq!(first(&catalog.get(asked.clone(), cwd, false).await), "m/1");
        assert_eq!(asked.asks(), 1);
        age(&catalog);
        assert_eq!(first(&catalog.get(asked.clone(), cwd, false).await), "m/1");
        for _ in 0..200 { if catalog.held().entries.values().all(|entry| entry.at > 0) { break } tokio::time::sleep(Duration::from_millis(5)).await; }
        assert_eq!(first(&catalog.get(asked.clone(), cwd, false).await), "m/2");
        assert_eq!(first(&catalog.get(asked.clone(), cwd, true).await), "m/3");
    }

    #[tokio::test]
    async fn an_empty_list_never_replaces_a_real_one() {
        let (catalog, asked) = (ModelCatalog::open(None), Asked::new());
        let cwd = Path::new("/project");
        catalog.get(asked.clone(), cwd, false).await;
        asked.empty.store(true, Ordering::SeqCst);
        assert_eq!(first(&catalog.get(asked.clone(), cwd, true).await), "m/1");
    }

    #[tokio::test]
    async fn the_answers_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("awui-start-catalog-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("start-catalog.json");
        let asked = Asked::new();
        ModelCatalog::open(Some(file.clone())).get(asked.clone(), Path::new("/project"), false).await;
        let again = ModelCatalog::open(Some(file));
        assert_eq!(first(&again.get(asked.clone(), Path::new("/project"), false).await), "m/1");
        assert_eq!(asked.asks(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn two_looks_at_once_ask_the_harness_once() {
        let (catalog, asked) = (ModelCatalog::open(None), Asked::new());
        let cwd = Path::new("/project");
        let (a, b) = tokio::join!(catalog.get(asked.clone(), cwd, false), catalog.get(asked.clone(), cwd, false));
        assert_eq!(first(&a), first(&b));
        assert_eq!(asked.asks(), 1);
    }
}
