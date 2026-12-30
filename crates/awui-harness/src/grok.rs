//! Grok Build: its private native transcript store (Grok 2's in `grok_host`; Grok 1's summary metadata and `updates.jsonl`, read
//! only) and one `grok agent --no-leader [args] stdio` ACP child per live chat. The native store,
//! not generic ACP `session/list`, is the source of history and usage; the child is only the
//! writer of one session. Grok's `session/update` payloads fold in `grok_transcript`, shared with
//! the file reader, so a resumed chat and a running one cannot drift.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use awui_core::user_config::{EnvMap, LaunchSetting};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc::{UnboundedReceiver, UnboundedSender}};
use crate::context_reading::ContextReading;
use crate::grok_host;
use crate::grok_transcript::{self, GrokFold, GrokSubagentBook, UsageFold};
use crate::jsonrpc::{Client, In};
use crate::types::*;

const MAX_SESSION: u64 = 8 * 1024 * 1024;
const HEAD: u64 = 64 * 1024;
/// How much of a session's log is read back for its last message; a load adds a few kilobytes after it.
const TAIL: u64 = 256 * 1024;
const MAX_SUMMARY: u64 = 64 * 1024;
/// The initialize or session handshake: a child that never answers must not hold a chat forever.
const READY: Duration = Duration::from_secs(60);
/// A listing child answers initialize only; the sidebar's request path must not wait two minutes.
const LISTING_BOUND: Duration = Duration::from_secs(8);
const PROBE: Duration = Duration::from_secs(15);
/// A model turn is bounded only so a wedged child eventually fails; `turn_completed` settles it.
const TURN_BOUND: Duration = Duration::from_secs(6 * 60 * 60);
/// Stop waits this long for the cancelled turn's own answer before settling it itself.
const ABORT_WAIT: Duration = Duration::from_secs(30);
const MODEL_CACHE: Duration = Duration::from_secs(60);
const MODE: &str = "stdio";
const NOT_INSTALLED: &str = "The grok CLI is not installed. Install Grok Build, run `grok` once, and log in.";

fn realpath(path: &Path) -> PathBuf { awui_core::platform::real_path(path).unwrap_or_else(|_| path.to_path_buf()) }
fn now() -> i64 { crate::chats::now_ms() }
fn one_line(text: &str, max: usize) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect() }
fn init_params() -> Value { json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"awui","version":"dev"}}) }
/// One initialize-only child, from a thread that may be a Tokio worker: the RPC wait owns its own
/// runtime, and the child never opens a session.
fn fetch_models_sync(command: &str, env: &[(String, String)], cwd: &Path) -> Option<Value> {
    let (client, _updates) = Client::spawn_with_env(command, &[ "agent".into(), "--no-leader".into(), MODE.into() ], cwd, env).ok()?;
    let answer = crate::jsonrpc::block_on(client.call_with_timeout("initialize", init_params(), LISTING_BOUND));
    client.kill();
    answer.ok().map(|init| model_state(&init).clone())
}
/// `initialize`'s model table: Grok 1.0 moved it under `_meta`, where ACP keeps an agent's own fields.
fn model_state(init: &Value) -> &Value {
    init.get("modelState").or_else(|| init.pointer("/_meta/modelState")).unwrap_or(&Value::Null)
}

#[derive(Clone)]
struct GrokParsed {
    summary: grok_transcript::Summary,
    folds: std::sync::Arc<Vec<GrokFold>>,
    items: std::sync::Arc<Vec<Value>>,
    usage: std::sync::Arc<Vec<Value>>,
}

fn grok_cache() -> &'static crate::file_cache::VersionedCache<GrokParsed> {
    static CACHE: std::sync::OnceLock<crate::file_cache::VersionedCache<GrokParsed>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| crate::file_cache::VersionedCache::new(64, 16 * 1024 * 1024))
}

#[derive(Clone)]
pub struct GrokStore { root: PathBuf }
impl GrokStore {
    pub fn new(root: PathBuf) -> Self { Self { root } }
    fn groups(&self, cwd: &Path) -> Vec<PathBuf> {
        let session_root = self.root.join("sessions");
        let mut groups = vec![session_root.join(grok_transcript::encoded_cwd(cwd))];
        for entry in session_root.read_dir().into_iter().flatten().flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
            let cwd_file = entry.path().join(".cwd");
            let Ok(meta) = std::fs::metadata(&cwd_file) else { continue };
            if meta.len() > 64 * 1024 { continue }
            let marker = std::fs::read_to_string(cwd_file).unwrap_or_default();
            if realpath(Path::new(marker.trim())) == realpath(cwd) && !groups.contains(&entry.path()) { groups.push(entry.path()); }
        }
        groups
    }
    fn find(&self, cwd: &Path, native_id: &str) -> Option<PathBuf> {
        if !grok_transcript::is_session_id(native_id) { return None }
        let path = self.groups(cwd).into_iter().map(|group| group.join(native_id)).find(|path| std::fs::metadata(path).is_ok_and(|meta| meta.is_dir()))?;
        let meta = read_summary(&path)?;
        if realpath(Path::new(&meta.summary.cwd)) != realpath(cwd) { return None }
        Some(path)
    }
    /// Head-and-tail, skipping the two cut edges. No half-written final line becomes a record.
    fn text(file: &Path) -> Option<String> {
        let size = std::fs::metadata(file).ok()?.len();
        let handle = std::fs::File::open(file).ok()?;
        let read_at = |offset: u64, length: u64, mut handle: std::fs::File| -> Option<String> {
            handle.seek(SeekFrom::Start(offset)).ok()?;
            let mut bytes = Vec::new();
            handle.take(length).read_to_end(&mut bytes).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        };
        if size <= MAX_SESSION { return read_at(0, size, handle) }
        let half = MAX_SESSION / 2;
        let head = read_at(0, half, handle.try_clone().ok()?)?;
        let tail = read_at(size - half, half, handle)?;
        Some(format!("{}{}", head[..head.rfind('\n').map_or(0, |at| at + 1)].to_string(), tail[tail.find('\n').map_or(0, |at| at + 1)..].to_string()))
    }
    fn read(&self, cwd: &Path, native_id: &str) -> Option<(grok_transcript::Summary, Vec<GrokFold>)> {
        let parsed = self.parsed(cwd, native_id)?;
        Some((parsed.summary.clone(), (*parsed.folds).clone()))
    }
    /// The session's summary, folds (shared) and derived transcript items (shared), cached
    /// by the updates log's stamp and the project folder.
    fn parsed(&self, cwd: &Path, native_id: &str) -> Option<std::sync::Arc<GrokParsed>> {
        if let Some(meta) = self.host(cwd, native_id) {
            let dir = grok_host::host_root(&self.root).join(native_id);
            // A turn's usage is a file of its own, which can land after the turn.
            let tag = format!("{} {:?}", realpath(cwd).display(), crate::transcript_cache::stamp(&dir.join("usage.json")));
            return crate::file_cache::cached(grok_cache(), &dir.join("meta.json"), &tag, || {
                let summary = grok_transcript::Summary { id: meta.id, cwd: meta.cwd, generated_title: meta.title, updated_at: None, message_count: None };
                Some(Self::folded(summary, grok_host::folds(&self.root, native_id)?))
            });
        }
        let dir = self.find(cwd, native_id)?;
        let log = dir.join("updates.jsonl");
        let tag = realpath(cwd).to_string_lossy().to_string();
        crate::file_cache::cached(grok_cache(), &log, &tag, || {
            let summary = read_summary(&dir)?.summary;
            Some(Self::folded(summary, grok_transcript::folds_from_jsonl(&Self::text(&log)?)))
        })
    }
    fn folded(summary: grok_transcript::Summary, folds: Vec<GrokFold>) -> (GrokParsed, crate::file_cache::Weight) {
        let items = grok_transcript::items_from_folds(&folds);
        // The folds hold the same text again.
        let weight = crate::file_cache::Weight::of_items(&items, crate::file_cache::approx_items_bytes(&items));
        let usage = grok_transcript::usage_from_folds(&folds);
        (GrokParsed { summary, folds: std::sync::Arc::new(folds), items: std::sync::Arc::new(items), usage: std::sync::Arc::new(usage.1) }, weight)
    }
    /// A Grok 2 session of this project. Grok 1's store is asked only when there is none.
    fn host(&self, cwd: &Path, native_id: &str) -> Option<grok_host::HostMeta> {
        grok_host::read_meta(&self.root, native_id).filter(|meta| realpath(Path::new(&meta.cwd)) == realpath(cwd))
    }
    pub fn transcript(&self, cwd: &Path, native_id: &str) -> Option<(Option<String>, Vec<Value>)> {
        let parsed = self.parsed(cwd, native_id)?;
        Some((parsed.summary.generated_title.clone(), (*parsed.items).clone()))
    }
    pub fn transcript_shared(&self, cwd: &Path, native_id: &str) -> Option<(Option<String>, std::sync::Arc<Vec<Value>>)> {
        let parsed = self.parsed(cwd, native_id)?;
        Some((parsed.summary.generated_title.clone(), parsed.items.clone()))
    }
    /// The same folds a resume seeds from: usage, context, the plan, and the subagent joins.
    pub fn folds(&self, cwd: &Path, native_id: &str) -> Option<Vec<GrokFold>> { self.read(cwd, native_id).map(|(_, folds)| folds) }
    pub fn usage_entries(&self, cwd: &Path, native_id: &str) -> Option<Vec<Value>> {
        self.parsed(cwd, native_id).map(|parsed| (*parsed.usage).clone())
    }
    pub fn usage(&self, cwd: &Path, native_id: &str) -> Option<HarnessUsage> {
        self.read(cwd, native_id).map(|(_, folds)| grok_transcript::usage_from_folds(&folds).0)
    }
    /// Only the owned native session supplies its standard resumption command.
    pub fn resume_command(&self, cwd: &Path, native_id: &str) -> Option<Vec<String>> { (self.host(cwd, native_id).is_some() || self.find(cwd, native_id).is_some()).then(|| vec!["grok".into(), "--resume".into(), native_id.into()]) }
    pub fn recent(&self, limit: usize) -> Vec<SessionRow> {
        enum Found { Host(grok_host::HostMeta), Old(PathBuf) }
        let host = grok_host::listed(&self.root);
        // Grok 2 takes a Grok 1 session over under its own id: one row, the newer store's.
        let taken = host.iter().map(|meta| meta.id.clone()).collect::<BTreeSet<_>>();
        let mut candidates = host.into_iter().map(|meta| (meta.updated_at, Found::Host(meta))).collect::<Vec<_>>();
        for group in self.root.join("sessions").read_dir().into_iter().flatten().flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
            for session in group.path().read_dir().into_iter().flatten().flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
                let id = session.file_name().to_string_lossy().to_string();
                if !grok_transcript::is_session_id(&id) || taken.contains(&id) { continue }
                let file = session.path().join("summary.json");
                let Ok(stat) = std::fs::metadata(file) else { continue };
                let Some(mtime) = stat.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|duration| duration.as_millis() as i64) else { continue };
                candidates.push((mtime, Found::Old(session.path())));
            }
        }
        candidates.sort_by_key(|(mtime, _)| std::cmp::Reverse(*mtime));
        candidates.into_iter().filter_map(|(mtime, found)| {
            let (native_id, cwd, at, title) = match found {
                Found::Host(meta) => { let title = meta.title.or_else(|| self.host_prompt(&meta.id)); (meta.id, meta.cwd, mtime, title) }
                Found::Old(dir) => {
                    let meta = read_summary(&dir)?;
                    (meta.summary.id, meta.summary.cwd, last_said(&dir).or(meta.created).unwrap_or(mtime), meta.summary.generated_title.or(meta.prompt))
                }
            };
            Some(SessionRow { native_id, cwd: Some(cwd), updated_at: Some(at), title: title.unwrap_or_else(|| "New chat".into()) })
        }).take(limit).collect()
    }
    /// The first prompt of a session Grok has not named: it opens the database, and never changes once there is one.
    fn host_prompt(&self, id: &str) -> Option<String> {
        static KNOWN: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());
        let file = grok_host::host_root(&self.root).join(id);
        if let Some(prompt) = KNOWN.lock().unwrap().get(&file) { return Some(prompt.clone()) }
        let prompt = grok_host::first_prompt(&self.root, id)?;
        KNOWN.lock().unwrap().insert(file, prompt.clone());
        Some(prompt)
    }
    /// The small parent-side record proves the child belongs to this session, not merely this project.
    pub fn subagent_transcript(&self, cwd: &Path, parent: &str, child: &str) -> Option<Vec<Value>> {
        if !grok_transcript::is_session_id(parent) || !grok_transcript::is_session_id(child) { return None }
        if self.host(cwd, parent).is_some() {
            return grok_host::owns_child(&self.root, parent, child).then(|| grok_host::folds(&self.root, child)).flatten().map(|folds| grok_transcript::items_from_folds(&folds));
        }
        let dir = self.find(cwd, parent)?;
        let file = dir.join("subagents").join(child).join("meta.json");
        if !std::fs::metadata(&file).is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_SUMMARY) { return None }
        let meta: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        if meta.get("parent_session_id").and_then(Value::as_str) != Some(parent) || meta.get("child_session_id").and_then(Value::as_str) != Some(child) { return None }
        self.transcript(cwd, child).map(|(_, items)| items)
    }
}
struct Meta {
    summary: grok_transcript::Summary, prompt: Option<String>,
    /// When an empty session was started: with no message to date it, and every load rewriting `updated_at`,
    /// this is the only date that stays put.
    created: Option<i64>,
}
/// When a session was last talked in, from the end of its log. Grok rewrites `summary.json`, its
/// `last_active_at` included, whenever a session is loaded, so a chat only opened would jump to Today.
fn last_said(dir: &Path) -> Option<i64> {
    let mut handle = std::fs::File::open(dir.join("updates.jsonl")).ok()?;
    let size = handle.metadata().ok()?.len();
    handle.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    handle.take(TAIL).read_to_end(&mut bytes).ok()?;
    grok_transcript::last_said(&String::from_utf8_lossy(&bytes))
}
fn read_summary(dir: &Path) -> Option<Meta> {
    let file = dir.join("summary.json");
    let stat = std::fs::metadata(&file).ok()?;
    if !stat.is_file() || stat.len() > MAX_SUMMARY { return None }
    let raw = serde_json::from_slice::<Value>(&std::fs::read(&file).ok()?).ok()?;
    let summary = grok_transcript::parse_summary(&raw)?;
    if summary.id != dir.file_name()?.to_string_lossy() { return None }
    let prompt = (summary.generated_title.is_none()).then(|| {
        let file = dir.join("updates.jsonl");
        let handle = std::fs::File::open(file).ok()?;
        let mut bytes = Vec::new();
        handle.take(HEAD).read_to_end(&mut bytes).ok()?;
        grok_transcript::first_prompt(&String::from_utf8_lossy(&bytes))
    }).flatten();
    let empty = summary.generated_title.is_none() && prompt.is_none();
    let created = empty.then(|| raw.get("created_at").and_then(Value::as_str).and_then(crate::claude_sessions::rfc3339_ms)).flatten();
    Some(Meta { summary, prompt, created })
}

// ---- the models and session options -----------------------------------------------------------

/// A model table, read from `initialize.modelState` or a session's `models` answer. The shape is
/// the same either way; a listing child never opens a session for it.
#[derive(Clone, Default)]
struct ModelTable { models: Vec<Value>, windows: HashMap<String, u64>, windows_list: Vec<u64>, current: Option<String> }
impl ModelTable {
    fn from_state(raw: &Value) -> Self {
        let mut out = Self { current: raw.get("currentModelId").and_then(Value::as_str).map(str::to_string), ..Self::default() };
        for entry in raw.get("availableModels").and_then(Value::as_array).into_iter().flatten() {
            let id = entry.get("modelId").and_then(Value::as_str).or_else(|| entry.get("id").and_then(Value::as_str)).unwrap_or("");
            if id.is_empty() { continue }
            let meta = entry.get("_meta").unwrap_or(&Value::Null);
            let levels = meta.get("reasoningEfforts").and_then(Value::as_array).into_iter().flatten()
                .filter_map(|effort| effort.get("value").and_then(Value::as_str).or_else(|| effort.get("id").and_then(Value::as_str))).map(str::to_string).collect::<Vec<_>>();
            if let Some(window) = meta.get("totalContextTokens").and_then(Value::as_u64) { out.windows.insert(id.to_string(), window); }
            for size in meta.get("contextWindows").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64) { out.windows_list.push(size); }
            let name = entry.get("name").and_then(Value::as_str).unwrap_or(id);
            let mut info = json!({"key":id,"provider":"grok","id":id,"name":name});
            if !levels.is_empty() { info["reasoning"] = json!(true); info["levels"] = json!(levels); }
            out.models.push(info);
        }
        out
    }
    fn levels(&self, model: Option<&str>) -> Vec<String> {
        model.and_then(|model| self.models.iter().find(|entry| entry.get("key").and_then(Value::as_str) == Some(model)))
            .and_then(|entry| entry.get("levels")).and_then(Value::as_array).map(|levels| levels.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    }
    fn window(&self, model: Option<&str>) -> Option<u64> {
        model.and_then(|model| self.windows.get(model).copied()).or_else(|| self.windows_list.iter().copied().max())
    }
}

#[derive(Clone, Default)]
struct ConfigOption { category: String, current: String, values: Vec<String> }
fn options_from(raw: &Value) -> HashMap<String, ConfigOption> {
    let mut out = HashMap::new();
    for entry in raw.as_array().into_iter().flatten().filter(|entry| entry.get("type").and_then(Value::as_str) == Some("select")) {
        let id = entry.get("id").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() { continue }
        let values = entry.get("options").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|option| option.get("value").and_then(Value::as_str).filter(|value| !value.is_empty())).map(str::to_string).collect();
        out.insert(id.to_string(), ConfigOption { category: entry.get("category").and_then(Value::as_str).unwrap_or("").to_string(), current: entry.get("currentValue").and_then(Value::as_str).unwrap_or("").to_string(), values });
    }
    out
}
fn model_option(options: &HashMap<String, ConfigOption>) -> Option<&ConfigOption> {
    options.values().find(|option| option.category == "model").or_else(|| options.get("model"))
}
fn effort_option(options: &HashMap<String, ConfigOption>) -> Option<&ConfigOption> {
    options.values().find(|option| matches!(option.category.as_str(), "thought_level" | "reasoning")).or_else(|| options.get("reasoning_effort")).or_else(|| options.get("thought_level"))
}

// ---- the adapter ------------------------------------------------------------------------------

#[derive(Clone)]
pub struct GrokAdapter {
    home: PathBuf,
    command: String,
    extra_args: Vec<String>,
    env: EnvMap,
    /// The server's state folder: the model table survives a restart here, so a start screen does
    /// not spawn a child for a list it already read.
    state_dir: PathBuf,
    store: GrokStore,
    models: Arc<Mutex<Option<(Instant, ModelTable)>>>,
}
impl GrokAdapter {
    pub fn new(home: PathBuf, command: String, extra_args: Vec<String>, env: EnvMap, state_dir: PathBuf) -> Self {
        let agent = grok_home(&home, &crate::launch::child_env(&env.0));
        Self { home, command, extra_args, env, state_dir, store: GrokStore::new(agent), models: Arc::new(Mutex::new(None)) }
    }
    #[cfg(test)]
    fn agent(&self) -> PathBuf { grok_home(&self.home, &self.child_env()) }
    /// A launch from config.yml: the command may be replaced, its arguments join the agent's,
    /// and its variables sit over the server's own. Instances keep the same adapter.
    pub fn with_launch(launch: Option<&LaunchSetting>, home: PathBuf, state_dir: PathBuf) -> Self {
        // GROK_BIN is already resolved into launch by user_config, so an instance follows base.
        let command = launch.and_then(|launch| launch.command.clone()).unwrap_or_else(|| "grok".to_string());
        let (args, env) = launch.map(|launch| (launch.args.clone(), launch.env.clone())).unwrap_or_default();
        Self::new(home, command, args, env, state_dir)
    }
    /// The agent, no leader, config.yml's arguments, then the mode. Listing children leave the
    /// configured arguments out: they belong to a chat.
    fn argv(&self) -> Vec<String> { let mut args = vec!["agent".into(), "--no-leader".into()]; args.extend(self.extra_args.clone()); args.push(MODE.into()); args }
    /// This chat's tools ride `mcpServers`, so the server's own AWUI_* never belong in the child.
    /// The self-updater stays off and a saved variable cannot switch it on.
    fn child_env(&self) -> Vec<(String, String)> {
        let mut env = crate::launch::child_env(&self.env.0);
        env.retain(|(key, _)| !key.starts_with("AWUI_") && key != "GROK_DISABLE_AUTOUPDATER");
        env.push(("GROK_DISABLE_AUTOUPDATER".to_string(), "1".to_string()));
        env
    }
    /// awui's MCP servers for this chat only. The render server is this executable itself
    /// (never a Node program); the orchestration bridge is the same binary, so neither
    /// entry asks a Node of the PATH and an absent token pair stays inert.
    fn mcp_servers(&self, tool_env: &[(String, String)]) -> Vec<Value> {
        crate::tool_launch::generic_acp_servers(tool_env, false)
    }
    fn execute(&self, args: &[String], timeout: Duration) -> Result<(bool, String, String), String> {
        let mut child = awui_core::process::command(&self.command, &self.child_env()).args(args).current_dir(&self.home).env_clear().envs(self.child_env().iter().cloned())
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|error| error.to_string())?;
        fn take(read: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
            std::thread::spawn(move || { let mut bytes = Vec::new(); let _ = read.take(64 * 1024).read_to_end(&mut bytes); bytes })
        }
        let stdout = child.stdout.take().map(take);
        let stderr = child.stderr.take().map(take);
        let end = Instant::now() + timeout;
        loop {
            match child.try_wait().map_err(|error| error.to_string())? {
                Some(status) => {
                    let read = |handle: Option<std::thread::JoinHandle<Vec<u8>>>| String::from_utf8_lossy(&handle.and_then(|handle| handle.join().ok()).unwrap_or_default()).into_owned();
                    return Ok((status.success(), read(stdout), read(stderr)));
                }
                None if Instant::now() >= end => { let _ = child.kill(); let _ = child.wait(); return Err("probe timed out".into()) }
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
    /// One initialize-only child. It must never open a session: a model list would leave a
    /// session directory behind.
    fn fetch_models(&self, cwd: &Path) -> Option<Value> { fetch_models_sync(&self.command, &self.child_env(), cwd) }
    fn cache_file(&self) -> Option<PathBuf> { (!self.state_dir.as_os_str().is_empty()).then(|| self.state_dir.join("grok-models.json")) }
    /// A table read within the clock, from this process or the last one. A cached read spawns nothing.
    fn models_for(&self, cwd: &Path) -> Option<ModelTable> {
        if let Some(table) = self.models.lock().ok().and_then(|cached| cached.clone()).filter(|(at, _)| at.elapsed() < MODEL_CACHE).map(|(_, table)| table) { return Some(table) }
        if let Some(file) = self.cache_file()
            && let Ok(meta) = std::fs::metadata(&file)
            && meta.len() <= 256 * 1024
            && meta.modified().ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age < MODEL_CACHE)
            && let Ok(raw) = serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap_or_default())
        {
            let table = ModelTable::from_state(&raw);
            if !table.models.is_empty() {
                if let Ok(mut cached) = self.models.lock() { *cached = Some((Instant::now(), table.clone())); }
                return Some(table);
            }
        }
        let raw = self.fetch_models(cwd)?;
        let table = ModelTable::from_state(&raw);
        if table.models.is_empty() { return None }
        if let Some(file) = self.cache_file() {
            if let Some(parent) = file.parent() { let _ = std::fs::create_dir_all(parent); }
            let _ = std::fs::write(file, raw.to_string());
        }
        if let Ok(mut cached) = self.models.lock() { *cached = Some((Instant::now(), table.clone())); }
        Some(table)
    }
    fn recent(&self, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        let roots = roots.iter().map(|root| realpath(root)).collect::<Vec<_>>();
        self.store.recent(limit.saturating_mul(4).max(limit)).into_iter().filter(|row| roots.is_empty() || row.cwd.as_deref().is_some_and(|cwd| { let cwd = realpath(Path::new(cwd)); roots.iter().any(|root| cwd.starts_with(root)) })).take(limit).collect()
    }
}
fn grok_home(home: &Path, env: &[(String, String)]) -> PathBuf {
    let configured = env.iter().find(|(key, value)| key == "GROK_HOME" && !value.trim().is_empty()).map(|(_, value)| value.clone());
    configured.map(|dir| awui_core::platform::expand_home(&dir, home)).unwrap_or_else(|| home.join(".grok"))
}

// ---- one owned child --------------------------------------------------------------------------

struct Permission { wire: Value, options: HashMap<String, String> }
struct Seed { usage: Option<HarnessUsage>, last: Option<UsageFold>, todos: Vec<TodoItem>, context: Option<(f64, f64)>, subagents: GrokSubagentBook }
struct GrokState {
    client: Arc<Client>, events: UnboundedSender<HarnessEvent>, cwd: PathBuf, store: GrokStore,
    native_id: Mutex<String>, accepting: AtomicBool, ready: Notify, ready_done: AtomicBool, ready_signal: Mutex<Option<std::sync::mpsc::SyncSender<bool>>>, failed: Mutex<Option<String>>, disposed: AtomicBool, images: AtomicBool,
    /// The turn Stop was last pressed on, and the turn each of Grok's own prompt ids was first heard in.
    stopped_turn: std::sync::atomic::AtomicU64, prompts: Mutex<HashMap<String, u64>>,
    /// Background commands that ended while idle: shown when the turn they start does.
    ended_jobs: Mutex<Vec<crate::jobs::BackgroundJob>>,
    turn_open: AtomicBool, turn_id: Mutex<u64>, assistant_open: AtomicBool, step: Mutex<Option<StepUsage>>, replay: Mutex<Vec<GrokFold>>, early_requests: Mutex<Vec<In>>,
    tools: Mutex<HashMap<String, (String, Value)>>, kinds: Mutex<HashMap<String, String>>, open_tools: Mutex<BTreeSet<String>>,
    subagents: Mutex<GrokSubagentBook>, permissions: Mutex<HashMap<String, Permission>>, seen_wire: Mutex<BTreeSet<String>>,
    options: Mutex<HashMap<String, ConfigOption>>, models: Mutex<ModelTable>, model: Mutex<Option<String>>, level: Mutex<Option<String>>, config: Mutex<Value>,
    todos: Mutex<Vec<TodoItem>>, usage: Mutex<HarnessUsage>, unpriced: AtomicBool, last_turn: Mutex<Option<UsageFold>>, reading: Mutex<ContextReading>,
}
impl GrokState {
    fn send(&self, event: HarnessEvent) { let _ = self.events.send(event); }
    fn config(&self) -> Value { self.config.lock().map(|value| value.clone()).unwrap_or(Value::Null) }
    fn levels(&self, model: Option<&str>) -> Vec<String> { self.models.lock().map(|table| table.levels(model)).unwrap_or_default() }
    fn emit_config(&self) { let config = self.config(); self.send(HarnessEvent::Config { config }); }
    /// The window the model list states for this very model.
    fn own_window(&self, model: Option<&str>) -> Option<f64> {
        model.and_then(|model| self.models.lock().unwrap().windows.get(model).copied()).map(|window| window as f64)
    }
    fn set_config_value(&self) {
        let model = self.model.lock().unwrap().clone();
        let level = self.level.lock().unwrap().clone();
        let thinking = self.levels(model.as_deref());
        let config = json!({"model":model,"thinkingLevel":level,"models":self.models.lock().unwrap().models,"thinkingLevels":thinking});
        *self.config.lock().unwrap() = config;
        self.emit_config();
    }
    fn ready_now(&self, failure: Option<String>) {
        if let Some(message) = &failure { *self.failed.lock().unwrap() = Some(message.clone()); self.send(HarnessEvent::Fatal { message: message.clone() }); }
        self.ready_done.store(true, Ordering::SeqCst);
        if let Some(signal) = self.ready_signal.lock().unwrap().take() { let _ = signal.send(failure.is_none()); }
        self.ready.notify_waiters();
    }
    async fn wait_ready(&self) -> bool {
        let end = tokio::time::Instant::now() + READY;
        loop {
            if self.ready_done.load(Ordering::SeqCst) { return self.accepting.load(Ordering::SeqCst) }
            let notified = self.ready.notified();
            if self.ready_done.load(Ordering::SeqCst) { continue }
            if tokio::time::timeout_at(end, notified).await.is_err() { return false }
        }
    }
    fn open_assistant(&self) {
        if self.assistant_open.swap(true, Ordering::SeqCst) { return }
        self.send(HarnessEvent::AssistantStart { model: self.model.lock().unwrap().clone() });
    }
    fn delta(&self, field: DeltaField, delta: String) {
        if delta.is_empty() { return }
        self.open_assistant();
        self.send(HarnessEvent::AssistantDelta { field, delta });
    }
    fn finish_tool(&self, id: &str, output: String, is_error: bool, details: Option<Value>) {
        self.open_tools.lock().unwrap().remove(id);
        self.send(HarnessEvent::ToolEnd { tool_call_id:id.into(), output, is_error, details });
    }
    fn on_update(&self, update: &Value, prompt: Option<&str>) {
        let at = now();
        let mut fold = grok_transcript::fold_session_update(update, at);
        if !self.accepting.load(Ordering::SeqCst) {
            let mut replay = self.replay.lock().unwrap();
            if replay.len() < 5_000 { replay.push(fold); }
            return;
        }
        // A turn Grok starts itself, to tell its agent something: counted before its prompt id is, so its words are its own.
        if matches!(fold, GrokFold::SelfPrompt { .. }) && !self.turn_open.swap(true, Ordering::SeqCst) {
            *self.turn_id.lock().unwrap() += 1;
            self.assistant_open.store(false, Ordering::SeqCst);
            *self.step.lock().unwrap() = None;
            self.send(HarnessEvent::Busy);
        }
        let turn = *self.turn_id.lock().unwrap();
        let first_heard = prompt.map(|prompt| {
            let mut prompts = self.prompts.lock().unwrap();
            if prompts.len() > 1_000 { prompts.clear(); }
            *prompts.entry(prompt.to_string()).or_insert(turn)
        });
        let older = first_heard.is_some_and(|heard| heard < turn);
        // The last words of a stopped turn are not the opening words of the next one's answer.
        // The chat takes the next prompt as soon as the stop has settled, before that prompt's own turn
        // opens here: until then the stopped turn is still the current one, and its words are as late.
        let stopped = self.stopped_turn.load(Ordering::SeqCst);
        let heard = first_heard.unwrap_or(turn);
        if (older || heard > 0 && heard == stopped) && matches!(fold, GrokFold::Delta { .. }) { return }
        if update.get("sessionUpdate").and_then(Value::as_str) == Some("turn_completed") {
            // Grok reports a turn's end seconds after answering its prompt, when the next prompt may
            // already be running: closing that one instead lost its whole answer. A stopped turn can end
            // before anything named its prompt, so only the turn Stop was pressed on takes a "cancelled".
            let late = older
                || update.get("stop_reason").and_then(Value::as_str) == Some("cancelled") && self.stopped_turn.load(Ordering::SeqCst) != turn;
            // A stopped turn carries no usage at all; counting it would make the session's cost unknown.
            if !update.get("usage").is_some_and(Value::is_object) {
                if !late { self.complete_turn(); }
                return;
            }
            if let GrokFold::Usage { turn_ended, .. } = &mut fold { *turn_ended = !late; }
        }
        self.apply(fold, update.get("kind").and_then(Value::as_str));
    }
    /// One folded update into the events. `kind` is ACP's own coarse category, where it states one.
    fn apply(&self, fold: GrokFold, kind: Option<&str>) {
        match fold {
            // The prompt row is recorded by the send; a live echo would paint it twice.
            GrokFold::User { .. } => {}
            GrokFold::Delta { thinking, delta, .. } => { self.delta(if thinking { DeltaField::Thinking } else { DeltaField::Text }, delta); }
            start @ GrokFold::ToolStart { .. } => {
                // A tool call closes the text bubble; later words start a new one.
                self.assistant_open.store(false, Ordering::SeqCst);
                if let GrokFold::ToolStart { id, name, args, .. } = &start {
                    self.tools.lock().unwrap().insert(id.clone(), (name.clone(), args.clone()));
                    self.open_tools.lock().unwrap().insert(id.clone());
                    if let Some(kind) = kind.and_then(|kind| crate::acp_updates::tool_kind_of(kind, name)) { self.kinds.lock().unwrap().insert(id.clone(), kind); }
                }
                self.subagents.lock().unwrap().ingest(&start);
                if let GrokFold::ToolStart { id, name, args, .. } = start { self.send(HarnessEvent::ToolStart { tool_call_id:id, name, args }); }
            }
            GrokFold::ToolUpdate { id, output } => { self.send(HarnessEvent::ToolOutput { tool_call_id:id, output, details: None }); }
            end @ GrokFold::ToolEnd { .. } => {
                self.subagents.lock().unwrap().ingest(&end);
                if let GrokFold::ToolEnd { id, output, is_error, details, .. } = end { self.finish_tool(&id, output, is_error, details); }
            }
            sub @ GrokFold::Subagent(_) => {
                if let Some(linked) = self.subagents.lock().unwrap().ingest(&sub) {
                    self.send(HarnessEvent::ToolUpdate { tool_call_id: linked.get("toolCallId").and_then(Value::as_str).unwrap_or("").to_string(), output: String::new(), details: linked.get("details").cloned() });
                }
            }
            GrokFold::JobEnd { job, .. } => {
                if self.turn_open.load(Ordering::SeqCst) { for event in crate::jobs::job_end_events(&job, false) { self.send(event); } }
                else {
                    self.send(HarnessEvent::JobReports { jobs: vec![job.to_json()] });
                    self.ended_jobs.lock().unwrap().push(job);
                }
            }
            // Only the first of several opened the turn they are told in.
            GrokFold::SelfPrompt { .. } => for (n, job) in std::mem::take(&mut *self.ended_jobs.lock().unwrap()).iter().enumerate() {
                for event in crate::jobs::job_end_events(job, n == 0) { self.send(event); }
            },
            GrokFold::Usage { usage, turn_ended } => {
                // Any unpriced call makes the session total unpriced from then on, seeded or not.
                self.unpriced.store(self.unpriced.load(Ordering::SeqCst) || usage.cost.is_none(), Ordering::SeqCst);
                let cost = (!self.unpriced.load(Ordering::SeqCst)).then_some(usage.cost).flatten();
                self.usage.lock().unwrap().add_turn(1, usage.steps, &usage.step, cost);
                if turn_ended { *self.step.lock().unwrap() = Some(usage.step); }
                *self.last_turn.lock().unwrap() = Some(usage);
                // `turn_completed` is the harness's own end of the turn; the prompt answer may
                // never arrive. `complete_turn` is idempotent.
                if turn_ended { self.complete_turn(); }
            }
            GrokFold::Context { used, size } => {
                let model = self.model.lock().unwrap().clone();
                self.reading.lock().unwrap().report(used, size, model.as_deref());
                self.send(HarnessEvent::ContextChanged);
            }
            GrokFold::Notice { text, .. } => { self.send(HarnessEvent::Notice { level: NoticeLevel::Info, text }); }
            GrokFold::Todos { todos, .. } => {
                *self.todos.lock().unwrap() = todos;
                self.send(HarnessEvent::TodosChanged);
            }
            GrokFold::Ignore => {}
        }
    }
    /// One settle per turn, whichever path (turn_completed, the prompt answer, Stop) gets here first.
    fn complete_turn(&self) {
        if !self.turn_open.swap(false, Ordering::SeqCst) { return }
        let step = self.step.lock().unwrap().take();
        // Take the set into a local first: the body locks `subagents`, and a held `open_tools`
        // guard here would invert the order `apply` uses (subagents, then open_tools).
        let open = std::mem::take(&mut *self.open_tools.lock().unwrap());
        for id in open {
            self.subagents.lock().unwrap().ingest(&GrokFold::ToolEnd { id:id.clone(), output:String::new(), is_error:true, details:None, facts:None, at:now() });
            self.send(HarnessEvent::ToolEnd { tool_call_id:id, output:String::new(), is_error:true, details:None });
        }
        self.assistant_open.store(false, Ordering::SeqCst);
        // Empty text: the streamed bubble stays; this only closes the turn and counts it.
        self.send(HarnessEvent::AssistantEnd { text:String::new(), thinking:String::new(), error:None, usage:step });
        self.send(HarnessEvent::Settled);
    }
    fn answer_all(&self) {
        for (id, request) in std::mem::take(&mut *self.permissions.lock().unwrap()) {
            self.client.respond(&request.wire, json!({"outcome":{"outcome":"cancelled"}}));
            self.send(HarnessEvent::RequestCancelled { request_id: id, outcome: "Cancelled".into() });
        }
    }
    fn usage(&self) -> Value { self.usage.lock().map(|usage| usage.to_json()).unwrap_or_else(|_| json!({})) }
}

pub struct GrokChat { state: Arc<GrokState>, adapter: GrokAdapter }
impl LiveChat for GrokChat {
    fn native_id(&self) -> String { self.state.native_id.lock().unwrap().clone() }
    fn history(&self) -> Vec<Value> {
        let id = self.native_id();
        if id.is_empty() { Vec::new() } else { self.state.store.transcript(&self.state.cwd, &id).map(|(_, items)| items).unwrap_or_default() }
    }
    fn subagent_transcript(&self, parent: &str, child: &str) -> Option<Vec<Value>> { self.state.store.subagent_transcript(&self.state.cwd, parent, child) }
    fn raw_tool_names(&self) -> bool { true }
    fn tool_kind(&self, id: &str) -> Option<&'static str> {
        self.state.kinds.lock().unwrap().get(id).map(|kind| match kind.as_str() {
            "read" => "read", "edit" => "edit", "search" => "search", "command" => "command", "web" => "web", _ => "other",
        })
    }
    fn config(&self) -> Option<Value> { Some(self.state.config()) }
    fn models(&self) -> Option<Value> { self.state.config().get("models").cloned() }
    fn context(&self) -> Option<Value> {
        let model = self.state.model.lock().unwrap().clone();
        let own = self.state.own_window(model.as_deref());
        let heard = self.state.reading.lock().unwrap().heard();
        let stored = if heard { None } else { grok_host::context(&self.state.store.root, &self.native_id()).filter(|(_, window)| *window > 0.0) };
        {
            let mut reading = self.state.reading.lock().unwrap();
            if let Some((tokens, window)) = stored { reading.stored(tokens, window, model.as_deref()); }
            reading.on(model.as_deref(), own);
            if let Some(usage) = reading.whole() { return Some(usage) }
        }
        let window = self.state.models.lock().unwrap().window(model.as_deref())?;
        if window == 0 { return None }
        let tokens = self.state.last_turn.lock().unwrap().as_ref().map(|turn| grok_transcript::context_tokens(turn.step));
        Some(json!({"tokens":tokens,"window":window,"percent":tokens.map(|tokens| ((tokens as f64 * 100.0) / window as f64).round() as i64)}))
    }
    fn usage(&self) -> Option<Value> { Some(self.state.usage()) }
    fn todos(&self) -> Vec<TodoItem> { self.state.todos.lock().unwrap().clone() }
    fn prompt_images(&self, images: &[InlineImage]) -> Result<(), String> {
        if images.is_empty() || self.state.images.load(Ordering::SeqCst) { Ok(()) } else { Err("This Grok build cannot take images".into()) }
    }
    fn prompt(&self, text: String, source: Option<&'static str>) { self.prompt_with_images(text, source, Vec::new()) }
    fn prompt_with_images(&self, text: String, _: Option<&'static str>, images: Vec<Value>) {
        let state = self.state.clone();
        tokio::spawn(async move {
            if !state.wait_ready().await {
                state.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:state.failed.lock().unwrap().clone().unwrap_or_else(|| "Grok is not ready".into()) });
                state.send(HarnessEvent::Settled);
                return;
            }
            let mut blocks = Vec::new();
            for image in &images {
                let mime = image.get("mimeType").and_then(Value::as_str).unwrap_or("");
                let data = match image.get("data").and_then(Value::as_str) {
                    Some(data) if !data.is_empty() => data.to_string(),
                    _ => match image.get("id").and_then(Value::as_str).and_then(awui_core::image_store::stored_image) {
                        Some(stored) => base64::Engine::encode(&base64::engine::general_purpose::STANDARD, stored.bytes),
                        None => {
                            state.send(HarnessEvent::Rejected { message: "an attached image is no longer stored".into() });
                            state.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:"an attached image is no longer stored".into() });
                            state.send(HarnessEvent::Settled);
                            return;
                        },
                    },
                };
                if !matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
                    state.send(HarnessEvent::Rejected { message: "an attached image is not a supported raster image".into() });
                    state.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:"an attached image is not a supported raster image".into() });
                    state.send(HarnessEvent::Settled);
                    return;
                }
                blocks.push(json!({"type":"image","mimeType":mime,"data":data}));
            }
            blocks.push(json!({"type":"text","text":text}));
            // This turn's generation. A `session/prompt` answer can land after the chat has
            // already accepted the next prompt; settling then would close that turn instead and
            // drop the rest of its answer.
            let generation = {
                let mut turn = state.turn_id.lock().unwrap();
                *turn += 1;
                *turn
            };
            state.turn_open.store(true, Ordering::SeqCst);
            state.assistant_open.store(false, Ordering::SeqCst);
            *state.step.lock().unwrap() = None;
            let result = state.client.call_with_timeout("session/prompt", json!({"sessionId":state.native_id.lock().unwrap().clone(),"prompt":blocks}), TURN_BOUND).await;
            match result {
                Ok(value) => {
                    // Only the turn that asked settles here: a later prompt owns the chat now.
                    if state.turn_id.lock().map(|turn| *turn).unwrap_or(0) != generation { return }
                    if value.get("stopReason").and_then(Value::as_str).is_some_and(|reason| reason != "end_turn" && reason != "cancelled") {
                        state.send(HarnessEvent::Notice { level:NoticeLevel::Warning, text:format!("the agent stopped: {}", value["stopReason"]) });
                    }
                    state.complete_turn();
                }
                Err(error) => {
                    if state.disposed.load(Ordering::SeqCst) || state.turn_id.lock().map(|turn| *turn).unwrap_or(0) != generation || !state.turn_open.load(Ordering::SeqCst) { return }
                    state.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:error });
                    state.complete_turn();
                }
            }
        });
    }
    fn stop(&self) {
        if !self.state.accepting.load(Ordering::SeqCst) { return }
        self.state.stopped_turn.store(*self.state.turn_id.lock().unwrap(), Ordering::SeqCst);
        let _ = self.state.client.write(&json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.native_id()}}));
        // Every open approval goes back cancelled on the wire before anything else moves.
        self.state.answer_all();
        let turn = self.state.turn_id.lock().map(|id| *id).unwrap_or(0);
        if !self.state.turn_open.load(Ordering::SeqCst) { return }
        let state = self.state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(ABORT_WAIT).await;
            if state.disposed.load(Ordering::SeqCst) || !state.turn_open.load(Ordering::SeqCst) { return }
            if state.turn_id.lock().map(|id| *id).unwrap_or(0) != turn { return }
            state.send(HarnessEvent::Notice { level:NoticeLevel::Warning, text:"Grok is still stopping; the chat is idle.".into() });
            state.complete_turn();
        });
    }
    fn respond(&self, id: &str, answer: Value) {
        let Some(permission) = self.state.permissions.lock().unwrap().remove(id) else { return };
        let chosen = answer.get("value").and_then(Value::as_str).and_then(|name| permission.options.get(name)).cloned();
        self.state.client.respond(&permission.wire, chosen.map_or_else(|| json!({"outcome":{"outcome":"cancelled"}}), |option| json!({"outcome":{"outcome":"selected","optionId":option}})));
    }
    fn set_config(&self, patch: &Value) -> bool {
        // A resumed chat is on screen while the agent still starts: a pick made then waits for it.
        let end = Instant::now() + READY;
        while !self.state.ready_done.load(Ordering::SeqCst) && Instant::now() < end { std::thread::sleep(Duration::from_millis(20)); }
        if !self.state.accepting.load(Ordering::SeqCst) { return false }
        let model = self.state.model.lock().unwrap().clone();
        let next = patch.get("model").and_then(Value::as_str).map(str::to_string).or_else(|| model.clone());
        // Checked against the model the level lands on, before either request: a refused level
        // must not leave the model already switched.
        if let Some(level) = patch.get("thinkingLevel").and_then(Value::as_str) {
            if !self.state.levels(next.as_deref()).iter().any(|known| known == level) { return false }
        }
        if let Some(model) = patch.get("model").and_then(Value::as_str) {
            let options = self.state.options.lock().unwrap();
            if !model_option(&options).is_some_and(|option| option.values.iter().any(|value| value == model)) { return false }
        }
        let session = self.state.native_id.lock().unwrap().clone();
        let client = self.state.client.clone();
        // Applied before returning, as the reference awaits its answers: a create's own snapshot and an
        // immediate read must show the model and level the person picked.
        if let Some(model) = patch.get("model").and_then(Value::as_str) {
            self.context(); // a resumed chat's figure is read under the model it ran on
            self.state.reading.lock().unwrap().on(Some(model), self.state.own_window(Some(model)));
            if let Err(error) = crate::jsonrpc::block_on(set_option_call(&self.state, &client, &session, "model", model)) {
                self.state.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:error });
                return false;
            }
        }
        if let Some(level) = patch.get("thinkingLevel").and_then(Value::as_str) {
            if let Err(error) = crate::jsonrpc::block_on(set_option_call(&self.state, &client, &session, "reasoning_effort", level)) {
                self.state.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:error });
                return false;
            }
        }
        true
    }
    fn refresh_models(&self) -> bool {
        // A listing child's initialize only: the config is re-emitted with what it states.
        let Some(raw) = self.adapter.fetch_models(&self.state.cwd) else { return false };
        let table = ModelTable::from_state(&raw);
        if table.models.is_empty() { return false }
        *self.state.models.lock().unwrap() = table.clone();
        // `table.current` is the account's default, not this chat's model: only the list is taken from it.
        self.state.set_config_value();
        if let Some(file) = self.adapter.cache_file() {
            if let Some(parent) = file.parent() { let _ = std::fs::create_dir_all(parent); }
            let _ = std::fs::write(file, raw.to_string());
        }
        if let Ok(mut cached) = self.adapter.models.lock() { *cached = Some((Instant::now(), table)); }
        true
    }
    fn dispose(&self) {
        if self.state.disposed.swap(true, Ordering::SeqCst) { return }
        self.state.answer_all();
        self.state.client.kill();
    }
}

async fn set_option_call(state: &GrokState, client: &Arc<Client>, session: &str, id: &str, value: &str) -> Result<(), String> {
    let result = client.call("session/set_config_option", json!({"sessionId":session,"configId":id,"value":value})).await?;
    let options = options_from(result.get("configOptions").unwrap_or(&Value::Null));
    if !options.is_empty() {
        *state.options.lock().unwrap() = options.clone();
        if let Some(model) = model_option(&options).map(|option| option.current.clone()).filter(|model| !model.is_empty()) { *state.model.lock().unwrap() = Some(model); }
        if let Some(level) = effort_option(&options).map(|option| option.current.clone()).filter(|level| !level.is_empty()) { *state.level.lock().unwrap() = Some(level); }
    } else if id == "model" { *state.model.lock().unwrap() = Some(value.to_string()); }
    else { *state.level.lock().unwrap() = Some(value.to_string()); }
    drop(options);
    state.set_config_value();
    Ok(())
}

struct BrokenChat { message: String, events: UnboundedSender<HarnessEvent> }
impl LiveChat for BrokenChat {
    fn native_id(&self) -> String { String::new() }
    fn prompt(&self, _: String, _: Option<&'static str>) { let _ = self.events.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:self.message.clone() }); let _ = self.events.send(HarnessEvent::Settled); }
    fn stop(&self) {}
}

impl Adapter for GrokAdapter {
    fn id(&self) -> &str { "grok" }
    fn display_name(&self) -> &str { "Grok" }
    fn capabilities(&self) -> Capabilities {
        // The page tools speak the native stdio render transport from this process, so the
        // capability follows the chat's own token pair, never a Node on PATH.
        let render = true;
        Capabilities {
            supports_steer:false, supports_follow_up:false, supports_thinking_level:true, supports_compact:false, supports_extensions:false,
            supports_interactive_requests:true, supports_rename:false, supports_model_selection:true, supports_fork:false, supports_branches:false,
            supports_read_only_open:false, read_only_harness:false, supports_account_selection:false, supports_handoff:false, supports_rewind:false,
            supports_html_render:render, supports_queue_edit:false, read_only_steering:false, supports_permission_mode:false, supports_thinking_default:false,
            supports_agent_selection:false, supports_resume_command:true, jobs_survive_restart:false, supports_project_folders:true, web_only:false,
        }
    }
    /// A load replays, but the store is still the record: a session it no longer holds is a 404,
    /// as the reference's `readTranscript` null was, not an empty chat behind a failed load.
    fn replays_on_open(&self) -> bool { false }
    fn status(&self) -> HarnessStatus {
        let mut status = HarnessStatus { id:"grok".into(), display_name:self.display_name().into(), base_id:None, available:true, version:None, version_detail:None, reason:None, warnings:Vec::new(), capabilities:self.capabilities(), overrides:serde_json::Map::new(), accent:"info".into() };
        status.overrides.insert("GROK_HOME".to_string(), json!(if self.child_env().iter().any(|(key, value)| key == "GROK_HOME" && !value.is_empty()) { "set" } else { "unset" }));
        let Ok((ok, stdout, _)) = self.execute(&["--version".into()], PROBE) else { status.available = false; status.reason = Some(NOT_INSTALLED.into()); return status };
        let line = stdout.trim().lines().next().unwrap_or("").trim().to_string();
        if !ok || line.is_empty() { status.available = false; status.reason = Some(NOT_INSTALLED.into()); return status }
        let version = line.strip_prefix("grok ").unwrap_or(&line).trim().to_string();
        status.version = (!version.is_empty()).then_some(version);
        status.version_detail = Some(line);
        status
    }
    fn project_catalog(&self, cwd: &Path) -> Option<Value> {
        let table = self.models_for(cwd)?;
        let current = table.current.clone().filter(|model| table.models.iter().any(|entry| entry.get("key").and_then(Value::as_str) == Some(model)));
        Some(json!({"models":table.models,"agents":[],"thinkingLevels":[],"defaultModel":current.map(|model| json!({"model":model,"thinkingLevel":null}))}))
    }
    fn forget_models(&self) {
        if let Ok(mut held) = self.models.lock() { *held = None; }
        if let Some(file) = self.cache_file() { let _ = std::fs::remove_file(file); }
    }
    fn default_model(&self, cwd: &Path) -> Option<Value> {
        let table = self.models_for(cwd)?;
        let current = table.current.clone().filter(|model| table.models.iter().any(|entry| entry.get("key").and_then(Value::as_str) == Some(model)))?;
        Some(json!({"model":current,"thinkingLevel":null}))
    }
    fn history(&self, cwd: &Path, native_id: &str) -> Vec<Value> { self.transcript_shared(cwd, native_id).map(|items| (*items).clone()).unwrap_or_default() }
    fn transcript_shared(&self, cwd: &Path, native_id: &str) -> Option<std::sync::Arc<Vec<Value>>> { self.store.transcript_shared(cwd, native_id).map(|(_, items)| items) }
    fn search_stamp(&self, cwd: &Path, native_id: &str) -> Option<String> {
        if self.store.host(cwd, native_id).is_some() {
            return crate::transcript_cache::stamp(&grok_host::host_root(&self.store.root).join(native_id).join("meta.json")).map(|(size, mtime)| format!("{size}:{mtime}"));
        }
        let dir = self.store.find(cwd, native_id)?;
        let (size, mtime) = crate::transcript_cache::stamp(&dir.join("updates.jsonl"))?;
        match crate::transcript_cache::stamp(&dir.join("summary.json")) {
            Some((summary_size, summary_mtime)) => Some(format!("{size}:{mtime}:{summary_size}:{summary_mtime}")),
            None => Some(format!("{size}:{mtime}")),
        }
    }
    fn stored_title(&self, cwd: &Path, native_id: &str) -> Option<String> {
        if let Some(meta) = self.store.host(cwd, native_id) { return meta.title }
        read_summary(&self.store.find(cwd, native_id)?)?.summary.generated_title
    }
    fn resume_command(&self, cwd: &Path, native_id: &str) -> Option<Vec<String>> { self.store.resume_command(cwd, native_id) }
    fn recent_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> { self.recent(roots, limit) }
    fn native_usage(&self, cwd: &Path, native_id: &str) -> Vec<UsageEntry> {
        self.store.usage_entries(cwd, native_id).unwrap_or_default().into_iter().map(|entry| UsageEntry {
            at: entry.get("at").and_then(Value::as_i64).unwrap_or(0),
            model: entry.get("model").and_then(Value::as_str).map(str::to_string),
            input: entry.get("input").and_then(Value::as_i64).unwrap_or(0),
            cached_input: entry.get("cachedInput").and_then(Value::as_i64).unwrap_or(0),
            cache_write: entry.get("cacheWrite").and_then(Value::as_i64).unwrap_or(0),
            output: entry.get("output").and_then(Value::as_i64).unwrap_or(0),
            cost: entry.get("cost").and_then(Value::as_f64),
        }).collect()
    }
    fn open(&self, resume: Option<&str>, cwd: &Path, options: OpenChat) -> (Box<dyn LiveChat>, UnboundedReceiver<HarnessEvent>) {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        // The tokens ride the session's `mcpServers`, never this child's own environment.
        let mut args = self.argv();
        if !options.read_only && options.permission_mode.as_deref() == Some("yolo") {
            args.insert(args.len()-1, "--always-approve".into());
        }
        let Ok((client, updates)) = Client::spawn_with_env(&self.command, &args, cwd, &self.child_env()) else {
            let message = format!("Grok could not start: check `{}` is installed and its login works.", self.command);
            let _ = events.send(HarnessEvent::Fatal { message: message.clone() });
            return (Box::new(BrokenChat { message, events }), rx);
        };
        // Seed what the file already knows before the child starts: its load replay is ignored.
        let seed = resume.and_then(|id| self.store.folds(cwd, id)).map(|folds| {
            let (usage, _, last) = grok_transcript::usage_from_folds(&folds);
            let todos = folds.iter().rev().find_map(|fold| match fold { GrokFold::Todos { todos, .. } => Some(todos.clone()), _ => None }).unwrap_or_default();
            let context = folds.iter().rev().find_map(|fold| match fold { GrokFold::Context { used, size } => Some((*used, *size)), _ => None });
            let mut book = GrokSubagentBook::default();
            for fold in &folds { book.ingest(fold); }
            Seed { usage:Some(usage), last, todos, context, subagents:book }
        });
        let state = Arc::new(GrokState {
            client, events, cwd:cwd.to_path_buf(), store:self.store.clone(), native_id:Mutex::new(resume.unwrap_or_default().into()),
            accepting:AtomicBool::new(false), ready:Notify::new(), ready_done:AtomicBool::new(false), ready_signal:Mutex::new(None), failed:Mutex::new(None), disposed:AtomicBool::new(false), images:AtomicBool::new(false),
            stopped_turn:Default::default(), prompts:Default::default(), ended_jobs:Default::default(), turn_open:AtomicBool::new(false), turn_id:Mutex::new(0), assistant_open:AtomicBool::new(false), step:Mutex::new(None), replay:Mutex::new(Vec::new()), early_requests:Mutex::new(Vec::new()), tools:Mutex::new(HashMap::new()), kinds:Mutex::new(HashMap::new()), open_tools:Mutex::new(BTreeSet::new()),
            subagents:Mutex::new(GrokSubagentBook::default()), permissions:Mutex::new(HashMap::new()), seen_wire:Mutex::new(BTreeSet::new()),
            options:Mutex::new(HashMap::new()), models:Mutex::new(ModelTable::default()), model:Mutex::new(None), level:Mutex::new(None),
            config:Mutex::new(json!({"model":null,"thinkingLevel":null,"models":[],"thinkingLevels":[]})), todos:Mutex::new(Vec::new()),
            usage:Mutex::new(HarnessUsage { cost:Some(0.0), ..HarnessUsage::default() }), unpriced:AtomicBool::new(false), last_turn:Mutex::new(None), reading:Mutex::default(),
        });
        if let Some(seed) = seed {
            if let Some(usage) = seed.usage { state.unpriced.store(usage.cost.is_none(), Ordering::SeqCst); *state.usage.lock().unwrap() = usage.clone(); }
            *state.last_turn.lock().unwrap() = seed.last;
            *state.todos.lock().unwrap() = seed.todos;
            if let Some((used, size)) = seed.context { state.reading.lock().unwrap().report(used, size, None); }
            *state.subagents.lock().unwrap() = seed.subagents;
        }
        let folding = state.clone();
        state.client.fold_frames(move |event| {
            let native = folding.native_id.lock().unwrap().clone();
            match event {
                In::Notify { method, params } if method == "session/update" || method == "_x.ai/session/update" => {
                    let outer = params.get("sessionId").and_then(Value::as_str).unwrap_or("");
                    if outer.is_empty() || outer == native || !folding.accepting.load(Ordering::SeqCst) {
                        if let Some(update) = grok_transcript::update_of(&json!({"method":method,"params":&params})) { folding.on_update(update, prompt_of(&params, update)); }
                    }
                }
                In::Request { id, method, params } if method == "session/request_permission" => permission(&folding,id,&params),
                In::Request { id, method, .. } => folding.client.refuse(&id,&method),
                _ => {}
            }
        });
        let tool_env = options.tool_env.unwrap_or_default();
        // An ordinary open's first snapshot is the session's real defaults; a deferred resume
        // already shows the file's transcript and lets the handshake happen behind it.
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        *state.ready_signal.lock().unwrap() = Some(ready_tx);
        tokio::spawn(drive(self.clone(), state.clone(), updates, cwd.to_path_buf(), tool_env, resume.map(str::to_string)));
        if !options.deferred {
            // The asynchronous handshake must not be starved by its own readiness wait.
            let _ = tokio::task::block_in_place(|| ready_rx.recv_timeout(READY));
        }
        (Box::new(GrokChat { state, adapter: self.clone() }), rx)
    }
}

/// The prompt an update belongs to, by Grok's own id: on the update itself, or in its frame's `_meta`.
fn prompt_of<'a>(params: &'a Value, update: &'a Value) -> Option<&'a str> {
    update.get("prompt_id").or_else(|| params.pointer("/_meta/promptId")).and_then(Value::as_str)
}

/// Run one handshake call while taking the agent's early frames off the same channel. A load's
/// replay arrives before its answer; the answer names no id, so the native id is the requested one.
async fn buffered_call(state: &GrokState, updates: &mut UnboundedReceiver<In>, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
    let call = state.client.call_with_timeout(method, params, timeout);
    tokio::pin!(call);
    loop {
        tokio::select! {
            result = &mut call => return result,
            incoming = updates.recv() => {
                let Some(incoming) = incoming else { return Err("grok stopped during the handshake".into()) };
                match incoming {
                    In::Notify { method, params } => {
                        if let Some(update) = grok_transcript::update_of(&json!({"method":method,"params":&params})) { state.on_update(update, prompt_of(&params, update)); }
                    }
                    In::Request { id, method, params } => {
                        // Early permission cards may belong to startup work. Hold the wire request,
                        // not an implicit approval, until the session is fully identified.
                        if state.early_requests.lock().unwrap().len() < 64 { state.early_requests.lock().unwrap().push(In::Request { id, method, params }); }
                    }
                }
            }
        }
    }
}

async fn drive(adapter: GrokAdapter, state: Arc<GrokState>, mut updates: UnboundedReceiver<In>, cwd: PathBuf, tool_env: Vec<(String, String)>, resume: Option<String>) {
    let init = match buffered_call(&state, &mut updates, "initialize", init_params(), READY).await {
        Ok(init) => init,
        Err(error) => { state.ready_now(Some(state.client.explained(&format!("Grok did not answer initialize: {error}")))); return }
    };
    // Grok states `promptCapabilities` at the top level of initialize, not under agentCapabilities.
    let images = init.get("promptCapabilities").and_then(|caps| caps.get("image")).and_then(Value::as_bool) == Some(true)
        || crate::acp::probe_from(&init).image;
    state.images.store(images, Ordering::SeqCst);
    let table = ModelTable::from_state(model_state(&init));
    if !table.models.is_empty() { *state.models.lock().unwrap() = table; }
    // Grok resumes through `session/load` alone: its load answer names no id (the requested one
    // is the session's), and native history comes from the store, never from generic ACP replay.
    // A load the CLI refuses is a reason, not a silent second session.
    let servers = adapter.mcp_servers(&tool_env);
    let mut params = json!({"cwd":cwd.to_string_lossy(),"mcpServers":servers});
    let method = if resume.is_some() { params["sessionId"] = json!(resume.clone().unwrap_or_default()); "session/load" } else { "session/new" };
    let result = match buffered_call(&state, &mut updates, method, params, READY).await {
        Ok(result) => result,
        Err(error) => { state.ready_now(Some(state.client.explained(&format!("Grok started no session: {error}")))); return }
    };
    let native = resume.clone().or_else(|| result.get("sessionId").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
    if !grok_transcript::is_session_id(&native) { state.ready_now(Some("Grok did not name a session".into())); return }
    *state.native_id.lock().unwrap() = native.clone();
    let table = ModelTable::from_state(result.get("models").unwrap_or(&Value::Null));
    if !table.models.is_empty() { *state.models.lock().unwrap() = table.clone(); }
    let options = options_from(result.get("configOptions").unwrap_or(&Value::Null));
    let model = model_option(&options).map(|option| option.current.clone()).filter(|model| !model.is_empty()).or(table.current.clone());
    let level = effort_option(&options).map(|option| option.current.clone()).filter(|level| !level.is_empty());
    *state.model.lock().unwrap() = model;
    *state.level.lock().unwrap() = level;
    *state.options.lock().unwrap() = options;
    state.accepting.store(true, Ordering::SeqCst);
    state.send(HarnessEvent::Session { native_id:native.clone() });
    state.set_config_value();
    // A resumed chat has no prompt result to carry its first durable usage read, and its deferred
    // open is not idle until this handshake lands. Empty text: the seeded rows stay.
    if resume.is_some() {
        state.send(HarnessEvent::AssistantEnd { text:String::new(), thinking:String::new(), error:None, usage:None });
        state.send(HarnessEvent::Ready);
    }
    state.ready_now(None);
    // Frames taken before the answer are the load's replay (`Chats` already seeded the store's
    // history, so replaying them would double the turn and its usage). A new session's own
    // updates are applied as they stand.
    let buffered = std::mem::take(&mut *state.replay.lock().unwrap());
    if resume.is_none() {
        for fold in buffered { if !matches!(fold, GrokFold::Ignore | GrokFold::User { .. }) { state.apply(fold, None); } }
    }
    for request in std::mem::take(&mut *state.early_requests.lock().unwrap()) {
        if let In::Request { id, method, params } = request {
            if method == "session/request_permission" { permission(&state,id,&params); } else { state.client.refuse(&id,&method); }
        }
    }
    loop {
        let Some(incoming) = updates.recv().await else { break };
        match incoming {
            In::Notify { method, params } if method == "session/update" || method == "_x.ai/session/update" => {
                // The synchronous reader already folded this update in wire order.
                let _ = (method, params);
            }
            In::Notify { method, params } if method == "_x.ai/session/setup" || method == "_x.ai/mcp/servers_updated" => { let _ = (method, params); }
            In::Request { id, method, params } if method == "session/request_permission" => { let _ = (id, method, params); },
            In::Request { id, method, .. } => state.client.refuse(&id, &method),
            _ => {}
        }
    }
    if !state.disposed.load(Ordering::SeqCst) {
        state.answer_all();
        let error = state.client.explained("Grok stopped unexpectedly");
        if state.turn_open.load(Ordering::SeqCst) { state.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:error.clone() }); state.complete_turn(); }
        state.send(HarnessEvent::Fatal { message:error });
    }
}

fn permission(state: &GrokState, wire: Value, params: &Value) {
    let key = wire.to_string();
    if !state.seen_wire.lock().unwrap().insert(key.clone()) { return }
    let mut options = Vec::new();
    let mut map = HashMap::new();
    for option in params.get("options").and_then(Value::as_array).into_iter().flatten().filter(|option| option.is_object()).take(16) {
        let option_id = option.get("optionId").and_then(Value::as_str).unwrap_or("");
        if option_id.is_empty() { continue }
        let name = option.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or(option_id);
        let name = one_line(name, 200);
        map.insert(name.clone(), option_id.to_string());
        options.push(name);
    }
    if options.is_empty() { state.client.respond(&wire, json!({"outcome":{"outcome":"cancelled"}})); return }
    let call = params.get("toolCall").unwrap_or(&Value::Null);
    let call_id = call.get("toolCallId").and_then(Value::as_str).unwrap_or("");
    let known = state.tools.lock().unwrap().get(call_id).cloned();
    let title = call.get("title").and_then(Value::as_str).map(str::to_string).filter(|title| !title.is_empty())
        .or_else(|| known.as_ref().map(|(name, _)| name.clone())).unwrap_or_else(|| "Allow this?".into());
    let raw = known.map(|(_, args)| args).or_else(|| call.get("rawInput").cloned()).unwrap_or_else(|| json!({}));
    let message = (!raw.is_null()).then(|| one_line(&raw.to_string(), 500));
    let request_id = format!("perm:{key}");
    state.permissions.lock().unwrap().insert(request_id.clone(), Permission { wire, options:map });
    state.send(HarnessEvent::Request(InteractionRequest { id:request_id, kind:"select".into(), title, message, options:Some(options), option_details:None, secret:None, created_at:now() }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const ID:&str="55555555-5555-4555-8555-555555555555";
    fn plant(dir:&Path,cwd:&Path,id:&str,updates:&[Value],title:Option<&str>){
        let target=dir.join("sessions").join(grok_transcript::encoded_cwd(cwd)).join(id);
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("summary.json"),serde_json::to_vec_pretty(&json!({"info":{"id":id,"cwd":cwd.to_string_lossy()},"generated_title":title,"created_at":"2026-12-05T00:00:00Z","updated_at":"2026-12-05T10:00:00Z","num_messages":updates.len()})).unwrap()).unwrap();
        let text=updates.iter().map(|update|json!({"timestamp":1792245548,"method":"session/update","params":{"update":update}}).to_string()).collect::<Vec<_>>().join("\n");
        std::fs::write(target.join("updates.jsonl"),if text.is_empty(){String::new()}else{format!("{text}\n")}).unwrap();
    }
    #[test]fn native_transcripts_are_confined_to_their_project(){
        let scratch=crate::testing::Scratch::new("grok-native");let project=scratch.path.join("project");std::fs::create_dir_all(&project).unwrap();
        plant(&scratch.path.clone(),&project,ID,&[json!({"sessionUpdate":"user_message_chunk","content":[{"type":"text","text":"hi"}]}),json!({"sessionUpdate":"agent_message_chunk","content":[{"type":"text","text":"hello"}]}),json!({"sessionUpdate":"turn_completed","usage":{"inputTokens":10,"outputTokens":12,"cachedReadTokens":100,"cacheCreationTokens":2,"costUsdTicks":100000000}})],None);
        let store=GrokStore::new(scratch.path.clone());
        assert_eq!(store.transcript(&project,ID).unwrap().1.iter().map(|item|item["kind"].as_str().unwrap()).collect::<Vec<_>>(),["user","assistant"]);
        assert_eq!(store.usage(&project,ID).unwrap().cost,Some(0.01));
        assert_eq!(store.recent(10)[0].title,"hi");
        let log=store.find(&project,ID).unwrap().join("updates.jsonl");
        let loaded=json!({"timestamp":1797939861,"method":"_x.ai/session/update","params":{"update":{"sessionUpdate":"memory_dream_completed","result":"cancelled"}}});
        std::fs::write(&log,format!("{}{loaded}\n",std::fs::read_to_string(&log).unwrap())).unwrap();
        assert_eq!(store.recent(10)[0].updated_at,Some(1792245548000),"loading a session is not talking in it");
        assert!(store.transcript(&scratch.path,ID).is_none());
        assert!(store.transcript(&project,"../../etc/passwd").is_none());
        assert_eq!(store.resume_command(&project,ID).unwrap(),["grok","--resume",ID]);
        let previous=store.transcript(&project,ID).unwrap().1.len();
        plant(&scratch.path.clone(),&project,ID,&[json!({"sessionUpdate":"user_message_chunk","content":[{"type":"text","text":"hi"}]})],Some("Named session"));
        assert_eq!(store.transcript(&project,ID).unwrap().0.as_deref(),Some("Named session"));
        assert!(previous>0,"the fixture is not rewritten by GrokStore");
    }
    #[test]fn an_empty_session_keeps_the_date_it_was_started(){
        let scratch=crate::testing::Scratch::new("grok-empty");let project=scratch.path.join("project");std::fs::create_dir_all(&project).unwrap();
        plant(&scratch.path.clone(),&project,ID,&[],None);
        let rows=GrokStore::new(scratch.path.clone()).recent(10);
        assert_eq!((rows[0].title.as_str(),rows[0].updated_at),("New chat",crate::claude_sessions::rfc3339_ms("2026-12-05T00:00:00Z")),"opening it rewrote only updated_at");
    }
    #[test]fn a_sibling_cwd_marker_and_parent_owned_subagent_are_read(){
        let scratch=crate::testing::Scratch::new("grok-children");let project=scratch.path.join("project");std::fs::create_dir_all(&project).unwrap();
        let group="a-very-long-slug-and-hash";
        std::fs::create_dir_all(scratch.path.join("sessions").join(group)).unwrap();
        std::fs::write(scratch.path.join("sessions").join(group).join(".cwd"),format!("{}\n",project.to_string_lossy())).unwrap();
        let dir=scratch.path.join("sessions").join(group).join(ID);std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("summary.json"),json!({"info":{"id":ID,"cwd":project.to_string_lossy()},"generated_title":null}).to_string()).unwrap();
        std::fs::write(dir.join("updates.jsonl"),json!({"timestamp":1792245548,"method":"session/update","params":{"update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"hello"}}}}).to_string()+"\n").unwrap();
        let other="33333333-3333-4333-8333-333333333333";
        std::fs::create_dir_all(scratch.path.join("other-project")).unwrap();
        plant(&scratch.path.clone(),&scratch.path.join("other-project"),other,&[],None);
        let store=GrokStore::new(scratch.path.clone());
        assert_eq!(store.recent(10).len(),2);
        assert_eq!(store.transcript(&project,ID).unwrap().1.len(),1);
        assert!(store.transcript(&project,other).is_none());
        let child="11111111-1111-4111-8111-111111111111";
        std::fs::create_dir_all(dir.join("subagents").join(child)).unwrap();
        std::fs::write(dir.join("subagents").join(child).join("meta.json"),json!({"parent_session_id":ID,"child_session_id":child}).to_string()).unwrap();
        let child_dir=scratch.path.join("sessions").join(grok_transcript::encoded_cwd(&project)).join(child);std::fs::create_dir_all(&child_dir).unwrap();
        std::fs::write(child_dir.join("summary.json"),json!({"info":{"id":child,"cwd":project.to_string_lossy()}}).to_string()).unwrap();
        std::fs::write(child_dir.join("updates.jsonl"),json!({"timestamp":1792245548,"method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"pong"}}}}).to_string()).unwrap();
        assert_eq!(store.subagent_transcript(&project,ID,child).unwrap()[0]["text"],"pong");
        assert!(store.subagent_transcript(&project,other,child).is_none());
        assert!(store.subagent_transcript(&project,ID,"33333333-3333-4333-8333-333333333333").is_none());
    }
}

#[cfg(test)]
mod live {
    use super::*;
    use std::sync::Mutex;

    struct Scene {
        _scratch: crate::testing::Scratch,
        adapter: GrokAdapter,
        state: PathBuf,
        chats: crate::chats::Chats,
        opened: Mutex<Vec<Arc<crate::chats::Chat>>>,
        workspace: awui_core::workspaces::WorkspaceInfo,
    }
    impl Scene {
        fn new() -> Self {
            let scratch = crate::testing::Scratch::new("grok-live");
            let state = scratch.path.join("protocol.json");
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-grok.mjs");
            assert!(fixture.is_file());
            #[cfg(unix)] {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755));
            }
            let agent = scratch.path.join("home/.grok");
            let env = EnvMap(vec![
                ("GROK_HOME".into(), agent.to_string_lossy().into_owned()),
                ("FAKE_GROK_HOME".into(), agent.to_string_lossy().into_owned()),
                ("FAKE_GROK_STATE".into(), state.to_string_lossy().into_owned()),
            ]);
            let adapter = GrokAdapter::new(scratch.path.join("home"), fixture.to_string_lossy().into_owned(), vec![], env, scratch.path.join("state"));
            std::fs::create_dir_all(scratch.path.join("home")).unwrap();
            let workspace = awui_core::workspaces::WorkspaceInfo { id:"w".into(), path:scratch.path.join("project").to_string_lossy().into_owned(), name:"project".into(), direnv:None };
            std::fs::create_dir_all(&workspace.path).unwrap();
            Self { adapter, state, chats:crate::chats::Chats::new(), opened:Mutex::new(Vec::new()), workspace, _scratch:scratch }
        }
        fn path(&self) -> &Path { Path::new(&self.workspace.path) }
        fn store(&self) -> GrokStore { GrokStore::new(self.adapter.agent()) }
        fn open(&self) -> Arc<crate::chats::Chat> {
            let chat = self.chats.create(&self.adapter, self.workspace.clone());
            self.opened.lock().unwrap().push(chat.clone());
            chat
        }
        fn resume(&self, id: &str) -> Arc<crate::chats::Chat> {
            let chat = self.chats.create_with(&self.adapter, self.workspace.clone(), Some(id), self.adapter.history(self.path(), id));
            self.opened.lock().unwrap().push(chat.clone());
            chat
        }
        /// Wait for this prompt's answer. A tool boundary can leave a partial assistant row
        /// with the same prefix, and a resumed chat carries older assistant rows.
        async fn prompt(&self, chat: &Arc<crate::chats::Chat>, text: &str) {
            let answer = format!("grok says {text}");
            let previous_items = chat.items().len();
            chat.send(text);
            self.wait(|| {
                if chat.status() != crate::chats::Status::Idle { return false }
                // A tool boundary may split the visible answer into `"grok says "` and the
                // remainder; joining only the new turn's assistant rows checks both halves
                // without confusing a resumed chat's older answer with this prompt's.
                chat.items().into_iter().skip(previous_items)
                    .filter(|item| item["kind"] == "assistant")
                    .filter_map(|item| item["text"].as_str().map(str::to_string))
                    .collect::<Vec<_>>().concat().contains(&answer)
            }, 8).await;
        }
        async fn wait(&self, done: impl Fn() -> bool, secs: u64) {
            let end = Instant::now() + Duration::from_secs(secs);
            while !done() && Instant::now() < end { tokio::time::sleep(Duration::from_millis(10)).await; }
            if !done() { eprintln!("Grok failure: items {:?}; fixture: {}", self.opened.lock().unwrap().iter().map(|chat| chat.items()).collect::<Vec<_>>(), std::fs::read_to_string(&self.state).unwrap_or_default()); }
            assert!(done(), "scene did not settle");
        }
        fn record(&self, key: &str) -> Vec<Value> {
            std::fs::read(&self.state).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).and_then(|value| value.get(key).and_then(Value::as_array).cloned()).unwrap_or_default()
        }
        fn assistants(chat: &Arc<crate::chats::Chat>) -> Vec<Value> { chat.items().into_iter().filter(|item| item["kind"] == "assistant").collect() }
    }
    /// A raw session: prompt it and hand back every event until it settles.
    async fn collect_with(adapter: &GrokAdapter, scene: &Scene, resume: Option<&str>, text: &str, options: OpenChat) -> Vec<HarnessEvent> {
        let (live, mut events) = adapter.open(resume, scene.path(), options);
        let end = Instant::now() + Duration::from_secs(8);
        let mut ready = false;
        while Instant::now() < end && !ready {
            match events.try_recv() {
                Ok(HarnessEvent::Session { .. }) => ready = true,
                Ok(HarnessEvent::Fatal { message }) => panic!("{message}"),
                Ok(_) => {}
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => tokio::time::sleep(Duration::from_millis(10)).await,
                Err(_) => panic!("grok closed"),
            }
        }
        assert!(ready, "grok did not open");
        live.prompt(text.to_string(), None);
        let mut seen = Vec::new();
        while Instant::now() < end {
            match events.try_recv() {
                Ok(event) => {
                    let settled = matches!(event, HarnessEvent::Settled | HarnessEvent::Fatal { .. });
                    seen.push(event);
                    if settled { break }
                }
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => tokio::time::sleep(Duration::from_millis(10)).await,
                Err(_) => break,
            }
        }
        live.dispose();
        seen
    }
    async fn collect(adapter: &GrokAdapter, scene: &Scene, resume: Option<&str>, text: &str) -> Vec<HarnessEvent> {
        collect_with(adapter, scene, resume, text, OpenChat::default()).await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_background_command_is_a_job_and_its_end_one_line_that_starts_the_next_turn() {
        let scene = Scene::new();
        let chat = scene.open();
        crate::testing::run_background_job(&chat, true).await;
        let id = chat.session_id().unwrap();
        crate::testing::expect_ended_job(&scene.adapter.history(scene.path(), id.trim_start_matches("grok:")), true);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn discovery_reports_the_version_and_a_missing_cli() {
        let scene = Scene::new();
        let status = scene.adapter.status();
        assert!(status.available, "{status:?}");
        assert_eq!(status.version.as_deref(), Some("1.0.62"));
        assert_eq!(status.overrides.get("GROK_HOME"), Some(&json!("set")));
        let missing = GrokAdapter::new(scene._scratch.path.clone(), scene._scratch.path.join("no-such-grok").to_string_lossy().into_owned(), vec![], scene.adapter.env.clone(), scene.adapter.state_dir.clone());
        let missing = missing.status();
        assert!(!missing.available);
        assert!(missing.reason.unwrap().contains("not installed"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_model_list_read_once_survives_its_child() {
        let scene = Scene::new();
        let catalog = scene.adapter.project_catalog(scene.path()).unwrap();
        assert_eq!(catalog["models"].as_array().unwrap().len(), 2);
        assert!(scene.adapter.cache_file().unwrap().is_file());
        // A dead command still answers the start screen from the cache, and spawns nothing.
        let dead = GrokAdapter::new(scene.adapter.home.clone(), scene.adapter.command.clone(), vec![], scene.adapter.env.clone(), scene.adapter.state_dir.clone());
        dead.models.lock().unwrap().take();
        std::fs::write(scene.adapter.state_dir.join("grok-models.json"), scene.adapter.fetch_models(scene.path()).unwrap().to_string()).unwrap();
        let again = GrokAdapter::new(scene.adapter.home.clone(), scene._scratch.path.join("gone").to_string_lossy().into_owned(), vec![], scene.adapter.env.clone(), scene.adapter.state_dir.clone());
        assert_eq!(again.project_catalog(scene.path()).unwrap()["models"].as_array().unwrap().len(), 2);
        assert_eq!(again.default_model(scene.path()).unwrap()["model"], "grok-4.7");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_child_that_dies_in_the_handshake_fails_clarly() {
        let scene = Scene::new();
        let broken = scene._scratch.path.join("dies.mjs");
        std::fs::write(&broken, "process.exit(3)\n").unwrap();
        let dead = GrokAdapter::new(scene._scratch.path.clone(), "node".into(), vec![broken.to_string_lossy().into_owned()], scene.adapter.env.clone(), scene.adapter.state_dir.clone());
        let (live, mut events) = dead.open(None, scene.path(), OpenChat::default());
        let end = Instant::now() + Duration::from_secs(10);
        let mut failure = None;
        while Instant::now() < end && failure.is_none() {
            match events.try_recv() {
                Ok(HarnessEvent::Fatal { message }) => failure = Some(message),
                Ok(_) => {}
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => tokio::time::sleep(Duration::from_millis(10)).await,
                Err(_) => break,
            }
        }
        let message = failure.expect("a fatal frame");
        assert!(message.contains("initialize"), "{message}");
        assert!(live.native_id().is_empty());
        // A prompt on it says the same and settles instead of waiting forever.
        live.prompt("hello".into(), None);
        let end = Instant::now() + Duration::from_secs(3);
        let mut settled = false;
        while Instant::now() < end && !settled {
            if matches!(events.try_recv(), Ok(HarnessEvent::Settled)) { settled = true } else { tokio::time::sleep(Duration::from_millis(10)).await }
        }
        assert!(settled, "a dead child settles its prompt");
        live.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn models_come_from_initialize_alone() {
        let scene = Scene::new();
        let catalog = scene.adapter.project_catalog(scene.path()).unwrap();
        assert_eq!(catalog["models"].as_array().unwrap().iter().map(|model| model["key"].as_str().unwrap()).collect::<Vec<_>>(), ["grok-4.7", "grok-4.5"]);
        assert_eq!(catalog["defaultModel"], json!({"model":"grok-4.7","thinkingLevel":null}));
        assert_eq!(scene.adapter.default_model(scene.path()).unwrap()["model"], "grok-4.7");
        // A listing child opens no session: Grok would leave a session directory behind.
        assert!(!scene.adapter.agent().join("sessions").exists());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_turn_streams_counts_tokens_and_reports_the_window() {
        let scene = Scene::new();
        let chat = scene.open();
        assert_eq!(chat.snapshot()["config"]["model"], "grok-4.7");
        assert_eq!(chat.snapshot()["config"]["thinkingLevel"], "high");
        assert_eq!(chat.snapshot()["config"]["models"].as_array().unwrap().len(), 2);
        scene.prompt(&chat, "hello there").await;
        assert_eq!(chat.items().iter().map(|item| item["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["user", "assistant"]);
        assert_eq!(chat.items()[1]["streaming"], false);
        assert_eq!(chat.snapshot()["usage"]["turns"], 1);
        assert_eq!(chat.snapshot()["usage"]["cost"], 0.01);
        assert_eq!(chat.snapshot()["context"], json!({"tokens":112,"window":256000,"percent":0}));
        assert_eq!(scene.record("prompts"), vec![json!("hello there")]);
        let id = chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        assert_eq!(scene.adapter.native_usage(scene.path(), &id)[0].input, 10);
        assert_eq!(scene.adapter.recent_sessions(&[scene.path().to_path_buf()], 10).len(), 1);
        // A workspace root holds its projects' sessions too, not only those started in the root itself.
        assert_eq!(scene.adapter.recent_sessions(&[scene.path().parent().unwrap().to_path_buf()], 10).len(), 1);
        assert_eq!(scene.adapter.resume_command(scene.path(), &id).unwrap(), vec!["grok", "--resume", id.as_str()]);
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_echo_is_never_a_second_prompt_row() {
        let scene = Scene::new();
        let chat = scene.open();
        scene.prompt(&chat, "noecho please").await;
        assert_eq!(chat.items().iter().filter(|item| item["kind"] == "user").count(), 1);
        scene.prompt(&chat, "hello there").await;
        let users = chat.items().into_iter().filter(|item| item["kind"] == "user").map(|item| item["text"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
        assert_eq!(users, ["noecho please", "hello there"]);
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn turn_completed_settles_even_when_the_prompt_answer_is_late() {
        let scene = Scene::new();
        let chat = scene.open();
        chat.send("unanswered");
        scene.wait(|| chat.status() == crate::chats::Status::Idle && Scene::assistants(&chat).iter().any(|item| item["text"] == "done but unanswered"), 1).await;
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_late_prompt_answer_never_settles_the_turn_that_followed_it() {
        let scene = Scene::new();
        let chat = scene.open();
        // This turn ends on the wire at once; its own prompt answer is held back three seconds.
        chat.send("unanswered");
        scene.wait(|| chat.status() == crate::chats::Status::Idle && Scene::assistants(&chat).iter().any(|item| item["text"] == "done but unanswered"), 8).await;
        // The next turn is open on an approval when that stale answer lands; it must not settle it.
        chat.send("ask to make a file");
        scene.wait(|| chat.pending_requests().len() == 1, 5).await;
        tokio::time::sleep(Duration::from_millis(3200)).await;
        assert_eq!(chat.status(), crate::chats::Status::Running, "the first turn's late answer settled the second turn");
        let pending = chat.pending_requests()[0].clone();
        chat.answer(pending["id"].as_str().unwrap(), json!({"kind":"select","value":"Allow once"}), None).unwrap();
        scene.wait(|| chat.status() == crate::chats::Status::Idle && Scene::assistants(&chat).iter().any(|item| item["text"].as_str().is_some_and(|text| text.contains("grok says ask to make a file"))), 8).await;
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_turns_late_end_never_closes_the_one_sent_after_it() {
        let scene = Scene::new();
        let chat = scene.open();
        chat.send("slow lateend, a long one that is stopped");
        scene.wait(|| !Scene::assistants(&chat).is_empty(), 5).await;
        chat.abort();
        scene.wait(|| chat.status() == crate::chats::Status::Idle, 5).await;
        // The stand-in reports the stopped turn's end 100 ms after answering its prompt: in the middle of this one.
        scene.prompt(&chat, "slow but this one runs to its end, well past the late report").await;
        assert_eq!(Scene::assistants(&chat).last().unwrap()["text"], "grok says slow but this one runs to its end, well past the late report");
        assert_eq!(chat.snapshot()["usage"]["turns"], 0, "a stopped turn has no usage to count");
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_thought_is_a_thinking_delta_before_the_answer() {
        let scene = Scene::new();
        let events = collect(&scene.adapter, &scene, None, "think about it").await;
        let thinking = events.iter().filter_map(|event| match event { HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta } => Some(delta.as_str()), _ => None }).collect::<Vec<_>>().join("");
        assert_eq!(thinking, "hmm");
        let text = events.iter().filter_map(|event| match event { HarnessEvent::AssistantDelta { field: DeltaField::Text, delta } => Some(delta.as_str()), _ => None }).collect::<Vec<_>>().join("");
        assert_eq!(text, "grok says think about it");
        assert!(events.iter().any(|event| matches!(event, HarnessEvent::Settled)));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn tools_thoughts_and_diffs_reach_the_rows() {
        let scene = Scene::new();
        let chat = scene.open();
        scene.prompt(&chat, "use the tool").await;
        let tool = chat.items().into_iter().find(|item| item["kind"] == "tool").unwrap();
        assert_eq!((tool["name"].as_str(), tool["category"].as_str(), tool["output"].as_str()), (Some("read_file"), Some("read"), Some("file.txt")));
        scene.prompt(&chat, "think about it").await;
        assert_eq!(Scene::assistants(&chat).last().unwrap()["thinking"], "hmm");
        scene.prompt(&chat, "diff the file").await;
        let tool = chat.items().into_iter().rev().find(|item| item["kind"] == "tool").unwrap();
        assert_eq!(tool["diffStat"], json!({"added":1,"removed":1}));
        assert!(tool["diff"]["lines"].as_array().unwrap().iter().any(|line| line["kind"] == "add" && line["text"] == "b"));
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn permission_cards_use_groks_own_words_and_answers() {
        let scene = Scene::new();
        let chat = scene.open();
        chat.send("ask to make a file");
        scene.wait(|| chat.pending_requests().len() == 1, 3).await;
        let pending = chat.pending_requests()[0].clone();
        assert_eq!(pending["title"], "Bash");
        assert_eq!(pending["options"], json!(["Allow once", "Always allow", "Reject"]));
        assert!(pending["message"].as_str().is_some_and(|text| text.contains("touch made.txt")));
        chat.answer(pending["id"].as_str().unwrap(), json!({"kind":"select","value":"Allow once"}), None).unwrap();
        scene.wait(|| chat.status() == crate::chats::Status::Idle, 5).await;
        assert_eq!(scene.record("permissions")[0], json!({"outcome":"selected","optionId":"allow-once"}));
        assert_eq!(chat.items().iter().filter(|item| item["kind"] == "tool").last().unwrap()["output"], "made");

        chat.send("ask to make a file");
        scene.wait(|| chat.pending_requests().len() == 1, 3).await;
        let id = chat.pending_requests()[0]["id"].as_str().unwrap().to_string();
        chat.answer(&id, json!({"kind":"select","value":"Reject"}), None).unwrap();
        scene.wait(|| chat.status() == crate::chats::Status::Idle, 5).await;
        assert_eq!(scene.record("permissions")[1], json!({"outcome":"selected","optionId":"reject-once"}));
        assert_eq!(chat.items().iter().filter(|item| item["kind"] == "tool").last().unwrap()["status"], "error");
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn stop_sends_groks_cancel_and_settles_the_chat() {
        let scene = Scene::new();
        let chat = scene.open();
        chat.send("slow please");
        scene.wait(|| Scene::assistants(&chat).iter().any(|item| item["text"].as_str().is_some_and(|text| !text.is_empty())), 5).await;
        chat.abort();
        scene.wait(|| chat.status() == crate::chats::Status::Idle, 3).await;
        scene.wait(|| scene.record("cancels").len() == 1, 3).await;
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_failed_turn_is_a_notice_and_still_settles() {
        let scene = Scene::new();
        let chat = scene.open();
        chat.send("fail now");
        scene.wait(|| chat.status() == crate::chats::Status::Idle && chat.items().iter().any(|item| item["kind"] == "notice"), 8).await;
        let notice = chat.items().into_iter().find(|item| item["kind"] == "notice").unwrap();
        assert_eq!(notice["level"], "error");
        assert_eq!(notice["text"], "boom");
        assert_eq!(scene.record("prompts"), vec![json!("fail now")]);
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn config_refuses_values_the_model_does_not_list() {
        let scene = Scene::new();
        let chat = scene.open();
        assert_eq!(chat.set_config(&json!({"model":"grok-4.5","thinkingLevel":"high"})).unwrap_err(), (422, "config_rejected"));
        assert!(scene.record("setConfig").is_empty());
        chat.set_config(&json!({"model":"grok-4.5"})).unwrap();
        scene.wait(|| chat.snapshot()["config"]["model"] == "grok-4.5", 3).await;
        assert_eq!(chat.snapshot()["config"]["thinkingLevel"], "low");
        assert_eq!(chat.snapshot()["config"]["thinkingLevels"], json!(["low"]));
        assert_eq!(scene.record("setConfig"), vec![json!({"configId":"model","value":"grok-4.5"})]);
        assert_eq!(chat.set_config(&json!({"thinkingLevel":"xhigh"})).unwrap_err(), (422, "config_rejected"));
        assert_eq!(scene.record("setConfig").len(), 1);
        chat.set_config(&json!({"thinkingLevel":"low"})).unwrap();
        // Refresh reads the list again and leaves the chat on the model picked for it, not the account's default.
        let refreshed = chat.refresh_models();
        assert_eq!((refreshed["model"].as_str(), refreshed["models"].as_array().unwrap().len()), (Some("grok-4.5"), 2));
        assert_eq!(chat.snapshot()["config"]["thinkingLevel"], "low");
        assert_eq!(scene.record("setConfig").last(), Some(&json!({"configId":"reasoning_effort","value":"low"})));
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn resume_reads_the_file_without_the_replay_or_a_second_count() {
        let scene = Scene::new();
        let chat = scene.open();
        scene.prompt(&chat, "hello there").await;
        let id = chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        chat.dispose("done");

        let resumed = scene.resume(&id);
        // The deferred open shows the file's transcript straight away and goes idle when its
        // handshake lands; a prompt before that would be settled out from under its own deltas.
        scene.wait(|| resumed.status() == crate::chats::Status::Idle, 5).await;
        assert_eq!(resumed.snapshot()["usage"]["turns"], 1);
        assert_eq!(resumed.items().iter().filter(|item| item["kind"] == "user").count(), 1);
        assert!(!serde_json::to_string(&resumed.items()).unwrap().contains("REPLAY"));
        assert_eq!(resumed.snapshot()["usage"]["cost"], 0.01);
        assert_eq!(resumed.talked_at(), None, "opening a session is not talking in it");
        scene.prompt(&resumed, "and again").await;
        assert!(resumed.talked_at().is_some());
        let users = resumed.items().into_iter().filter(|item| item["kind"] == "user").map(|item| item["text"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
        assert_eq!(users, ["hello there", "and again"]);
        assert_eq!(resumed.snapshot()["usage"]["turns"], 2);
        assert_eq!(resumed.snapshot()["usage"]["cost"], 0.02);
        assert!(resumed.items().iter().any(|item| item["kind"] == "assistant" && item["text"].as_str().unwrap_or("").contains("grok says hello there")));
        resumed.dispose("done");
    }

    const TOKENS: [(&str, &str); 4] = [
        ("AWUI_RENDER_URL", "http://127.0.0.1:4791/api/render"),
        ("AWUI_RENDER_TOKEN", "r0ken"),
        ("AWUI_ORCH_URL", "http://127.0.0.1:4791/api/orchestration"),
        ("AWUI_ORCH_TOKEN", "t0ken"),
    ];

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn mcp_servers_ride_the_session_and_their_tokens_never_the_child_env() {
        let scene = Scene::new();
        assert!(!scene.adapter.child_env().iter().any(|(key, _)| key == "AWUI_RENDER_TOKEN"));
        let tool_env = TOKENS.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect::<Vec<_>>();
        let _events = collect_with(&scene.adapter, &scene, None, "hello there", OpenChat { tool_env: Some(tool_env.clone()), ..OpenChat::default() }).await;
        let sent = scene.record("mcpServers").pop().unwrap();
        let servers = sent["servers"].as_array().unwrap();
        assert_eq!(servers[0]["name"], "awui");
        assert_eq!(servers[0]["type"], "stdio");
        assert!(servers[0]["command"].as_str().is_some_and(|command| Path::new(command).is_absolute()));
        assert_eq!(servers[0]["env"], json!([{"name":"AWUI_RENDER_URL","value":TOKENS[0].1},{"name":"AWUI_RENDER_TOKEN","value":TOKENS[1].1}]));
        assert_eq!(servers[1]["name"], "awui-orchestrate");
        assert_eq!(servers[1]["env"][1]["value"], TOKENS[3].1);
        for server in servers { assert!(server["name"].as_str().unwrap().starts_with(|ch: char| ch.is_ascii_alphabetic())); }

        // With no token pair the handshake carries no server at all.
        let _ = collect_with(&scene.adapter, &scene, None, "hello there", OpenChat { tool_env: Some(Vec::new()), ..OpenChat::default() }).await;
        assert_eq!(scene.record("mcpServers").last().unwrap()["servers"], json!([]));

        // A load mounts the same servers, and the tokens stay off the child's environment.
        let id = scene.store().recent(1)[0].native_id.clone();
        assert!(!scene.adapter.child_env().iter().any(|(key, _)| key == "AWUI_ORCH_TOKEN"));
        let _ = collect_with(&scene.adapter, &scene, Some(&id), "hello there", OpenChat { tool_env: Some(tool_env), ..OpenChat::default() }).await;
        let loaded = scene.record("mcpServers").pop().unwrap();
        assert_eq!(loaded["method"], "session/load");
        assert_eq!(loaded["servers"].as_array().unwrap().iter().map(|server| server["name"].as_str().unwrap()).collect::<Vec<_>>(), ["awui", "awui-orchestrate"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_render_call_carries_its_page_and_drops_the_marker() {
        let scene = Scene::new();
        let chat = scene.open();
        scene.prompt(&chat, "mcprender please").await;
        let direct = chat.items().into_iter().find(|item| item["kind"] == "tool").unwrap();
        assert_eq!(direct["name"], "mcp__awui__render_html");
        assert_eq!(direct["status"], "done");
        // The marker line is the card's, not the model's text.
        assert_eq!(direct["output"], "Rendered \"Probe page\" into the chat.");
        assert_eq!(direct["htmlRender"], json!({"id":"0123456789abcdef0123456789abcdef","title":"Probe page","height":300}));

        scene.prompt(&chat, "mcpusetool please").await;
        let dispatched = chat.items().into_iter().filter(|item| item["kind"] == "tool").last().unwrap();
        assert_eq!(dispatched["name"], "mcp__awui__render_html");
        assert_eq!(dispatched["htmlRender"]["id"], "0123456789abcdef0123456789abcdef");
        // The dispatcher's own envelope is not the call's arguments: the row shows the tool's.
        assert_eq!(serde_json::from_str::<Value>(dispatched["args"].as_str().unwrap()).unwrap(), json!({"html":"<p>hi</p>","title":"Probe page","height":300}));
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_subagent_joins_its_call_and_opens_its_child_transcript() {
        let scene = Scene::new();
        let chat = scene.open();
        chat.send("subagent please");
        scene.wait(|| chat.status() == crate::chats::Status::Idle && chat.items().iter().any(|item| item["kind"] == "tool" && item["status"] == "done"), 8).await;
        let tool = chat.items().into_iter().find(|item| item["kind"] == "tool").unwrap();
        assert_eq!(tool["name"], "spawn_subagent");
        assert_eq!(tool["category"], "agent");
        let run = tool["subagents"]["runs"][0].clone();
        assert_eq!(run["status"], "done");
        assert_eq!(run["output"], "pong");
        assert_eq!(run["transcript"], true);
        let id = chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        let child = run["id"].as_str().unwrap();
        let store = scene.store();
        let transcript = store.subagent_transcript(scene.path(), &id, child).unwrap();
        assert_eq!(transcript.iter().filter(|item| item["kind"] == "assistant").map(|item| item["text"].as_str().unwrap()).collect::<Vec<_>>(), ["pong"]);
        assert!(store.subagent_transcript(scene.path(), "22222222-2222-4222-8222-222222222222", child).is_none());

        chat.dispose("done");
        let chat = scene.open();
        chat.send("subagentbg please");
        scene.wait(|| chat.status() == crate::chats::Status::Idle && chat.items().iter().any(|item| item["kind"] == "tool" && item["status"] == "done"), 8).await;
        let tool = chat.items().into_iter().find(|item| item["kind"] == "tool").unwrap();
        assert_eq!(tool["output"], "Subagent started in background.");
        assert_eq!(tool["subagents"]["background"], true);
        assert_eq!(tool["subagents"]["runs"][0]["status"], "done");
        chat.dispose("done");
    }

    /// A session file of Grok's own shape under the fixture's agent dir.
    fn plant_session(agent: &Path, cwd: &Path, id: &str, updates: &[Value]) {
        let dir = agent.join("sessions").join(grok_transcript::encoded_cwd(cwd)).join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("summary.json"), json!({"info":{"id":id,"cwd":cwd.to_string_lossy()},"generated_title":null}).to_string()).unwrap();
        let text = updates.iter().map(|update| json!({"timestamp":1792245548,"method":"session/update","params":{"update":update}}).to_string()).collect::<Vec<_>>().join("\n");
        std::fs::write(dir.join("updates.jsonl"), format!("{text}\n")).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_resume_seeds_the_plan_and_its_context_before_the_child_starts() {
        let scene = Scene::new();
        let id = "77777777-7777-4777-8777-777777777777";
        plant_session(&scene.adapter.agent(), scene.path(), id, &[
            json!({"sessionUpdate":"user_message_chunk","content":[{"type":"text","text":"plan it"}]}),
            json!({"sessionUpdate":"plan","entries":[{"content":"read the file","status":"completed"},{"content":"edit it","status":"in_progress"}]}),
            json!({"sessionUpdate":"usage_update","used":2200,"size":500000}),
        ]);
        let (live, mut events) = scene.adapter.open(Some(id), scene.path(), OpenChat::default());
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            match events.try_recv() {
                Ok(HarnessEvent::Session { .. }) => break,
                Ok(HarnessEvent::Fatal { message }) => panic!("{message}"),
                Ok(_) => {}
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => tokio::time::sleep(Duration::from_millis(10)).await,
                Err(_) => panic!("grok closed"),
            }
        }
        assert_eq!(live.native_id(), id);
        // Seeded straight from the file, not from the load's replay (which is ignored).
        assert_eq!(live.todos().iter().map(|todo| (todo.text.as_str(), todo.status.as_str())).collect::<Vec<_>>(), [("read the file", "completed"), ("edit it", "in_progress")]);
        assert_eq!(live.context(), Some(json!({"tokens":2200,"window":500000,"percent":0})));
        assert!(live.set_config(&json!({"model":"grok-4.5"})));
        assert_eq!(live.context(), Some(json!({"tokens":2200,"window":128000,"percent":2})));
        live.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_image_is_refused_before_the_prompt_reaches_the_wire() {
        let scene = Scene::new();
        let chat = scene.open();
        chat.send_with_images("hello there", vec![json!({"mimeType":"image/png","data":"aGk="})]);
        scene.wait(|| chat.items().iter().any(|item| item["kind"] == "notice" && item["text"].as_str().is_some_and(|text| text.contains("cannot take images"))), 3).await;
        assert!(scene.record("prompts").is_empty());
        chat.dispose("done");
    }
}
