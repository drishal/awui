//! DeepSeek Harness's ACP transport and its read-only native session store.
//! A stock ACP bridge commits whole messages; the optional acp-flow overlay adds provider deltas.
//! Neither path modifies DSH's profile or session files. Usage and resume reads come from its log.
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc::{UnboundedReceiver, UnboundedSender}};
use crate::context_reading::ContextReading;
use crate::dsh_transcript;
use crate::jsonrpc::{Client, In};
use crate::types::*;

const READY: Duration = Duration::from_secs(60);
const PROBE: Duration = Duration::from_secs(15);
/// A DSH `session/prompt` answers only when the whole model turn ends; the transport's
/// two-minute default cut off any longer turn as if the agent had finished.
const TURN_BOUND: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_LOG: u64 = 32 * 1024 * 1024;
const HEAD: u64 = 128 * 1024;
const FLOW_METHOD: &str = "_acp-flow/assistant_stream";
/// How long a committed message waits for the live frames that say the same.
const COMMIT_SETTLE: Duration = Duration::from_millis(120);

/// DSH's log paths retain opaque ids, but accept only safe native path segments.
pub fn session_dir(agent: &Path, cwd: &Path, id: &str) -> PathBuf {
    agent.join("sessions").join(dsh_transcript::project_key(&cwd.to_string_lossy())).join(dsh_transcript::session_segment(id))
}

/// The current generation of a session log. Within one generation, prefer the compressed artifact.
fn log_file(dir: &Path) -> Option<(PathBuf, u64, bool)> {
    let mut best: Option<(u64, bool, PathBuf)> = None;
    for entry in dir.read_dir().ok()?.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file())) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let compressed = name.ends_with(".jsonl.zstd");
        if !name.ends_with(".jsonl") && !compressed { continue }
        let Some(parts) = name.strip_prefix("session.v").and_then(|name| name.strip_suffix(if compressed { ".zstd" } else { "" })) else { continue };
        let (version, jsonl) = parts.split_once('.')?;
        if jsonl != "jsonl" { continue }
        let Ok(version) = version.parse::<u64>() else { continue };
        let zstd = name.ends_with(".jsonl.zstd");
        if best.as_ref().is_none_or(|(current, compressed, _)| version > *current || (version == *current && zstd && !*compressed)) {
            best = Some((version, zstd, entry.path()));
        }
    }
    let (_, zstd, file) = best?;
    let size = std::fs::metadata(&file).ok()?.len();
    Some((file, size, zstd))
}

fn read_prefix(file: &Path, at: u64, size: u64) -> Option<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    let mut handle = std::fs::File::open(file).ok()?;
    handle.seek(SeekFrom::Start(at)).ok()?;
    let mut bytes = Vec::new();
    handle.take(size).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn cut_head(text: &str) -> String { text[..text.rfind('\n').map_or(0, |at| at + 1)].to_string() }
fn cut_tail(text: &str) -> String { text[text.find('\n').map_or(text.len(), |at| at + 1)..].to_string() }
fn realpath(path: &Path) -> PathBuf { awui_core::platform::real_path(path).unwrap_or_else(|_| path.to_path_buf()) }
/// ACP reports byte counts as JSON numbers; do not introduce a decimal for a whole token count.
/// Header, title and first prompt are deliberately read from a small head, not a transcript mirror.
struct Head { header: Value, title: Option<String>, prompt: Option<String> }
fn head_of(file: &Path, size: u64, zstd: bool) -> Option<Head> {
    let bytes = read_prefix(file, 0, HEAD.min(size))?;
    let text = if zstd { dsh_transcript::decode_session_log(&bytes, 512 * 1024) } else { String::from_utf8_lossy(&bytes).into_owned() };
    let events = dsh_transcript::events_from_text(&text);
    let header = dsh_transcript::header_from(&events)?;
    Some(Head {
        title: dsh_transcript::title_from_events(&events),
        prompt: dsh_transcript::first_prompt(&events),
        header,
    })
}

/// When a session was last talked in, from the end of its log. DSH also appends when a session is merely
/// opened, so the file's own time would move an old chat to Today.
fn last_said(file: &Path, size: u64, zstd: bool) -> Option<i64> {
    let at = size.saturating_sub(HEAD);
    let bytes = read_prefix(file, at, HEAD)?;
    let text = if !zstd { String::from_utf8_lossy(&bytes).into_owned() }
        else if at == 0 { dsh_transcript::decode_session_log(&bytes, 8 * 1024 * 1024) }
        else { dsh_transcript::decode_session_log(&dsh_transcript::resync_zstd(&bytes), 8 * 1024 * 1024) };
    dsh_transcript::last_said(&dsh_transcript::events_from_text(&text))
}

struct SessionFile { file: PathBuf, size: u64, zstd: bool, head: Head }
fn find_session(agent: &Path, cwd: &Path, id: &str) -> Option<SessionFile> {
    if !dsh_transcript::is_session_id(id) { return None }
    let (file, size, zstd) = log_file(&session_dir(agent, cwd, id))?;
    let head = head_of(&file, size, zstd)?;
    if head.header.get("id").and_then(Value::as_str) != Some(id)
        || head.header.get("origin").and_then(Value::as_str) == Some("subagent")
        || realpath(Path::new(head.header.get("cwd")?.as_str()?)) != realpath(cwd) { return None }
    Some(SessionFile { file, size, zstd, head })
}

/// Head and tail for an oversized log, with v4's concatenated-zstd frame layout handled separately.
fn read_log(log: &SessionFile) -> Option<Vec<Value>> {
    if log.head.header.get("version").and_then(Value::as_u64) != Some(4) { return None }
    let text = if log.size <= MAX_LOG {
        let bytes = std::fs::read(&log.file).ok()?;
        if log.zstd { dsh_transcript::decode_session_log(&bytes, 8 * 1024 * 1024) } else { String::from_utf8_lossy(&bytes).into_owned() }
    } else if log.zstd {
        let half = MAX_LOG / 2;
        let head = read_prefix(&log.file, 0, half)?;
        let tail = read_prefix(&log.file, log.size - half, half)?;
        // The tail starts mid-frame: resynchronizing finds only a complete structural frame.
        format!("{}{}", cut_head(&dsh_transcript::decode_session_log(&head, 4 * 1024 * 1024)), dsh_transcript::decode_session_log(&dsh_transcript::resync_zstd(&tail), 4 * 1024 * 1024))
    } else {
        let half = MAX_LOG / 2;
        format!("{}{}", cut_head(&String::from_utf8_lossy(&read_prefix(&log.file, 0, half)?)), cut_tail(&String::from_utf8_lossy(&read_prefix(&log.file, log.size - half, half)?)))
    };
    Some(dsh_transcript::events_from_text(&text))
}

/// One DSH log parse shared by transcript and usage reads: the title, items (shared),
/// overall usage and per-call usage entries.
struct DshParsed {
    title: Option<String>,
    items: std::sync::Arc<Vec<Value>>,
    usage: HarnessUsage,
    entries: std::sync::Arc<Vec<Value>>,
}

fn dsh_cache() -> &'static crate::file_cache::VersionedCache<DshParsed> {
    static CACHE: std::sync::OnceLock<crate::file_cache::VersionedCache<DshParsed>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| crate::file_cache::VersionedCache::new(64, 16 * 1024 * 1024))
}

fn parsed_session(agent: &Path, cwd: &Path, id: &str) -> Option<std::sync::Arc<DshParsed>> {
    let log = find_session(agent, cwd, id)?;
    let file = log.file.clone();
    let tag = realpath(cwd).to_string_lossy().to_string();
    crate::file_cache::cached(dsh_cache(), &file, &tag, || {
        let events = read_log(&log)?;
        let title = dsh_transcript::title_from_events(&events).or(log.head.title.clone());
        let usage = dsh_transcript::usage_from_events(&events);
        let items = dsh_transcript::items_from_events(&events);
        let weight = crate::file_cache::Weight::of_items(&items, crate::file_cache::approx_items_bytes(&usage.entries));
        Some((DshParsed { title, items: std::sync::Arc::new(items), usage: usage.usage, entries: std::sync::Arc::new(usage.entries) }, weight))
    })
}

fn read_session(agent: &Path, cwd: &Path, id: &str) -> Option<(Option<String>, Vec<Value>, HarnessUsage, Vec<Value>)> {
    let parsed = parsed_session(agent, cwd, id)?;
    Some((parsed.title.clone(), (*parsed.items).clone(), parsed.usage.clone(), (*parsed.entries).clone()))
}

// ---- the acp-flow overlay -------------------------------------------------------

/// Read a nested Cordis group, but never treat an arbitrary Javascript expression as plain data.
pub fn bridge_row(tree: &Value) -> Option<Value> {
    fn visit(tree: &Value) -> Option<Value> {
        match tree {
            Value::Array(rows) => rows.iter().find_map(visit),
            Value::Object(row) => {
                if row.get("id").and_then(Value::as_str) == Some("acp") { return Some(tree.clone()) }
                row.get("config").filter(|config| config.is_array()).and_then(visit)
            }
            _ => None,
        }
    }
    let row = visit(tree)?;
    (row.get("name").and_then(Value::as_str) == Some("@deepseek-ai/dsh-acp") && row.get("disabled").and_then(Value::as_bool) != Some(true)).then_some(row)
}

pub fn flow_overlay(row: &Value, plugin: &str) -> Value {
    let mut inserted = row.clone();
    inserted["id"] = json!("acp-flow");
    inserted["name"] = json!(plugin);
    if let Some(fields) = inserted.as_object_mut() { fields.remove("disabled"); }
    json!([{"id":"acp","disabled":true},{"insert":[inserted]}])
}

/// The private patch replaces strict-mode file contents atomically. JSON is valid YAML for DSH.
pub fn write_flow_overlay(file: &Path, row: &Value, plugin: &str) -> Result<(), String> {
    let parent = file.parent().ok_or("the overlay has no parent")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
    use std::io::Write;
    #[cfg(unix)] use std::os::unix::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)] options.mode(0o600);
    let write = (|| {
        let mut handle = options.open(&temporary).map_err(|error| error.to_string())?;
        handle.write_all(serde_json::to_string_pretty(&flow_overlay(row, plugin)).map_err(|error| error.to_string())?.as_bytes()).map_err(|error| error.to_string())?;
        handle.sync_all().map_err(|error| error.to_string())?;
        std::fs::rename(&temporary, file).map_err(|error| error.to_string())?;
        Ok(())
    })();
    if write.is_err() { let _ = std::fs::remove_file(&temporary); }
    write
}

/// A bounded CLI probe. Its stdout and stderr are capped, and it never survives the timeout.
fn execute(program: &str, args: &[String], cwd: &Path, env: &[(String, String)], timeout: Duration) -> Result<(bool, String, String), String> {
    let mut child = awui_core::process::command(program, env).args(args).current_dir(cwd).env_clear().envs(env.iter().cloned())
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
            None if Instant::now() >= end => { let _ = child.kill(); let _ = child.wait(); return Err("probe timed out".into()); }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

// ---- per-session model choices -------------------------------------------------

#[derive(Clone, Default)]
struct ModelCatalog { models: Vec<Value>, values: HashMap<String, String>, current: Option<String>, current_level: Option<String>, levels: Vec<String> }
impl ModelCatalog {
    fn from(raw: &Value) -> Self {
        fn choices(out: &mut ModelCatalog, raw: &Value, group: Option<(String, String)>, current: &str, levels: &[String], reasoning: bool) {
            for entry in raw.as_array().into_iter().flatten() {
                if entry.get("options").and_then(Value::as_array).is_some() {
                    let provider = entry.get("group").and_then(Value::as_str).map_or_else(|| group.as_ref().map(|g| g.0.clone()).unwrap_or_default(), str::to_string);
                    let label = entry.get("name").and_then(Value::as_str).map_or_else(|| group.as_ref().map(|g| g.1.clone()).unwrap_or_default(), str::to_string);
                    choices(out, entry.get("options").unwrap_or(&Value::Null), Some((provider, label)), current, levels, reasoning);
                    continue;
                }
                let Some(value) = entry.get("value").and_then(Value::as_str).filter(|value| !value.is_empty()) else { continue };
                let route = serde_json::from_str::<Vec<String>>(value).ok().filter(|route| route.len() == 2 && route.iter().all(|part| !part.is_empty()));
                let provider = route.as_ref().map_or_else(|| group.as_ref().map_or_else(|| "dsh".to_string(), |g| g.0.clone()), |route| route[0].clone());
                let model = route.as_ref().map_or_else(|| value.to_string(), |route| route[1].clone());
                let key = format!("{provider}/{model}");
                if out.values.contains_key(&key) { continue }
                out.values.insert(key.clone(), value.to_string());
                let mut info = json!({"key":key,"provider":provider,"id":model,"name":entry.get("name").and_then(Value::as_str).unwrap_or(value)});
                if let Some((_, label)) = group.as_ref() && !label.is_empty() && info["provider"].as_str() != Some(label.as_str()) { info["providerName"] = json!(label); }
                if reasoning { info["reasoning"] = json!(true); }
                if value == current && !levels.is_empty() { info["levels"] = json!(levels); }
                out.models.push(info);
            }
        }
        let options = raw.as_array().into_iter().flatten().filter(|entry| entry.get("type").and_then(Value::as_str) == Some("select")).collect::<Vec<_>>();
        let model = options.iter().find(|entry| entry.get("id").and_then(Value::as_str) == Some("model"));
        let effort = options.iter().find(|entry| entry.get("id").and_then(Value::as_str) == Some("reasoning_effort"));
        let levels = effort.into_iter().flat_map(|entry| entry.get("options").and_then(Value::as_array).into_iter().flatten())
            .map(|entry| { let value = entry.get("value").and_then(Value::as_str).unwrap_or(""); if value.is_empty() { "default".to_string() } else { value.to_string() } }).collect::<Vec<_>>();
        let current = model.and_then(|entry| entry.get("currentValue")).and_then(Value::as_str).unwrap_or("");
        let mut out = Self { levels: levels.clone(), current_level: effort.and_then(|entry| entry.get("currentValue")).map(|value| { let value = value.as_str().unwrap_or(""); if value.is_empty() { "default".to_string() } else { value.to_string() } }), ..Self::default() };
        if let Some(model) = model { choices(&mut out, model.get("options").unwrap_or(&Value::Null), None, current, &levels, effort.is_some()); }
        out.current = out.values.iter().find_map(|(key, value)| (value == current).then_some(key.clone())).or_else(|| out.models.first().and_then(|model| model.get("key")).and_then(Value::as_str).map(str::to_string));
        out
    }
    fn config(&self) -> Value {
        let levels = self.models.iter().find(|model| model.get("key").and_then(Value::as_str) == self.current.as_deref()).and_then(|model| model.get("levels")).and_then(Value::as_array).cloned().unwrap_or_default();
        json!({"model":self.current,"thinkingLevel":self.current_level,"models":self.models,"thinkingLevels":levels})
    }
}

// ---- one owned ACP child -------------------------------------------------------

#[derive(Default)]
struct FlowBoot { failed: AtomicBool, ready: Notify }
struct Connection { client: Arc<Client>, flow: Option<Arc<FlowBoot>> }
#[derive(Clone)]
pub struct DshAdapter {
    home: PathBuf, command: String, args: Vec<String>, env: Vec<(String, String)>, state_dir: PathBuf,
    flow_disabled: Arc<AtomicBool>, model_cache: Arc<Mutex<Vec<Value>>>, version: Arc<Mutex<Option<String>>>,
}
impl DshAdapter {
    pub fn new(home: PathBuf, command: String, args: Vec<String>, env: Vec<(String, String)>, state_dir: PathBuf) -> Self {
        Self { home, command, args, env, state_dir, flow_disabled: Arc::new(AtomicBool::new(false)), model_cache: Arc::new(Mutex::new(Vec::new())), version: Arc::new(Mutex::new(None)) }
    }
    fn agent(&self) -> PathBuf {
        self.env.iter().find(|(key, value)| key == "DSH_HOME" && !value.trim().is_empty()).map(|(_, dir)| awui_core::platform::expand_home(dir, &self.home)).unwrap_or_else(|| self.home.join(".dsh"))
    }
    fn child_env(&self) -> Vec<(String, String)> { crate::launch::child_env(&self.env).into_iter().filter(|(key, _)| !key.starts_with("AWUI_")).collect() }
    fn node(&self) -> Option<String> {
        let env = self.child_env();
        let configured = env.iter().find(|(key, _)| key == "NODE_BIN").map(|(_, value)| value.clone());
        if let Some(node) = configured.filter(|node| !node.is_empty()) { return Some(node) }
        let path_value = env.iter().find(|(key, _)| key == "PATH").map(|(_, value)| value.clone()).unwrap_or_default();
        let path = std::env::split_paths(&path_value);
        path.filter_map(|dir| { let node = dir.join(format!("node{}", std::env::consts::EXE_SUFFIX)); node.is_file().then_some(node) }).next().map(|path| path.to_string_lossy().into_owned())
    }
    /// Arguments may extend the launch, never replace its ACP profile.
    fn argv(&self) -> Vec<String> { let mut args = vec!["--profile".into(), "acp".into()]; args.extend(self.args.clone()); args }
    fn flow_enabled(&self) -> bool {
        !self.state_dir.as_os_str().is_empty() && !self.flow_disabled.load(Ordering::SeqCst) && !self.env.iter().any(|(key, value)| key == "AWUI_DSH_FLOW" && value == "0")
    }
    fn flow_patch(&self, cwd: &Path) -> Option<PathBuf> {
        if !self.flow_enabled() { return None }
        let plugin = crate::acp::extension_file("acp-flow.mjs");
        if !plugin.is_file() { return None }
        let mut args = vec!["--profile".into(),"acp".into(),"--dump-config".into()]; args.extend(self.args.clone());
        let (ok, stdout, _) = execute(&self.command, &args, cwd, &self.child_env(), PROBE).ok()?;
        if !ok || stdout.contains("!!js ") { return None }
        let tree: Value = serde_norway::from_slice(stdout.as_bytes()).ok()?;
        let row = bridge_row(&tree)?;
        let file = self.state_dir.join("dsh").join("acp-flow.patch.yml");
        write_flow_overlay(&file, &row, &plugin.to_string_lossy()).ok()?;
        Some(file)
    }
    fn spawn(&self, cwd: &Path) -> std::io::Result<(Arc<Connection>, UnboundedReceiver<In>)> {
        let patch = self.flow_patch(cwd);
        let mut args = self.argv();
        if let Some(patch) = patch.as_ref() { args.extend(["--patch".into(), patch.to_string_lossy().into_owned()]); }
        // Only the plugin's own boot report may trigger the stock fallback. A DSH syntax error is surfaced.
        let flow = patch.map(|_| Arc::new(FlowBoot::default()));
        let boot = flow.clone();
        let (client, updates) = Client::spawn_watched(&self.command, &args, cwd, &self.child_env(), move |line| {
            if let Some(boot) = &boot && line.contains("acp-flow (") { boot.failed.store(true, Ordering::SeqCst); boot.ready.notify_waiters(); }
        })?;
        Ok((Arc::new(Connection { client, flow }), updates))
    }
    /// Native per-call usage from DSH's own log, never accumulated here.
    pub fn usage_entries(&self, cwd: &Path, native_id: &str) -> Option<Vec<Value>> { read_session(&self.agent(), cwd, native_id).map(|(_, _, _, entries)| entries) }
    async fn initialize(&self, connection: &Connection) -> Result<Value, (String, bool)> {
        let flow_ready = async { if let Some(boot) = &connection.flow { loop { if boot.failed.load(Ordering::SeqCst) { break } let notified = boot.ready.notified(); if boot.failed.load(Ordering::SeqCst) { break } notified.await; } } else { std::future::pending::<()>().await } };
        let call = connection.client.call_with_timeout("initialize", json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"awui","version":"dev"}}), READY);
        tokio::pin!(flow_ready);
        tokio::pin!(call);
        let init = tokio::select! {
            result = &mut call => result.map_err(|error| (error, false)),
            _ = &mut flow_ready => { connection.client.kill(); Err(("The acp-flow profile did not activate".into(), true)) },
        };
        let init = match init { Ok(init) => init, Err((message, marked)) => return Err((message, marked && connection.flow.as_ref().is_some_and(|flow| flow.failed.load(Ordering::SeqCst)))) };
        let probe = crate::acp::probe_from(&init);
        if probe.protocol_version.is_some_and(|version| version != 1.0) { /* A supported server still works; no compatibility claim is invented. */ }
        Ok(init)
    }
}

struct Permission { wire: Value, options: HashMap<String, String> }
/// What `usage()` has folded from the session log so far. Turns append zstd frames at the end,
/// so a later read decodes only the bytes past this offset.
struct UsageCache { file: PathBuf, zstd: bool, offset: u64, report: dsh_transcript::DshUsage }
#[derive(Default)]
struct Streamed { text: String, thinking: String }
struct DshState {
    connection: Mutex<Arc<Connection>>, native_id: Mutex<String>, accepting: AtomicBool,
    ready: Notify, ready_done: AtomicBool, ready_signal: Mutex<Option<std::sync::mpsc::SyncSender<bool>>>, failed: Mutex<Option<String>>, disposed: AtomicBool,
    events: UnboundedSender<HarnessEvent>, cwd: PathBuf, agent: PathBuf,
    config: Mutex<Value>, models: Mutex<ModelCatalog>, images: AtomicBool,
    tools: Mutex<HashMap<String, (String, Value)>>, kinds: Mutex<HashMap<String, String>>, open_tools: Mutex<HashSet<String>>,
    permissions: Mutex<HashMap<String, Permission>>, reading: Mutex<ContextReading>,
    flow: AtomicBool, assistant_open: AtomicBool, streamed: Mutex<Streamed>, committed: Mutex<Option<Streamed>>, commit_at: Mutex<Option<Instant>>, commit_wake: tokio::sync::Notify,
    /// The open turn is one DSH started itself, which has no prompt request to answer for it.
    own_turn: AtomicBool,
    /// Such a turn has begun and has not said what for.
    woke: AtomicBool,
    /// Such a turn went idle: it closes once the last committed message is in.
    own_idle: AtomicBool,
    turn_open: AtomicBool, turn_error: Mutex<Option<String>>, usage_cache: Mutex<Option<UsageCache>>,
    resume_capable: AtomicBool,
}
impl DshState {
    fn client(&self) -> Arc<Client> { self.connection.lock().unwrap().client.clone() }
    fn send(&self, event: HarnessEvent) { let _ = self.events.send(event); }
    fn current_model(&self) -> Option<String> { self.config.lock().unwrap().get("model").and_then(Value::as_str).map(str::to_string) }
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
    fn close_assistant(&self) { self.assistant_open.store(false, Ordering::SeqCst); *self.streamed.lock().unwrap() = Streamed::default(); }
    fn open_assistant(&self) {
        if self.assistant_open.swap(true, Ordering::SeqCst) { return }
        *self.streamed.lock().unwrap() = Streamed::default();
        self.send(HarnessEvent::AssistantStart { model:None });
    }
    fn delta(&self, field: DeltaField, text: String) {
        if text.is_empty() { return }
        self.open_assistant();
        match field { DeltaField::Text => self.streamed.lock().unwrap().text.push_str(&text), DeltaField::Thinking => self.streamed.lock().unwrap().thinking.push_str(&text) }
        self.send(HarnessEvent::AssistantDelta { field, delta: text });
    }
    /// A committed chunk repeats flow deltas. Only a differing or otherwise missing message replaces them.
    fn hold_commit(&self, field: DeltaField, delta: String) {
        if delta.is_empty() { return }
        let mut held = self.committed.lock().unwrap();
        let committed = held.get_or_insert_with(Streamed::default);
        match field { DeltaField::Text => committed.text.push_str(&delta), DeltaField::Thinking => committed.thinking.push_str(&delta) }
        self.commit_soon();
    }
    fn settle_committed(&self) {
        let Some(committed) = self.committed.lock().unwrap().take() else { return };
        *self.commit_at.lock().unwrap() = None;
        if committed.text.is_empty() && committed.thinking.is_empty() { return }
        if !self.assistant_open.load(Ordering::SeqCst) {
            self.open_assistant();
            self.send(HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta: committed.thinking.clone() });
            self.send(HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: committed.text.clone() });
            *self.streamed.lock().unwrap() = Streamed { text: committed.text, thinking: committed.thinking };
            return;
        }
        let streamed = self.streamed.lock().unwrap().clone();
        if (!committed.text.is_empty() && committed.text != streamed.text) || (!committed.thinking.is_empty() && committed.thinking != streamed.thinking) {
            self.send(HarnessEvent::AssistantEnd { text: committed.text, thinking: committed.thinking, error: None, usage: None });
            self.close_assistant();
        }
    }
    /// DSH began a turn nobody asked for here: a background job ended, or a subagent reported.
    fn begin_own_turn(&self) {
        self.own_idle.store(false, Ordering::SeqCst);
        if self.turn_open.swap(true, Ordering::SeqCst) { return }
        self.own_turn.store(true, Ordering::SeqCst);
        self.woke.store(true, Ordering::SeqCst);
        self.send(HarnessEvent::Busy);
    }
    /// Frames are folded on the reader's thread, so the loop that keeps this wait has to be told of it.
    fn commit_soon(&self) {
        *self.commit_at.lock().unwrap() = Some(Instant::now() + COMMIT_SETTLE);
        self.commit_wake.notify_one();
    }
    /// The wait after a committed message, or after a turn of DSH's own went idle, is over.
    fn commit_due(&self) {
        *self.commit_at.lock().unwrap() = None;
        self.settle_committed();
        if self.own_idle.swap(false, Ordering::SeqCst) && self.own_turn.load(Ordering::SeqCst) { self.complete_turn(); }
    }
    fn on_flow(&self, flow: &Value) {
        if !self.flow.load(Ordering::SeqCst) { return }
        let session = self.native_id.lock().unwrap().clone();
        if flow.get("sessionId").and_then(Value::as_str).is_some_and(|id| id != session) { return }
        match flow.get("type").and_then(Value::as_str).unwrap_or("") {
            "status" if flow["status"] == "running" => self.begin_own_turn(),
            // The bridge writes the last message just after this, so the turn closes once that is in.
            "status" => if self.own_turn.load(Ordering::SeqCst) {
                self.own_idle.store(true, Ordering::SeqCst);
                self.commit_soon();
            },
            "job" => {
                self.begin_own_turn();
                let woke = self.woke.swap(false, Ordering::SeqCst);
                if let Some(job) = dsh_transcript::job_end(flow["text"].as_str().unwrap_or("")) { for event in crate::jobs::job_end_events(&job, woke) { self.send(event); } }
            }
            "start" => { self.begin_own_turn(); self.settle_committed(); }
            "text" => self.delta(DeltaField::Text, flow.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
            "thinking" => self.delta(DeltaField::Thinking, flow.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
            "end" if flow.get("outcome").and_then(Value::as_str) != Some("message") => {
                if self.assistant_open.load(Ordering::SeqCst) {
                    let streamed = self.streamed.lock().unwrap().clone();
                    if !streamed.text.is_empty() || !streamed.thinking.is_empty() {
                        self.send(HarnessEvent::AssistantEnd { text: streamed.text, thinking: streamed.thinking, error: Some("This attempt failed; DeepSeek Harness dropped it.".into()), usage: None });
                    }
                }
                self.close_assistant();
            }
            _ => {}
        }
    }
    fn finish_tool(&self, id: &str, output: String, is_error: bool) {
        self.open_tools.lock().unwrap().remove(id);
        let (output, page) = crate::render_token::split_render_marker(&output);
        let details = page.map(|page| json!({"htmlRender":page}));
        self.send(HarnessEvent::ToolEnd { tool_call_id: id.into(), output, is_error, details });
    }
    fn on_update(&self, update: &Value) {
        match dsh_transcript::fold_acp_update(update, crate::chats::now_ms()) {
            dsh_transcript::DshFold::Delta { field, delta } => {
                if self.flow.load(Ordering::SeqCst) { self.hold_commit(if field == "thinking" { DeltaField::Thinking } else { DeltaField::Text }, delta); }
                else { self.delta(if field == "thinking" { DeltaField::Thinking } else { DeltaField::Text }, delta); }
            }
            dsh_transcript::DshFold::ToolStart { id, name, args, .. } => {
                self.settle_committed();
                self.send(HarnessEvent::AssistantEnd { text:String::new(), thinking:String::new(), error:None, usage:None });
                self.close_assistant();
                self.tools.lock().unwrap().insert(id.clone(), (name.clone(), args.clone()));
                if let Some(kind) = crate::acp_updates::tool_kind_of(update.get("kind").and_then(Value::as_str).unwrap_or(""), &name) { self.kinds.lock().unwrap().insert(id.clone(), kind); }
                self.open_tools.lock().unwrap().insert(id.clone());
                self.send(HarnessEvent::ToolStart { tool_call_id: id.clone(), name, args });
                if matches!(update.get("status").and_then(Value::as_str), Some("completed" | "failed")) {
                    let content = update.get("content").cloned().unwrap_or_else(|| json!([]));
                    self.finish_tool(&id, dsh_transcript::fold_acp_update(&json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":update.get("status"),"content":content,"rawOutput":update.get("rawOutput")}), 0).output().0, update.get("status").and_then(Value::as_str) == Some("failed"));
                }
            }
            dsh_transcript::DshFold::ToolUpdate { id, output } => self.send(HarnessEvent::ToolOutput { tool_call_id: id, output, details: None }),
            dsh_transcript::DshFold::ToolEnd { id, output, is_error, .. } => self.finish_tool(&id, output, is_error),
            dsh_transcript::DshFold::Usage { used, size } => {
                let model = self.current_model();
                self.reading.lock().unwrap().report(used, size, model.as_deref());
                self.send(HarnessEvent::ContextChanged);
            }
            dsh_transcript::DshFold::Config { options } => apply_options(self, &options),
            dsh_transcript::DshFold::Ignore => {}
        }
    }
    fn complete_turn(&self) {
        self.own_turn.store(false, Ordering::SeqCst);
        self.woke.store(false, Ordering::SeqCst);
        if !self.turn_open.swap(false, Ordering::SeqCst) { return }
        for id in self.open_tools.lock().unwrap().drain().collect::<Vec<_>>() { self.finish_tool(&id, String::new(), true); }
        self.settle_committed();
        self.close_assistant();
        self.send(HarnessEvent::AssistantEnd { text: String::new(), thinking: String::new(), error: None, usage: None });
        self.send(HarnessEvent::Settled);
    }
    fn usage(&self) -> Option<Value> {
        let id = self.native_id.lock().unwrap().clone();
        if id.is_empty() { return Some(HarnessUsage::default().to_json()) }
        let mut cache = self.usage_cache.lock().unwrap();
        if let Some(entry) = cache.as_mut() {
            match std::fs::metadata(&entry.file).map(|meta| meta.len()) {
                Ok(size) if size == entry.offset && size <= MAX_LOG => return Some(entry.report.usage.to_json()),
                Ok(size) if size > entry.offset && size <= MAX_LOG => {
                    if let Some(bytes) = read_prefix(&entry.file, entry.offset, size - entry.offset) {
                        let text = if entry.zstd { dsh_transcript::decode_session_log(&bytes, 8 * 1024 * 1024) } else { String::from_utf8_lossy(&bytes).into_owned() };
                        for event in dsh_transcript::events_from_text(&text) { entry.report.absorb(&event); }
                        entry.offset = size;
                        return Some(entry.report.usage.to_json());
                    }
                }
                _ => {}
            }
            *cache = None;
        }
        let log = find_session(&self.agent, &self.cwd, &id)?;
        if log.size > MAX_LOG {
            return read_session(&self.agent, &self.cwd, &id).map(|(_, _, usage, _)| usage.to_json());
        }
        let events = read_log(&log)?;
        let report = dsh_transcript::usage_from_events(&events);
        let usage = report.usage.to_json();
        let offset = std::fs::metadata(&log.file).map(|meta| meta.len()).unwrap_or(log.size);
        *cache = Some(UsageCache { file: log.file, zstd: log.zstd, offset, report });
        Some(usage)
    }
    fn answer_all(&self) {
        for (id, request) in self.permissions.lock().unwrap().drain().map(|(id, request)| (id, request)).collect::<Vec<_>>() {
            self.client().respond(&request.wire, json!({"outcome":{"outcome":"cancelled"}}));
            self.send(HarnessEvent::RequestCancelled { request_id: id, outcome: "Cancelled".into() });
        }
    }
}
impl Clone for Streamed { fn clone(&self) -> Self { Self { text: self.text.clone(), thinking: self.thinking.clone() } } }
impl dsh_transcript::DshFold {
    fn output(self) -> (String, Self) {
        let output = match &self { Self::ToolEnd { output, .. } | Self::ToolUpdate { output, .. } => output.clone(), _ => String::new() };
        (output, self)
    }
}

fn apply_options(state: &DshState, raw: &Value) {
    let catalog = ModelCatalog::from(raw);
    *state.models.lock().unwrap() = catalog.clone();
    let config = catalog.config();
    *state.config.lock().unwrap() = config.clone();
    state.send(HarnessEvent::Config { config });
}

pub struct DshChat { state: Arc<DshState> }
impl DshChat {
    /// The figure in DSH's own session log, for a resumed chat whose agent has not reported yet.
    fn stored_context(&self) -> Option<(f64, f64)> {
        let id = self.native_id();
        let log = find_session(&self.state.agent, &self.state.cwd, &id)?;
        // A context read may decompress a bounded log; a listing reads only its head.
        let bytes = if log.size <= MAX_LOG { std::fs::read(&log.file).ok()? } else { return None };
        let text = if log.zstd { dsh_transcript::decode_session_log(&bytes, 8 * 1024 * 1024) } else { String::from_utf8_lossy(&bytes).into_owned() };
        let usage = dsh_transcript::usage_from_events(&dsh_transcript::events_from_text(&text));
        Some((usage.last_tokens? as f64, usage.context_window.filter(|window| *window > 0)? as f64))
    }
}
impl LiveChat for DshChat {
    fn can_park(&self, cwd: &std::path::Path) -> bool {
        let id = self.native_id();
        if id.is_empty() || self.state.disposed.load(Ordering::SeqCst) || !self.state.resume_capable.load(Ordering::SeqCst) { return false; }
        if self.state.turn_open.load(Ordering::SeqCst) || !self.state.open_tools.lock().unwrap().is_empty() || !self.state.permissions.lock().unwrap().is_empty() { return false; }
        read_session(&self.state.agent, cwd, &id).is_some()
    }
    fn native_id(&self) -> String { self.state.native_id.lock().unwrap().clone() }
    fn history(&self) -> Vec<Value> {
        let id = self.native_id();
        if id.is_empty() { Vec::new() } else { read_session(&self.state.agent, &self.state.cwd, &id).map(|(_, items, _, _)| items).unwrap_or_default() }
    }
    fn prompt_images(&self, images: &[InlineImage]) -> Result<(), String> {
        if images.is_empty() || self.state.images.load(Ordering::SeqCst) { Ok(()) } else { Err("This DeepSeek Harness build cannot take images".into()) }
    }
    fn prompt(&self, text: String, source: Option<&'static str>) { self.prompt_with_images(text, source, Vec::new()) }
    fn prompt_with_images(&self, text: String, _: Option<&'static str>, images: Vec<Value>) {
        let state=self.state.clone();
        tokio::spawn(async move {
            if !state.wait_ready().await {
                state.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: state.failed.lock().unwrap().clone().unwrap_or_else(|| "DeepSeek Harness is not ready".into()) });
                state.send(HarnessEvent::Settled);
                return;
            }
            if !images.is_empty() && !state.images.load(Ordering::SeqCst) {
                let message = "This DeepSeek Harness build cannot take images".to_string();
                state.send(HarnessEvent::Rejected { message: message.clone() });
                state.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: message });
                state.send(HarnessEvent::Settled);
                return;
            }
            let blocks = match crate::acp::prompt_blocks(&text, &images) {
                Ok(blocks) => blocks,
                Err(message) => {
                    state.send(HarnessEvent::Rejected { message: message.clone() });
                    state.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: message });
                    state.send(HarnessEvent::Settled);
                    return;
                }
            };
            *state.turn_error.lock().unwrap() = None;
            state.own_turn.store(false, Ordering::SeqCst);
            state.turn_open.store(true, Ordering::SeqCst);
            let result = state.client().call_with_timeout("session/prompt", json!({"sessionId":state.native_id.lock().unwrap().clone(),"prompt":blocks}), TURN_BOUND).await;
            if let Err(error) = result {
                let last = state.turn_error.lock().unwrap().take();
                if last.as_deref() != Some(error.as_str()) { state.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error }); }
            }
            state.complete_turn();
        });
    }
    fn stop(&self) {
        if !self.state.accepting.load(Ordering::SeqCst) { return }
        let _ = self.state.client().write(&json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.native_id()}}));
        self.state.answer_all();
    }
    fn config(&self) -> Option<Value> { Some(self.state.config.lock().unwrap().clone()) }
    fn models(&self) -> Option<Value> { self.state.config.lock().unwrap().get("models").cloned() }
    fn context(&self) -> Option<Value> {
        let model = self.state.current_model();
        let heard = self.state.reading.lock().unwrap().heard();
        let stored = if heard { None } else { self.stored_context() };
        let mut reading = self.state.reading.lock().unwrap();
        if let Some((tokens, window)) = stored { reading.stored(tokens, window, model.as_deref()); }
        reading.on(model.as_deref(), None);
        reading.whole()
    }
    fn usage(&self) -> Option<Value> { self.state.usage() }
    fn set_config(&self, patch: &Value) -> bool {
        let catalog = self.state.models.lock().unwrap().clone();
        let requested = patch.get("model").and_then(Value::as_str).map(str::to_string);
        let model = requested.clone().unwrap_or_else(|| catalog.current.clone().unwrap_or_default());
        let Some(value) = catalog.values.get(&model).or_else(|| catalog.values.values().find(|value| value.as_str() == model)).cloned() else { return false };
        let level = patch.get("thinkingLevel").and_then(Value::as_str).map(str::to_string);
        if level.as_ref().is_some_and(|level| !catalog.levels.contains(level)) { return false }
        // A resumed chat is on screen while the agent still starts: a pick made then waits for it.
        let end = Instant::now() + READY;
        while !self.state.ready_done.load(Ordering::SeqCst) && Instant::now() < end { std::thread::sleep(Duration::from_millis(20)); }
        if !self.state.accepting.load(Ordering::SeqCst) { return false }
        let session = self.state.native_id.lock().unwrap().clone();
        let client = self.state.client();
        // Applied before returning, as the reference awaits its answer: the create route's own snapshot
        // and a caller's immediate read must show the level the person picked.
        if let Some(model) = &requested {
            self.context(); // a resumed chat's figure is read under the model it ran on
            self.state.reading.lock().unwrap().on(Some(model), None);
            let result = crate::jsonrpc::block_on(client.call("session/set_config_option", json!({"sessionId":session,"configId":"model","value":value})));
            match result {
                Ok(result) => apply_options(&self.state, result.get("configOptions").unwrap_or(&Value::Null)),
                Err(error) => { self.state.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error }); return false }
            }
        }
        if let Some(level) = level {
            let value = if level == "default" { String::new() } else { level };
            let result = crate::jsonrpc::block_on(client.call("session/set_config_option", json!({"sessionId":session,"configId":"reasoning_effort","value":value})));
            match result {
                Ok(result) => apply_options(&self.state, result.get("configOptions").unwrap_or(&Value::Null)),
                Err(error) => { self.state.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error }); return false }
            }
        }
        true
    }
    fn refresh_models(&self) -> bool { self.set_config(&json!({"model":self.state.config.lock().unwrap().get("model").cloned().unwrap_or(Value::Null)})) }
    fn respond(&self, id: &str, answer: Value) {
        let Some(permission) = self.state.permissions.lock().unwrap().remove(id) else { return };
        let selected = answer.get("value").and_then(Value::as_str).and_then(|value| permission.options.get(value)).cloned();
        self.state.client().respond(&permission.wire, selected.map_or_else(|| json!({"outcome":{"outcome":"cancelled"}}), |option| json!({"outcome":{"outcome":"selected","optionId":option}})));
    }
    fn tool_kind(&self, id: &str) -> Option<&'static str> { self.state.kinds.lock().unwrap().get(id).map(|kind| match kind.as_str() { "read" => "read", "edit" => "edit", "search" => "search", "command" => "command", "web" => "web", _ => "other" }) }
    fn dispose(&self) {
        if self.state.disposed.swap(true, Ordering::SeqCst) { return }
        self.state.answer_all();
        self.state.client().kill();
    }
}

impl Adapter for DshAdapter {
    fn supports_idle_resume(&self) -> bool { true }
    fn id(&self) -> &str { "dsh" }
    fn display_name(&self) -> &str { "DeepSeek Harness" }
    fn capabilities(&self) -> Capabilities { Capabilities { supports_steer:false, supports_follow_up:false, supports_thinking_level:true, supports_compact:false, supports_extensions:false, supports_interactive_requests:true, supports_rename:false, supports_model_selection:true, supports_fork:false, supports_branches:false, supports_read_only_open:false, read_only_harness:false, supports_account_selection:false, supports_handoff:false, supports_rewind:false, supports_html_render:true, supports_queue_edit:false, read_only_steering:false, supports_permission_mode:false, supports_thinking_default:false, supports_agent_selection:false, supports_resume_command:false, jobs_survive_restart:false, supports_project_folders:true, web_only:false } }
    fn project_catalog(&self, _cwd: &Path) -> Option<Value> {
        let models = self.model_cache.lock().unwrap().clone();
        // ACP has no session-less model call. Do not invent a default that the agent has not stated.
        Some(json!({"models":models,"agents":[],"thinkingLevels":[],"defaultModel":null}))
    }
    fn default_model(&self, _cwd: &Path) -> Option<Value> { None }
    fn history(&self, cwd: &Path, id: &str) -> Vec<Value> { self.transcript_shared(cwd, id).map(|items| (*items).clone()).unwrap_or_default() }
    fn transcript_shared(&self, cwd: &Path, id: &str) -> Option<std::sync::Arc<Vec<Value>>> { parsed_session(&self.agent(), cwd, id).map(|parsed| parsed.items.clone()) }
    fn search_stamp(&self, cwd: &Path, id: &str) -> Option<String> {
        let (file, _, _) = log_file(&session_dir(&self.agent(), cwd, id))?;
        crate::transcript_cache::stamp(&file).map(|(size, mtime)| format!("{size}:{mtime}"))
    }
    fn stored_title(&self, cwd: &Path, id: &str) -> Option<String> { parsed_session(&self.agent(), cwd, id)?.title.clone() }
    fn native_usage(&self, cwd: &Path, id: &str) -> Vec<UsageEntry> {
        parsed_session(&self.agent(), cwd, id).map(|parsed| (*parsed.entries).clone()).unwrap_or_default().into_iter().map(|entry|UsageEntry {
            at:entry.get("at").and_then(Value::as_i64).unwrap_or(0),
            model:entry.get("model").and_then(Value::as_str).map(str::to_string),
            input:entry.get("input").and_then(Value::as_i64).unwrap_or(0),
            cached_input:entry.get("cachedInput").and_then(Value::as_i64).unwrap_or(0),
            cache_write:entry.get("cacheWrite").and_then(Value::as_i64).unwrap_or(0),
            output:entry.get("output").and_then(Value::as_i64).unwrap_or(0),
            cost:entry.get("cost").and_then(Value::as_f64),
        }).collect()
    }
    fn recent_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        let agent = self.agent();
        let roots = roots.iter().map(|root| realpath(root)).collect::<Vec<_>>();
        let mut candidates = Vec::new();
        for group in agent.join("sessions").read_dir().into_iter().flatten().flatten() {
            let Ok(group) = group.file_type().map(|kind| kind.is_dir()).map(|_| group) else { continue };
            for session in group.path().read_dir().into_iter().flatten().flatten() {
                if !session.file_type().is_ok_and(|kind| kind.is_dir()) || !dsh_transcript::is_session_id(&session.file_name().to_string_lossy()) { continue }
                let Some((file, size, zstd)) = log_file(&session.path()) else { continue };
                let Some(mtime) = std::fs::metadata(&file).ok().and_then(|meta| meta.modified().ok()).and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|time| time.as_millis() as i64) else { continue };
                candidates.push((mtime, file, size, zstd));
            }
        }
        candidates.sort_by_key(|(mtime, _, _, _)| std::cmp::Reverse(*mtime));
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for (mtime, file, size, zstd) in candidates {
            if out.len() >= limit { break }
            let Some(head) = head_of(&file, size, zstd) else { continue };
            if head.header.get("origin").and_then(Value::as_str) == Some("subagent") { continue }
            let Some(cwd) = head.header.get("cwd").and_then(Value::as_str) else { continue };
            let folder = realpath(Path::new(cwd));
            if !roots.is_empty() && !roots.iter().any(|root| folder.starts_with(root)) { continue }
            let id = head.header.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if id.is_empty() || !seen.insert(id.clone()) { continue }
            out.push(SessionRow { native_id:id, title:head.title.or(head.prompt).unwrap_or_else(|| "New chat".into()), cwd:Some(cwd.into()), updated_at:Some(last_said(&file, size, zstd).unwrap_or(mtime)) });
        }
        out
    }
    fn open(&self, resume: Option<&str>, cwd: &Path, options: OpenChat) -> (Box<dyn LiveChat>, UnboundedReceiver<HarnessEvent>) {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        let Ok((connection, updates)) = self.spawn(cwd) else {
            let _ = events.send(HarnessEvent::Fatal { message:"DeepSeek Harness could not start".into() });
            return (Box::new(BrokenChat { message:"DeepSeek Harness could not start".into(), events }), rx);
        };
        let state = Arc::new(DshState {
            native_id:Mutex::new(resume.unwrap_or_default().into()), connection:Mutex::new(connection.clone()), accepting:AtomicBool::new(false), ready:Notify::new(), ready_done:AtomicBool::new(false), ready_signal:Mutex::new(None), failed:Mutex::new(None), disposed:AtomicBool::new(false),
            events, cwd:cwd.to_path_buf(), agent:self.agent(), config:Mutex::new(json!({"model":null,"thinkingLevel":null,"models":[],"thinkingLevels":[]})), models:Mutex::new(ModelCatalog::default()), images:AtomicBool::new(false),
            tools:Mutex::new(HashMap::new()), kinds:Mutex::new(HashMap::new()), open_tools:Mutex::new(HashSet::new()), permissions:Mutex::new(HashMap::new()), reading:Mutex::default(),
            flow:AtomicBool::new(false), assistant_open:AtomicBool::new(false), streamed:Mutex::new(Streamed::default()), committed:Mutex::new(None), commit_at:Mutex::new(None), commit_wake:tokio::sync::Notify::new(), own_turn:AtomicBool::new(false), woke:AtomicBool::new(false), own_idle:AtomicBool::new(false), turn_open:AtomicBool::new(false), turn_error:Mutex::new(None), usage_cache:Mutex::new(None), resume_capable:AtomicBool::new(false),
        });
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        *state.ready_signal.lock().unwrap() = Some(ready_tx);
        let chat = DshChat { state:state.clone() };
        tokio::spawn(drive(self.clone(), state.clone(), connection, updates, cwd.to_path_buf(), options.tool_env.unwrap_or_default(), resume.map(str::to_string)));
        if !options.deferred {
            // An ordinary open's first snapshot has DSH's real defaults; a deferred resume gets its log now.
            // Waiting here must not pin a worker's runtime: `drive` performs the handshake
            // asynchronously, and must start before this bounded readiness wait returns.
            let _ = tokio::task::block_in_place(|| ready_rx.recv_timeout(READY));
        }
        (Box::new(chat), rx)
    }
    fn status(&self) -> HarnessStatus {
        // The manager's discovery is asynchronous on the UI side; the CLI probe is bounded and never starts ACP stdio.
        let cwd = &self.home;
        let status = || HarnessStatus { id:"dsh".into(), display_name:self.display_name().into(), base_id:None, available:true, version:None, version_detail:None, reason:None, warnings:Vec::new(), capabilities:self.capabilities(), overrides:[("DSH_HOME".into(),json!(if self.env.iter().any(|(key, _)| key == "DSH_HOME") { "set" } else { "unset" }))].into_iter().collect(), accent:"ok".into() };
        let Ok((ok, version, _)) = execute(&self.command, &["--version".into()], cwd, &self.child_env(), PROBE) else { return HarnessStatus { available:false, reason:Some("The dsh CLI is not installed. Install DeepSeek Harness, then run it once and sign in.".into()), ..status() } };
        if !ok { return HarnessStatus { available:false, reason:Some("The dsh CLI is not installed. Install DeepSeek Harness, then run it once and sign in.".into()), ..status() } }
        let version = version.lines().find(|line| !line.trim().is_empty()).unwrap_or("").trim().to_string();
        *self.version.lock().unwrap() = Some(version.clone());
        let setup = format!("{} plugin --profile acp add @deepseek-ai/dsh-acp-app{}", self.command, if version.is_empty() { String::new() } else { format!("@{version}") });
        let mut out = HarnessStatus { version:(!version.is_empty()).then_some(version.clone()), version_detail:(!version.is_empty()).then_some(version), ..status() };
        let Ok((ok, _, stderr)) = execute(&self.command, &["--profile".into(), "acp".into(), "--help".into()], cwd, &self.child_env(), PROBE) else {
            out.available = false; out.reason = Some("The DeepSeek Harness ACP profile did not start. Run `dsh --profile acp --help` in a terminal to see why.".into()); return out
        };
        if stderr.contains("cannot resolve profile bundle") || stderr.contains("skipping profile bundle") || !ok {
            out.available = false;
            out.reason = Some(if stderr.contains("bundle") { format!("DeepSeek Harness's ACP profile is not installed. Run `{setup}` once.") } else { "The DeepSeek Harness ACP profile did not start. Run `dsh --profile acp --help` in a terminal to see why.".into() });
            return out;
        }
        let package = self.agent().join("profiles/acp/node_modules/@deepseek-ai/dsh-acp-app/package.json");
        let bundle = std::fs::read(package).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).and_then(|value| value.get("version").and_then(Value::as_str).map(str::to_string));
        if let Some(bundle) = bundle.filter(|bundle| !out.version.as_ref().is_some_and(|version| bundle == version)) {
            let reason = format!("The ACP profile's bundle is {bundle} but dsh is {}; reinstall it with `{setup}`.", out.version.clone().unwrap_or_default());
            out.available = false;
            out.reason = Some(reason.clone());
            out.warnings.push(reason);
        }
        out
    }
}
struct BrokenChat { message: String, events: UnboundedSender<HarnessEvent> }
impl LiveChat for BrokenChat {
    fn native_id(&self) -> String { String::new() }
    fn prompt(&self, _: String, _: Option<&'static str>) { let _ = self.events.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:self.message.clone() }); let _ = self.events.send(HarnessEvent::Settled); }
    fn stop(&self) {}
}

async fn drive(adapter: DshAdapter, state: Arc<DshState>, mut connection: Arc<Connection>, mut updates: UnboundedReceiver<In>, cwd: PathBuf, tool_env: Vec<(String, String)>, resume: Option<String>) {
    loop {
        let init = match adapter.initialize(&connection).await {
            Ok(init) => init,
            Err((message, flow_failed)) => {
                if flow_failed {
                    adapter.flow_disabled.store(true, Ordering::SeqCst);
                    match adapter.spawn(&cwd) {
                        Ok((fallback, receiver)) => { *state.connection.lock().unwrap() = fallback.clone(); connection = fallback; updates = receiver; continue }
                        Err(error) => { state.ready_now(Some(format!("DeepSeek Harness could not restart without acp-flow: {error}"))); return }
                    }
                }
                state.ready_now(Some(connection.client.explained(&message)));
                return;
            }
        };
        let probe = crate::acp::probe_from(&init);
        state.images.store(probe.image, Ordering::SeqCst);
        state.flow.store(init.get("agentCapabilities").and_then(|caps| caps.get("_meta")).and_then(|meta| meta.get("acp-flow")).is_some_and(Value::is_object), Ordering::SeqCst);
        if probe.resume_session { state.resume_capable.store(true, Ordering::SeqCst); }
        if resume.is_some() && !probe.resume_session { state.ready_now(Some("This DeepSeek Harness build cannot resume ACP sessions".into())); return }
        let mut servers = crate::tool_launch::generic_acp_servers(&tool_env, probe.mcp_http);
        // DSH launches its bridges through a real absolute executable, not the agent's PATH.
        if let Some(node) = adapter.node() {
            for server in servers.iter_mut().filter(|server| server.get("command").and_then(Value::as_str) == Some("node")) { server["command"] = json!(node); }
        }
        let method = if resume.is_some() { "session/resume" } else { "session/new" };
        let mut params = json!({"cwd":cwd.to_string_lossy(),"mcpServers":servers});
        if let Some(id) = resume.as_deref() { params["sessionId"] = json!(id); }
        let result = match connection.client.call_with_timeout(method, params, READY).await {
            Ok(result) => result,
            Err(error) => { state.ready_now(Some(connection.client.explained(&error))); return }
        };
        let native = resume.clone().unwrap_or_else(|| result.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string());
        if !dsh_transcript::is_session_id(&native) { state.ready_now(Some("DeepSeek Harness did not name a session".into())); return }
        *state.native_id.lock().unwrap() = native;
        *state.models.lock().unwrap() = ModelCatalog::from(result.get("configOptions").unwrap_or(&Value::Null));
        state.accepting.store(true, Ordering::SeqCst);
        // The first config event does not double-publish: it tells every client the session's actual defaults.
        *state.config.lock().unwrap() = state.models.lock().unwrap().config();
        state.send(HarnessEvent::Session { native_id:state.native_id.lock().unwrap().clone() });
        state.send(HarnessEvent::Config { config:state.config.lock().unwrap().clone() });
        // A resumed chat has no prompt result to prompt its first durable usage read.
        state.send(HarnessEvent::AssistantEnd { text:String::new(), thinking:String::new(), error:None, usage:None });
        if resume.is_some() { state.send(HarnessEvent::Ready); }
        if let Some(models) = state.config.lock().unwrap().get("models").and_then(Value::as_array).cloned() { *adapter.model_cache.lock().unwrap() = models; }
        break;
    }
    let client = state.client();
    let folding = state.clone();
    client.fold_frames(move |event| match event {
        In::Notify { method, params } if method == FLOW_METHOD => folding.on_flow(&params),
        In::Notify { method, params } if method == "session/update" => {
            if !params.get("sessionId").and_then(Value::as_str).is_some_and(|id|id != folding.native_id.lock().unwrap().as_str()) {
                if let Some(update) = dsh_transcript::update_of(&json!({"method":method,"params":params})) { folding.on_update(update); }
            }
        }
        In::Request { id, method, params } if method == "session/request_permission" => permission(&folding,id,&params),
        In::Request { id, method, .. } => folding.client().refuse(&id,&method),
        _ => {}
    });
    // Prompts wait for this, so the sink is in place first: an answer that came before it settled its turn ahead of the
    // turn's own words, which were still queued for the loop below.
    state.ready_now(None);
    loop {
        let deadline = state.commit_at.lock().unwrap().as_ref().map(|at| tokio::time::Instant::from_std(*at));
        let commit = async { if let Some(deadline) = deadline { tokio::time::sleep_until(deadline).await } else { std::future::pending::<()>().await } };
        tokio::select! {
            _ = state.commit_wake.notified() => {}
            _ = commit => {
                if state.commit_at.lock().unwrap().is_some_and(|at| Instant::now() >= at) { state.commit_due(); }
            }
            incoming = updates.recv() => {
                let Some(incoming) = incoming else { break };
                match incoming {
                    // Frames queued before the live sink was installed still need the usual fold.
                    In::Notify { method, params } if method == FLOW_METHOD => state.on_flow(&params),
                    In::Notify { method, params } if method == "session/update" => {
                        if !params.get("sessionId").and_then(Value::as_str).is_some_and(|id|id != state.native_id.lock().unwrap().as_str()) {
                            if let Some(update) = dsh_transcript::update_of(&json!({"method":method,"params":params})) { state.on_update(update); }
                        }
                    }
                    In::Request { id, method, params } if method == "session/request_permission" => permission(&state, id, &params),
                    In::Request { id, method, .. } => state.client().refuse(&id, &method),
                    _ => {}
                }
            }
        }
    }
    if !state.disposed.load(Ordering::SeqCst) {
        state.answer_all();
        let error = connection.client.explained("DeepSeek Harness stopped unexpectedly");
        if state.turn_open.load(Ordering::SeqCst) { state.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:error.clone() }); state.complete_turn(); }
        state.send(HarnessEvent::Fatal { message:error });
    }
}

fn permission(state: &DshState, wire: Value, params: &Value) {
    let choices = params.get("options").and_then(Value::as_array).into_iter().flatten().take(16).filter_map(|entry| {
        let id = entry.get("optionId").and_then(Value::as_str)?.to_string();
        let name = entry.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
        Some((id, name))
    }).collect::<Vec<_>>();
    let request_id = format!("perm:{}", wire.as_str().map(str::to_string).unwrap_or_else(|| wire.to_string()));
    if choices.is_empty() { state.client().respond(&wire, json!({"outcome":{"outcome":"cancelled"}})); return }
    let call = params.get("toolCall").unwrap_or(&Value::Null);
    let known = call.get("toolCallId").and_then(Value::as_str).and_then(|id| state.tools.lock().unwrap().get(id).cloned());
    let raw = known.as_ref().map(|(_, args)| args).or_else(|| call.get("rawInput").and_then(Value::as_object).map(|_| call.get("rawInput").unwrap()));
    let message = raw.map(|args| args.to_string().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(500).collect());
    let title = known.as_ref().map(|(name, _)| name.as_str()).or_else(|| call.get("title").and_then(Value::as_str)).unwrap_or("Allow this?");
    state.permissions.lock().unwrap().insert(request_id.clone(), Permission { wire, options:choices.iter().map(|(id, name)| (name.clone(), id.clone())).collect() });
    state.send(HarnessEvent::Request(InteractionRequest { id:request_id, kind:"select".into(), title:title.into(), message, options:Some(choices.into_iter().map(|(_, name)| name).collect()), option_details:None, secret:None, created_at:crate::chats::now_ms() }));
}

#[cfg(test)]
mod listing {
    use super::*;

    #[test]
    fn a_session_is_dated_by_its_last_message_and_listed_from_a_folder_inside_the_root() {
        let scratch = crate::testing::Scratch::new("dsh-listing");
        let project = scratch.path.join("code/project");
        std::fs::create_dir_all(&project).unwrap();
        let dsh = scratch.path.join("home/.dsh");
        let session = dsh.join("sessions/--project--/s-1");
        std::fs::create_dir_all(&session).unwrap();
        let said = 1_790_000_000_000i64;
        let lines = [
            json!({"type":"session","version":4,"id":"s-1","createdAt":said - 1000,"cwd":project}),
            json!({"type":"user/message","time":said - 500,"data":{"content":"list me"}}),
            // Longer than the tail that is read, so the date comes from a log cut inside a frame.
            json!({"type":"tool/result","time":said - 100,"data":{"noise":(0..200_000).map(|n| (n * 7919 % 104_729).to_string()).collect::<String>()}}),
            json!({"type":"assistant/message","time":said,"data":{"content":"yes"}}),
            json!({"type":"session/end-seed","time":said + 432_000_000,"data":{}}),
        ];
        let bytes = lines.iter().flat_map(|line| zstd::encode_all(format!("{line}\n").as_bytes(), 1).unwrap()).collect::<Vec<_>>();
        assert!(bytes.len() as u64 > HEAD, "the log is longer than its tail");
        std::fs::write(session.join("session.v4.jsonl.zstd"), bytes).unwrap();
        let env = vec![("DSH_HOME".into(), dsh.to_string_lossy().into_owned())];
        let adapter = DshAdapter::new(scratch.path.join("home"), "dsh".into(), vec![], env, scratch.path.join("state"));
        let rows = adapter.recent_sessions(&[scratch.path.join("code")], 10);
        assert_eq!(rows.iter().map(|row| (row.native_id.as_str(), row.title.as_str(), row.updated_at)).collect::<Vec<_>>(), [("s-1", "list me", Some(said))]);
        assert!(adapter.recent_sessions(&[scratch.path.join("elsewhere")], 10).is_empty());
    }
}

#[cfg(test)]
mod live {
    use super::*;

    struct Scene {
        _scratch: crate::testing::Scratch,
        adapter: DshAdapter,
        state: PathBuf,
        chats: crate::chats::Chats,
        opened: Mutex<Vec<Arc<crate::chats::Chat>>>,
        workspace: awui_core::workspaces::WorkspaceInfo,
    }
    impl Scene {
        fn new(extra: &[(&str, &str)]) -> Self {
            let scratch = crate::testing::Scratch::new("dsh-live");
            let state = scratch.path.join("protocol.json");
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-dsh.mjs");
            assert!(fixture.is_file());
            let mut env = vec![
                ("DSH_HOME".into(), scratch.path.join("home/.dsh").to_string_lossy().into_owned()),
                ("FAKE_DSH_HOME".into(), scratch.path.join("home/.dsh").to_string_lossy().into_owned()),
                ("FAKE_DSH_STATE".into(), state.to_string_lossy().into_owned()),
            ];
            env.extend(extra.iter().map(|(key, value)| (key.to_string(), value.to_string())));
            let adapter = DshAdapter::new(scratch.path.join("home"), fixture.to_string_lossy().into_owned(), vec![], env, scratch.path.join("state"));
            std::fs::create_dir_all(scratch.path.join("home")).unwrap();
            let workspace = awui_core::workspaces::WorkspaceInfo { id:"w".into(), path:scratch.path.join("project").to_string_lossy().into_owned(), name:"project".into(), direnv:None };
            std::fs::create_dir_all(&workspace.path).unwrap();
            Self { adapter, state, chats:crate::chats::Chats::new(), opened:Mutex::new(Vec::new()), workspace, _scratch:scratch }
        }
        fn path(&self) -> &Path { Path::new(&self.workspace.path) }
        fn open(&self) -> Arc<crate::chats::Chat> {
            let chat = self.chats.create(&self.adapter, self.workspace.clone());
            self.opened.lock().unwrap().push(chat.clone());
            chat
        }
        async fn prompt(&self, chat: &Arc<crate::chats::Chat>, text: &str) {
            chat.send(text);
            self.wait(|| chat.status() == crate::chats::Status::Idle && chat.items().iter().any(|item|item["kind"]=="assistant"&&!item["text"].as_str().unwrap_or("").is_empty()), 8).await;
        }
        async fn wait(&self, done: impl Fn() -> bool, secs: u64) {
            let end = Instant::now() + Duration::from_secs(secs);
            while !done() && Instant::now() < end { tokio::time::sleep(Duration::from_millis(10)).await; }
            if !done() { eprintln!("DSH failure: items {:?}; fixture: {}",self.opened.lock().unwrap().iter().map(|chat|chat.items()).collect::<Vec<_>>(),std::fs::read_to_string(&self.state).unwrap_or_default()); }
            assert!(done(), "scene did not settle");
        }
        fn record(&self, key: &str) -> Vec<Value> {
            std::fs::read(&self.state).ok().and_then(|bytes|serde_json::from_slice::<Value>(&bytes).ok()).and_then(|value|value.get(key).and_then(Value::as_array).cloned()).unwrap_or_default()
        }
        fn assistants(chat: &Arc<crate::chats::Chat>) -> Vec<Value> { chat.items().into_iter().filter(|item|item["kind"]=="assistant").collect() }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_background_command_is_a_job_and_its_end_one_line_that_starts_the_next_turn() {
        // Only the acp-flow plugin reports a job's end, and DSH's own turn after it.
        let scene = Scene::new(&[]);
        let chat = scene.open();
        crate::testing::run_background_job(&chat, true).await;
        let id = chat.session_id().unwrap();
        crate::testing::expect_ended_job(&scene.adapter.history(scene.path(), id.trim_start_matches("dsh:")), true);
    }

    #[test]
    fn the_profile_overlay_copies_a_nested_bridge_and_never_copies_expressions() {
        let tree = json!([{"id":"tools","name":"cordis:group","config":[{"id":"acp","name":"@deepseek-ai/dsh-acp","inject":["acpAppStartup"],"config":{"provider":"p","model":"m"}}]}]);
        let row = bridge_row(&tree).unwrap();
        assert_eq!(flow_overlay(&row,"/x/acp-flow.mjs"),json!([{"id":"acp","disabled":true},{"insert":[{"id":"acp-flow","name":"/x/acp-flow.mjs","inject":["acpAppStartup"],"config":{"provider":"p","model":"m"}}]}]));
        assert!(bridge_row(&json!([{"id":"acp","name":"@someone/acp-bridge"}])).is_none());
        assert!(bridge_row(&json!([{"id":"acp","name":"@deepseek-ai/dsh-acp","disabled":true}])).is_none());
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            let scratch = crate::testing::Scratch::new("dsh-overlay");
            let file = scratch.path.join("nested/acp-flow.patch.yml");
            write_flow_overlay(&file, &row, "/x/acp-flow.mjs").unwrap();
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode(),0o100600);
            assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(file).unwrap()).unwrap()[0]["disabled"],true);
        }
    }

    #[test]
    fn the_native_log_belongs_to_its_own_session_and_project() {
        let scene = Scene::new(&[]);
        let id = "58e87db5-4578-4740-bf0b-b9621f3cc651";
        let dir = session_dir(&scene.adapter.agent(),scene.path(),id);
        std::fs::create_dir_all(&dir).unwrap();
        let events = vec![
            json!({"type":"session","version":4,"id":id,"cwd":scene.path().to_string_lossy()}),
            json!({"type":"user/message","time":1,"data":{"content":[{"type":"text","text":"hello"}]}}),
            json!({"type":"assistant/message","time":2,"data":{"message":{"content":[{"type":"text","text":"hi"}]},"usage":{"inputTokens":10,"outputTokens":12,"cacheReadTokens":100}}}),
            json!({"type":"session/title","data":{"title":"hello"}}),
        ];
        let mut bytes = Vec::new();
        for event in events { bytes.extend(zstd::stream::encode_all(format!("{event}\n").as_bytes(),1).unwrap()); }
        std::fs::write(dir.join("session.v4.jsonl.zstd"),&bytes).unwrap();
        std::fs::write(dir.join("meta.json"),b"{}").unwrap();
        let (title, items, usage, entries) = read_session(&scene.adapter.agent(),scene.path(),id).unwrap();
        assert_eq!(title.as_deref(),Some("hello"));
        assert_eq!(items.iter().map(|item|item["kind"].as_str().unwrap()).collect::<Vec<_>>(),["user","assistant"]);
        assert_eq!(usage.cached_input,100);
        assert_eq!(entries.len(),1);
        assert!(read_session(&scene.adapter.agent(),Path::new(&scene._scratch.path),id).is_none());
        assert!(read_session(&scene.adapter.agent(),scene.path(),"../etc/passwd").is_none());
    }

    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn the_discovered_profile_and_stale_bundle_have_the_same_warning() {
        let scene = Scene::new(&[]);
        let status = scene.adapter.status();
        assert!(status.available,"{:?}",status);
        assert_eq!(status.version.as_deref(),Some("0.2.2-alpha.3"));
        assert_eq!(status.overrides.get("DSH_HOME"),Some(&json!("set")));
        let package = scene.adapter.agent().join("profiles/acp/node_modules/@deepseek-ai/dsh-acp-app/package.json");
        std::fs::create_dir_all(package.parent().unwrap()).unwrap();
        std::fs::write(package,json!({"name":"@deepseek-ai/dsh-acp-app","version":"0.1.0"}).to_string()).unwrap();
        let warning = scene.adapter.status();
        assert!(!warning.available);
        assert!(warning.reason.as_deref().is_some_and(|reason|reason.contains("bundle is 0.1.0")));
        assert!(warning.warnings.join(" ").contains("bundle is 0.1.0"));
        assert!(warning.warnings.join(" ").contains("plugin --profile acp add"));
        let missing = DshAdapter::new(scene._scratch.path.clone(),scene._scratch.path.join("missing").to_string_lossy().into_owned(),vec![],scene.adapter.env.clone(),scene.adapter.state_dir.clone());
        assert!(!missing.status().available);
        assert!(missing.status().reason.unwrap().contains("not installed"));
    }

    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn a_prompt_carries_acp_image_blocks_and_missing_images_refuse() {
        let scene = Scene::new(&[("FAKE_DSH_IMAGES","1"),("AWUI_DSH_FLOW","0")]);
        let chat = scene.open();
        scene.wait(||chat.session_id().is_some(),8).await;
        chat.send_with_images("show",vec![json!({"type":"image","data":"aRVSVDI=","mimeType":"image/jpeg","id":"inline"})]);
        scene.wait(||scene.record("promptBlocks").len() == 1,8).await;
        let blocks = scene.record("promptBlocks");
        assert_eq!(blocks[0][0],json!({"type":"image","mimeType":"image/jpeg","data":"aRVSVDI="}));
        assert_eq!(blocks[0][1],json!({"type":"text","text":"show"}));
        chat.send_with_images("invalid",vec![json!({"type":"image","id":"missing-ref","mimeType":"image/png"})]);
        scene.wait(||chat.items().iter().any(|item|item["text"]=="an attached image is missing"),8).await;
        assert_eq!(scene.record("promptBlocks").len(),1,"an unresolved stored image must not reach the prompt");
        chat.dispose("done");
    }

    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn a_reference_only_attachment_obeys_the_initial_image_capability() {
        let scene = Scene::new(&[("AWUI_DSH_FLOW","0")]);
        let chat = scene.open();
        scene.wait(||chat.session_id().is_some(),8).await;
        let reference = awui_core::image_store::remember_image("image/jpeg", "aRVSVDI=").expect("stored fixture image");
        chat.send_with_images("the ref must be refused",vec![reference]);
        scene.wait(||chat.items().iter().any(|item|item["text"]=="This DeepSeek Harness build cannot take images"),8).await;
        assert!(scene.record("promptBlocks").is_empty(), "the build's no-images declaration means no reference may reach ACP");
        chat.dispose("done");
    }

    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn stock_turns_usage_config_and_a_native_resume_share_one_log() {
        let scene = Scene::new(&[("AWUI_DSH_FLOW","0")]);
        assert!(scene.adapter.project_catalog(scene.path()).unwrap()["models"].as_array().unwrap().is_empty());
        let chat = scene.open();
        assert_eq!(chat.snapshot()["config"]["model"],"deepseek-official/deepseek-v4-flash");
        assert_eq!(chat.snapshot()["config"]["thinkingLevel"],"high");
        assert_eq!(chat.snapshot()["config"]["models"].as_array().unwrap().len(),3);
        assert!(scene.adapter.project_catalog(scene.path()).is_some());
        scene.prompt(&chat,"hello there").await;
        assert_eq!(scene.adapter.history(scene.path(),&chat.session_id().unwrap().split_once(':').unwrap().1.to_string()).iter().map(|item|item["kind"].as_str().unwrap()).collect::<Vec<_>>(),["user","assistant"]);
        assert_eq!(chat.snapshot()["usage"],json!({"turns":1,"steps":1,"input":10,"cachedInput":100,"cacheWrite":0,"output":12,"cost":null,"llmMs":chat.snapshot()["usage"]["llmMs"],"ttftMs":chat.snapshot()["usage"]["ttftMs"]}));
        assert_eq!(chat.snapshot()["context"],json!({"tokens":122,"window":1_000_000,"percent":0}));
        let id = chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        assert_eq!(scene.adapter.usage_entries(scene.path(),&id).unwrap()[0]["input"],10);
        assert_eq!(scene.adapter.recent_sessions(&[scene.path().to_path_buf()],10).len(),1);
        assert_eq!(chat.set_config(&json!({"thinkingLevel":"xhigh"})).unwrap_err(),(422,"config_rejected"));
        chat.set_config(&json!({"thinkingLevel":"low"})).unwrap();
        scene.wait(||chat.snapshot()["config"]["thinkingLevel"]=="low",3).await;
        chat.set_config(&json!({"model":"opencode-go/deepseek-v4.1-flash"})).unwrap();
        scene.wait(||chat.snapshot()["config"]["model"]=="opencode-go/deepseek-v4.1-flash",3).await;
        assert_eq!(scene.record("setConfig")[1],json!({"configId":"model","value":"[\"opencode-go\",\"deepseek-v4.1-flash\"]"}));
        assert_eq!(scene.record("setConfig").len(),2);
        chat.dispose("done");
        let resumed = scene.chats.create_with(&scene.adapter,scene.workspace.clone(),Some(&id),scene.adapter.history(scene.path(),&id));
        assert_eq!(resumed.session_id().unwrap().split_once(':').unwrap().1.to_string(),id);
        assert_eq!(resumed.items().iter().filter(|item|item["kind"]=="user").count(),1);
        // A deferred resume already has its file's usage. Wait for this session's idle
        // handshake, not a historical assistant row, before continuing the native log.
        scene.wait(||resumed.status()==crate::chats::Status::Idle && resumed.snapshot()["config"]["model"].is_string(),3).await;
        assert_eq!(resumed.snapshot()["usage"]["turns"],1);
        assert_eq!(resumed.talked_at(),None,"opening a session is not talking in it");
        resumed.send_with_images("image please",vec![json!({"mimeType":"image/png","data":"aGk="})]);
        assert!(resumed.items().iter().any(|item|item["kind"]=="notice"&&item["text"].as_str().is_some_and(|text|text.contains("cannot take images"))));
        assert_eq!(scene.record("prompts"),vec![json!("hello there")]);
        scene.prompt(&resumed,"and again").await;
        assert_eq!(resumed.snapshot()["usage"]["turns"],2);
        assert_eq!(scene.record("prompts"),vec![json!("hello there"),json!("and again")]);
        resumed.dispose("done");
    }

    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn tools_diffs_thoughts_permissions_failures_and_cancel_are_harness_events() {
        let scene = Scene::new(&[("AWUI_DSH_FLOW","0")]);
        let chat = scene.open();
        scene.prompt(&chat,"use the tool").await;
        assert_eq!(chat.items().iter().map(|item|item["kind"].as_str().unwrap()).collect::<Vec<_>>(),["user","assistant","tool","assistant"]);
        let tool = chat.items().into_iter().find(|item|item["kind"]=="tool").unwrap();
        assert_eq!(tool["category"],"read");
        assert_eq!(tool["output"],"file.txt");
        assert_eq!(tool["summary"],"README.md");
        scene.prompt(&chat,"think about it").await;
        assert_eq!(Scene::assistants(&chat).last().unwrap()["thinking"],"hmm");
        scene.prompt(&chat,"diff the file").await;
        let tool = chat.items().into_iter().rev().find(|item|item["kind"]=="tool").unwrap();
        assert_eq!(tool["diffStat"],json!({"added":1,"removed":1}));
        assert!(tool["diff"]["lines"].as_array().unwrap().iter().any(|line|line["kind"]=="add"&&line["text"]=="b"));
        scene.prompt(&chat,"fail now").await;
        assert_eq!(chat.items().iter().filter(|item|item["kind"]=="notice").last().unwrap()["text"],"boom");
        assert_eq!(scene.record("prompts").last(),Some(&json!("fail now")));
        chat.send("ask to make a file");
        scene.wait(||chat.pending_requests().len()==1,3).await;
        let pending = chat.pending_requests()[0].clone();
        assert_eq!(pending["title"],"bash");
        assert_eq!(pending["options"],json!(["Allow once","Reject"]));
        assert!(pending["message"].as_str().is_some_and(|text|text.contains("touch made.txt")));
        assert!(chat.answer(pending["id"].as_str().unwrap(),json!({"kind":"select","value":"Allow once"}),None).is_ok());
        scene.wait(||chat.status()==crate::chats::Status::Idle,3).await;
        assert_eq!(scene.record("permissions")[0],json!({"outcome":"selected","optionId":"allow-once"}));
        assert_eq!(chat.items().iter().filter(|item|item["kind"]=="tool").last().unwrap()["output"],"made");
        chat.send("ask to make a file");
        scene.wait(||chat.pending_requests().len()==1,3).await;
        let id = chat.pending_requests()[0]["id"].as_str().unwrap().to_string();
        chat.answer(&id,json!({"kind":"select","value":"Reject"}),None).unwrap();
        scene.wait(||chat.status()==crate::chats::Status::Idle,3).await;
        assert_eq!(scene.record("permissions")[1],json!({"outcome":"selected","optionId":"reject-once"}));
        assert_eq!(chat.items().iter().filter(|item|item["kind"]=="tool").last().unwrap()["status"],"error");
        chat.send("slow please");
        scene.wait(||Scene::assistants(&chat).iter().any(|item|item["text"].as_str().is_some_and(|text|text.contains("slow"))),3).await;
        chat.abort();
        scene.wait(||chat.status()==crate::chats::Status::Idle,3).await;
        scene.wait(||scene.record("cancels").len()==1,3).await;
        chat.dispose("done");
    }

    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn mcp_http_and_stdio_follow_the_advertised_capability() {
        for http in [true,false] {
            let env = if http { vec![] } else { vec![("FAKE_DSH_MCP_HTTP","0")] };
            let scene = Scene::new(&env);
            let (live, _events) = scene.adapter.open(None,scene.path(),OpenChat { tool_env:Some(vec![
                ("AWUI_RENDER_URL".into(),"http://127.0.0.1:4783/api/render".into()),("AWUI_RENDER_TOKEN".into(),"r0ken".into()),
                ("AWUI_ORCH_URL".into(),"http://127.0.0.1:4783/api/orchestration".into()),("AWUI_ORCH_TOKEN".into(),"t0ken".into()),
            ]),..OpenChat::default() });
            let servers = scene.record("mcps").pop().unwrap();
            assert_eq!(servers[0]["name"],"awui");
            assert!(servers[0]["command"].as_str().is_some_and(|command|Path::new(command).is_absolute()));
            assert_eq!(servers[0]["env"],json!([{"name":"AWUI_RENDER_URL","value":"http://127.0.0.1:4783/api/render"},{"name":"AWUI_RENDER_TOKEN","value":"r0ken"}]));
            if http { assert_eq!(servers[1],json!({"name":"awui-orchestrate","type":"http","url":"http://127.0.0.1:4783/api/orchestration/mcp","headers":[{"name":"Authorization","value":"Bearer t0ken"}]})); }
            else { assert_eq!(servers[1]["type"],"stdio"); assert_eq!(servers[1]["env"][1]["value"],"t0ken"); }
            live.dispose();
        }
    }


    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn acp_flow_streams_once_reconciles_messages_and_falls_back_once() {
        for (prompt, text, thinking) in [("paced hello","dsh says paced hello",""),("think about it","dsh says think about it","hmm"),("cut it","dsh says cut it","")] {
            let scene = Scene::new(&[]);
            let chat = scene.open();
            chat.send(prompt);
            scene.wait(||chat.status()==crate::chats::Status::Idle&&Scene::assistants(&chat).iter().any(|item|item["text"]==text),3).await;

            let answers = Scene::assistants(&chat);
            assert_eq!(answers.len(),1);
            assert_eq!(answers[0]["text"],text);
            assert_eq!(answers[0]["thinking"],thinking);
            assert_eq!(answers[0]["streaming"],false);
            assert!(!serde_json::to_string(&chat.items()).unwrap().contains("stray"));
        }
        let scene = Scene::new(&[]);
        let chat = scene.open();
        scene.prompt(&chat,"retry once").await;
        let answers = Scene::assistants(&chat);
        assert_eq!(answers.len(),2);
        assert_eq!(answers[0]["text"],"dsh says ret");
        assert!(answers[0]["error"].as_str().unwrap_or("").contains("attempt failed"));
        assert_eq!(answers[1]["text"],"dsh says retry once");
        scene.prompt(&chat,"use the tool").await;
        assert_eq!(chat.items().iter().skip(3).map(|item|item["kind"].as_str().unwrap()).collect::<Vec<_>>(),["user","assistant","tool","assistant"]);
        assert_eq!(scene.record("patches").len(),1);
        chat.dispose("done");

        let scene = Scene::new(&[("FAKE_DSH_FLOW_BROKEN","1")]);
        let started = Instant::now();
        let chat = scene.open();
        assert!(started.elapsed()<Duration::from_secs(10));
        scene.prompt(&chat,"hello there").await;
        assert_eq!(scene.record("patches").len(),1);
        let second = scene.open();
        scene.prompt(&second,"hello again").await;
        assert_eq!(scene.record("patches").len(),1);
        chat.dispose("done"); second.dispose("done");
    }

    /// Every JSON-RPC response used to close the open turn: a config answer mid-run settled it.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_config_answer_during_a_turn_does_not_settle_it() {
        let scene = Scene::new(&[("AWUI_DSH_FLOW","0")]);
        let (live, mut events) = scene.adapter.open(None, scene.path(), OpenChat::default());
        let session = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match events.recv().await {
                    Some(HarnessEvent::Session { .. }) => return true,
                    Some(_) => {}
                    None => return false,
                }
            }
        }).await;
        assert!(matches!(session, Ok(true)), "the chat opens a session");
        let slow = format!("slow {}", "x".repeat(200));
        live.prompt(slow, None);
        let started = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                match events.recv().await {
                    Some(HarnessEvent::AssistantDelta { .. }) => return true,
                    Some(_) => {}
                    None => return false,
                }
            }
        }).await;
        assert!(matches!(started, Ok(true)), "the slow turn started streaming");
        assert!(live.set_config(&json!({"thinkingLevel":"low"})), "a config change is accepted");
        scene.wait(|| scene.record("setConfig").len()==1, 3).await;
        // The config response landed mid-turn; the turn is still streaming its 200 characters.
        tokio::time::sleep(Duration::from_millis(120)).await;
        let mut settled = false;
        while let Ok(event) = events.try_recv() {
            if matches!(event, HarnessEvent::Settled) { settled = true; }
        }
        assert!(!settled, "a config response must not settle a running turn");
        let end = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match events.recv().await {
                    Some(HarnessEvent::Settled) => return true,
                    Some(_) => {}
                    None => return false,
                }
            }
        }).await;
        assert!(matches!(end, Ok(true)), "the real turn end settles it");
        live.dispose();
    }

    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn a_thinking_pick_applies_before_set_config_returns() {
        let scene = Scene::new(&[("AWUI_DSH_FLOW","0")]);
        let chat = scene.open();
        assert_eq!(chat.snapshot()["config"]["thinkingLevel"],"high");
        chat.set_config(&json!({"thinkingLevel":"max"})).unwrap();
        assert_eq!(chat.snapshot()["config"]["thinkingLevel"],"max");
        assert_eq!(scene.record("setConfig").last(),Some(&json!({"configId":"reasoning_effort","value":"max"})));
        chat.set_config(&json!({"model":"opencode-go/deepseek-v4.1-flash"})).unwrap();
        assert_eq!(chat.snapshot()["config"]["model"],"opencode-go/deepseek-v4.1-flash");
        assert_eq!(chat.snapshot()["config"]["thinkingLevel"],"max");
        chat.dispose("done");
    }
}

