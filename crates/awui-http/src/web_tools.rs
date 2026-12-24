//! Proxies the user's installed `pi-web-access` MCP server (dist/mcp-cli.js) over stdio,
//! one lazy child for the whole server, so every harness gets `web_search`, `fetch_content`
//! and `get_search_content` through awui's orchestration catalogue. Locating the package
//! and deciding which harnesses get the tools are pure functions; the class only owns the
//! child, bounded JSON-RPC lines, per-chat rate limits, concurrency and timeouts.
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use awui_core::config::Env;
use awui_core::user_config::UserConfig;
use serde_json::{Map, Value, json};

/// Per-chat tool credentials never reach the shared web child.
const PER_CHAT_ENV_KEYS: [&str; 6] = ["AWUI_RENDER_TOKEN", "AWUI_RENDER_URL", "AWUI_RENDER_TOOLS_FILE", "AWUI_ORCH_TOKEN", "AWUI_ORCH_URL", "AWUI_ORCH_TOOLS_FILE"];

/// How long one search or fetch may run before awui cancels it.
pub const WEB_TIMEOUT_MS: u64 = 30_000;
/// A batch call (several queries or URLs) gets twice as long.
pub const WEB_BATCH_TIMEOUT_MS: u64 = 60_000;
/// A child with no call for this long is stopped; the next call starts it again.
pub const WEB_IDLE_MS: u64 = 10 * 60_000;
/// Result text awui hands the model, past which the rest is cut with a note.
pub const WEB_MAX_RESULT_CHARS: usize = 20_000;
pub const WEB_MAX_QUERIES: usize = 4;
pub const WEB_MAX_URLS: usize = 4;
/// Most web calls one chat may make a minute.
pub const WEB_RATE_PER_MINUTE: usize = 20;
/// Most web calls the shared child runs at once; others queue within their timeout.
pub const WEB_MAX_CONCURRENT: usize = 4;
/// One stdout line longer than this is not an MCP frame; the child is killed rather than buffered further.
pub const WEB_MAX_LINE_CHARS: usize = 8 * 1024 * 1024;

const MCP_PROTOCOL_VERSION: &str = "2025-06-18";
const INIT_TIMEOUT_MS: u64 = 10_000;
const CLIENT_NAME: &str = "awui";
const CLIENT_VERSION: &str = "1";

/// A web tool call's failure, with the HTTP status and error code the reference gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}
impl WebError {
    fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self { Self { status, code, message: message.into() } }
}

/// The pi-web-access MCP entry script, or None when the package is not installed.
pub fn find_web_access(env: &Env, home: &Path) -> Option<PathBuf> {
    if let Some(override_path) = env.get("AWUI_WEB_ACCESS").map(str::trim).filter(|value| !value.is_empty()) {
        let resolved = if let Some(rest) = override_path.strip_prefix('~') { home.join(rest.trim_start_matches('/')) } else { PathBuf::from(override_path) };
        return resolved.exists().then_some(resolved);
    }
    let agent_dir = pi_agent_dir(env, home);
    for candidate in [
        agent_dir.join("npm").join("node_modules").join("pi-web-access").join("dist").join("mcp-cli.js"),
        agent_dir.join("node_modules").join("pi-web-access").join("dist").join("mcp-cli.js"),
    ] {
        if candidate.exists() { return Some(candidate); }
    }
    None
}

/// The installed `node` on this machine's PATH (the child runs without the server's env).
fn find_node() -> Option<PathBuf> {
    let name = format!("node{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?).filter(|dir| !dir.as_os_str().is_empty()).filter_map(|dir| std::path::absolute(dir.join(&name)).ok()).find(|file| file.is_file())
}

fn pi_agent_dir(env: &Env, home: &Path) -> PathBuf {
    match env.get("PI_CODING_AGENT_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home.join(".pi").join("agent"),
    }
}

/// Whether Pi's own terminal has pi-web-access loaded: its settings.json lists it, or its npm folder exists.
pub fn pi_has_web_access(env: &Env, home: &Path) -> bool {
    let agent_dir = pi_agent_dir(env, home);
    if let Ok(text) = std::fs::read_to_string(agent_dir.join("settings.json"))
        && let Ok(raw) = serde_json::from_str::<Value>(&text)
        && let Some(packages) = raw.get("packages").and_then(Value::as_array)
    {
        for entry in packages {
            let name = match entry {
                Value::String(name) => name.as_str(),
                Value::Object(object) => object.get("source").and_then(Value::as_str).unwrap_or(""),
                _ => "",
            };
            if name == "npm:pi-web-access" || name == "pi-web-access" || name.starts_with("npm:pi-web-access@") { return true; }
        }
    }
    agent_dir.join("npm").join("node_modules").join("pi-web-access").exists()
}

/// Auto skips harnesses with their own web tools (and Pi when its package is loaded); overrides force on or off.
pub fn web_allowed(harness_id: &str, choice: Option<&str>, pi_has: bool) -> bool {
    if choice == Some("on") { return true; }
    if choice == Some("off") { return false; }
    if matches!(harness_id, "claude" | "hermes" | "opencode") { return false; }
    if harness_id == "pi" { return !pi_has; }
    true
}

/// Only http and https URLs are fetched; anything else is refused with one sentence.
fn checked_url(value: &str) -> Result<String, WebError> {
    let url = value.trim();
    let parsed = url::Url::parse(url).map_err(|_| WebError::new(400, "invalid_request", format!("Not a valid URL: {value}")))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(WebError::new(400, "invalid_request", format!("Only http and https URLs are allowed: {value}")));
    }
    Ok(url.to_string())
}

/// What the MCP child receives: only the declared fields, validated and bounded. Also says whether the call is a batch.
pub fn forward_web_args(tool: &str, raw: &Map<String, Value>) -> Result<(Map<String, Value>, bool), WebError> {
    let mut out = Map::new();
    let pick = |key: &str| raw.get(key).filter(|value| !value.is_null());
    if tool == "web_search" {
        if let Some(Value::String(query)) = pick("query") {
            let trimmed = query.trim();
            if !trimmed.is_empty() { out.insert("query".into(), json!(trimmed)); }
        }
        if let Some(Value::Array(queries)) = pick("queries")
            && !queries.is_empty()
        {
            if queries.len() > WEB_MAX_QUERIES { return Err(WebError::new(400, "invalid_request", format!("At most {WEB_MAX_QUERIES} queries per call"))); }
            let mut list = Vec::new();
            for query in queries {
                let trimmed = match query { Value::String(text) => text.trim().to_string(), _ => String::new() };
                if trimmed.is_empty() { return Err(WebError::new(400, "invalid_request", "Each query must be a non-empty string")); }
                list.push(Value::String(trimmed));
            }
            out.insert("queries".into(), Value::Array(list));
        }
        if !out.contains_key("query") && !out.contains_key("queries") {
            return Err(WebError::new(400, "invalid_request", "web_search needs a query or queries"));
        }
        if let Some(num_results) = pick("numResults") {
            let valid = num_results.as_f64().filter(|n| n.fract() == 0.0 && (1.0..=20.0).contains(n));
            let Some(valid) = valid else { return Err(WebError::new(400, "invalid_request", "numResults must be an integer from 1 to 20")); };
            out.insert("numResults".into(), json!(valid as i64));
        }
        if let Some(recency) = pick("recencyFilter") {
            let text = match recency { Value::String(text) => text.as_str(), other => &other.to_string() };
            if !["day", "week", "month", "year"].contains(&text) {
                return Err(WebError::new(400, "invalid_request", "recencyFilter must be day, week, month, or year"));
            }
            out.insert("recencyFilter".into(), recency.clone());
        }
        if let Some(domain_filter) = pick("domainFilter") {
            let Some(items) = domain_filter.as_array().filter(|items| items.len() <= 16) else {
                return Err(WebError::new(400, "invalid_request", "domainFilter must be a short list of domains"));
            };
            let mut list = Vec::new();
            for item in items {
                let Some(text) = item.as_str().map(str::trim).filter(|text| !text.is_empty()) else {
                    return Err(WebError::new(400, "invalid_request", "domainFilter must be a short list of domains"));
                };
                list.push(Value::String(text.to_string()));
            }
            out.insert("domainFilter".into(), Value::Array(list));
        }
        let batch = out.get("queries").and_then(Value::as_array).is_some_and(|list| list.len() > 1);
        return Ok((out, batch));
    }
    if tool == "fetch_content" {
        if let Some(Value::String(url)) = pick("url")
            && !url.trim().is_empty()
        {
            out.insert("url".into(), json!(checked_url(url)?));
        }
        if let Some(Value::Array(urls)) = pick("urls")
            && !urls.is_empty()
        {
            if urls.len() > WEB_MAX_URLS { return Err(WebError::new(400, "invalid_request", format!("At most {WEB_MAX_URLS} URLs per call"))); }
            let mut list = Vec::new();
            for url in urls {
                let Some(text) = url.as_str() else { return Err(WebError::new(400, "invalid_request", "Each url must be a string")); };
                list.push(Value::String(checked_url(text)?));
            }
            out.insert("urls".into(), Value::Array(list));
        }
        if !out.contains_key("url") && !out.contains_key("urls") {
            return Err(WebError::new(400, "invalid_request", "fetch_content needs a url or urls"));
        }
        if let Some(mode) = pick("mode") {
            if !matches!(mode, Value::String(text) if text == "readable" || text == "raw") {
                return Err(WebError::new(400, "invalid_request", "mode must be readable or raw"));
            }
            out.insert("mode".into(), mode.clone());
        }
        let batch = out.get("urls").and_then(Value::as_array).is_some_and(|list| list.len() > 1);
        return Ok((out, batch));
    }
    if tool == "get_search_content" {
        let Some(Value::String(response_id)) = pick("responseId") else {
            return Err(WebError::new(400, "invalid_request", "get_search_content needs a responseId"));
        };
        if response_id.trim().is_empty() {
            return Err(WebError::new(400, "invalid_request", "get_search_content needs a responseId"));
        }
        out.insert("responseId".into(), json!(response_id.trim()));
        if let Some(offset) = pick("offset") {
            let valid = offset.as_f64().filter(|n| n.fract() == 0.0 && *n >= 0.0);
            let Some(valid) = valid else { return Err(WebError::new(400, "invalid_request", "offset must be a non-negative integer")); };
            out.insert("offset".into(), json!(valid as i64));
        }
        if let Some(limit) = pick("limit") {
            let valid = limit.as_f64().filter(|n| n.fract() == 0.0 && *n >= 1.0);
            let Some(valid) = valid else { return Err(WebError::new(400, "invalid_request", "limit must be a positive integer")); };
            out.insert("limit".into(), json!((valid as i64).min(WEB_MAX_RESULT_CHARS as i64)));
        }
        if let Some(find_text) = pick("findText") {
            let Some(text) = find_text.as_str().filter(|text| !text.trim().is_empty()) else {
                return Err(WebError::new(400, "invalid_request", "findText must be a non-empty string"));
            };
            out.insert("findText".into(), json!(text));
        }
        return Ok((out, false));
    }
    Err(WebError::new(400, "unknown_tool", format!("No such web tool: {tool}")))
}

/// Every string in an argument tree, joined by newlines, so a known secret is looked for in the words themselves.
pub(crate) fn values_text(value: &Value) -> String {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) => out.push(text.clone()),
            Value::Array(items) => for item in items { walk(item, out) },
            Value::Object(map) => for item in map.values() { walk(item, out) },
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(value, &mut out);
    out.join("\n")
}

/// The package's own reason for a failure: one short line, and none when it carries what looks like a key.
pub(crate) fn reason_of(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let reason: String = collapsed.chars().take(500).collect();
    if reason.is_empty() || awui_core::book::privacy::looks_secret(&reason) { "no reason given".into() } else { reason }
}

/// Cut a result to the model's bound, saying it was cut.
pub fn clip_web_result(text: &str) -> String {
    if text.chars().count() <= WEB_MAX_RESULT_CHARS { return text.to_string(); }
    format!("{}\n\n(cut at {WEB_MAX_RESULT_CHARS} characters)", text.chars().take(WEB_MAX_RESULT_CHARS).collect::<String>())
}

/// Options for one WebTools instance; the config is re-read per request.
pub struct WebToolsOptions {
    pub config: Arc<dyn Fn() -> Option<UserConfig> + Send + Sync>,
    pub env: Env,
    pub home: PathBuf,
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub timeout_ms: Option<u64>,
    pub init_timeout_ms: Option<u64>,
    pub batch_timeout_ms: Option<u64>,
}

struct Pending {
    tool: String,
    waiters: Vec<tokio::sync::oneshot::Sender<Result<String, WebError>>>,
}

struct ChildState {
    child: Child,
    stdin: ChildStdin,
    pending: HashMap<u64, Pending>,
    ready: bool,
    ready_rx: Option<Vec<tokio::sync::oneshot::Sender<Result<(), WebError>>>>,
    dead: Option<String>,
    too_long: bool,
    next_id: u64,
}

struct Shared {
    state: Mutex<Option<Arc<Mutex<ChildState>>>>,
    rates: Mutex<HashMap<String, VecDeque<Instant>>>,
    active: Mutex<usize>,
    waiters: Mutex<VecDeque<(u64, tokio::sync::oneshot::Sender<Result<(), WebError>>)>>,
    waiter_seq: std::sync::atomic::AtomicU64,
    idle_generation: Mutex<u64>,
    disposed: std::sync::atomic::AtomicBool,
}

/// One lazy stdio MCP child for the whole server, with per-chat rate limits, bounded lines and deadlines.
pub struct WebTools {
    options: WebToolsOptions,
    shared: Arc<Shared>,
}

impl WebTools {
    pub fn new(options: WebToolsOptions) -> Self {
        Self {
            options,
            shared: Arc::new(Shared {
                state: Mutex::new(None),
                rates: Mutex::new(HashMap::new()),
                active: Mutex::new(0),
                waiters: Mutex::new(VecDeque::new()),
                waiter_seq: std::sync::atomic::AtomicU64::new(1),
                idle_generation: Mutex::new(0),
                disposed: std::sync::atomic::AtomicBool::new(false),
            }),
        }
    }

    pub fn is_disposed(&self) -> bool { self.shared.disposed.load(std::sync::atomic::Ordering::SeqCst) }

    /// The live child's process id, for tests that check dispose ends it.
    pub fn child_pid_for_test(&self) -> Option<u32> { self.shared.state.lock().ok()?.as_ref()?.lock().ok()?.child.id().into() }

    pub fn enabled(&self) -> bool {
        (self.options.config)().and_then(|config| config.memory).and_then(|memory| memory.web).and_then(|web| web.enabled).unwrap_or(false)
    }

    /// The child script, or None when the package is absent.
    pub fn find(&self) -> Option<PathBuf> { find_web_access(&self.options.env, &self.options.home) }

    /// Whether this harness is served the three web tools right now.
    pub fn listed(&self, harness_id: &str) -> bool {
        if !self.enabled() || self.shared.disposed.load(std::sync::atomic::Ordering::SeqCst) { return false; }
        if self.find().is_none() { return false; }
        let override_choice = (self.options.config)().and_then(|config| config.memory).and_then(|memory| memory.web).and_then(|web| web.harnesses.get(harness_id).cloned());
        let pi_has = if harness_id == "pi" { pi_has_web_access(&self.options.env, &self.options.home) } else { true };
        web_allowed(harness_id, override_choice.as_deref(), pi_has)
    }

    /// Run one web tool call for a chat, bounded and clipped; resolves to the text the model reads.
    pub async fn call(&self, chat_id: &str, harness_id: &str, tool: &str, raw_args: Value) -> Result<String, WebError> {
        if !self.enabled() { return Err(WebError::new(409, "unsupported", "Web tools are off (config.yml's memory.web.enabled)")); }
        if self.find().is_none() { return Err(WebError::new(409, "unsupported", "Web tools need pi-web-access installed under the Pi agent folder")); }
        if !self.listed(harness_id) { return Err(WebError::new(409, "unsupported", format!("Web tools are off for {harness_id} (config.yml's memory.web.harnesses)"))); }
        self.count_call(chat_id)?;
        let empty = Map::new();
        let raw = raw_args.as_object().unwrap_or(&empty);
        let (args, batch) = forward_web_args(tool, raw)?;
        let timeout_ms = if batch { self.options.batch_timeout_ms.unwrap_or(WEB_BATCH_TIMEOUT_MS) } else { self.options.timeout_ms.unwrap_or(WEB_TIMEOUT_MS) };
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        self.acquire(deadline).await?;
        let result = self.request(tool, Value::Object(args), deadline, timeout_ms).await;
        self.release();
        result.map(|text| clip_web_result(&text))
    }

    /// Stop the child and release timers; ends with the server.
    pub fn dispose(&self) {
        self.shared.disposed.store(true, std::sync::atomic::Ordering::SeqCst);
        *self.shared.idle_generation.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        for (_, waiter) in self.shared.waiters.lock().unwrap_or_else(|e| e.into_inner()).drain(..) { let _ = waiter.send(Ok(())); }
        let child = self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(child) = child {
            fail_child(&child, "Web tools stopped");
            terminate_child(child);
        }
    }

    fn count_call(&self, chat_id: &str) -> Result<(), WebError> {
        let now = Instant::now();
        let mut rates = self.shared.rates.lock().unwrap_or_else(|e| e.into_inner());
        let recent = rates.entry(chat_id.to_string()).or_default();
        while recent.front().is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60)) { recent.pop_front(); }
        if recent.len() >= WEB_RATE_PER_MINUTE {
            let first = recent.front().copied().unwrap_or(now);
            let left = Duration::from_secs(60).as_millis().saturating_sub(now.duration_since(first).as_millis());
            let wait = ((left + 999) / 1000).max(1);
            return Err(WebError::new(429, "too_many_calls", format!("This chat has made {WEB_RATE_PER_MINUTE} web calls in the last minute; try again in {wait}s")));
        }
        recent.push_back(now);
        if rates.len() > 200 {
            rates.retain(|_, times| times.back().is_some_and(|at| now.duration_since(*at) < Duration::from_secs(60)));
        }
        Ok(())
    }

    /// At most WEB_MAX_CONCURRENT calls run at once; the rest wait until a slot frees or their deadline passes.
    async fn acquire(&self, deadline: Instant) -> Result<(), WebError> {
        {
            let mut active = self.shared.active.lock().unwrap_or_else(|e| e.into_inner());
            if *active < WEB_MAX_CONCURRENT {
                *active += 1;
                return Ok(());
            }
        }
        let token = self.shared.waiter_seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.shared.waiters.lock().unwrap_or_else(|e| e.into_inner()).push_back((token, tx));
        let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        match tokio::time::timeout(left, rx).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(error))) => Err(error),
            Ok(Err(_)) => Err(WebError::new(504, "web_timeout", "Timed out waiting for a free web tools slot")),
            Err(_) => {
                // A slot handed over just as the timeout fired is passed on; an ungranted waiter is dropped from the queue.
                let mut waiters = self.shared.waiters.lock().unwrap_or_else(|e| e.into_inner());
                match waiters.iter().position(|(id, _)| *id == token) {
                    Some(position) => { waiters.remove(position); }
                    None => { drop(waiters); self.release(); }
                }
                Err(WebError::new(504, "web_timeout", "Timed out waiting for a free web tools slot"))
            }
        }
    }

    fn release(&self) {
        let next = self.shared.waiters.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
        if let Some((_, next)) = next {
            if next.send(Ok(())).is_err() {
                let mut active = self.shared.active.lock().unwrap_or_else(|e| e.into_inner());
                *active = active.saturating_sub(1);
            }
        } else {
            let mut active = self.shared.active.lock().unwrap_or_else(|e| e.into_inner());
            *active = active.saturating_sub(1);
        }
    }

    fn child_env(&self) -> Vec<(String, String)> {
        let mut env: BTreeMap<String, String> = self.options.env.pairs().into_iter().filter(|(key, _)| !key.starts_with("AWUI_")).collect();
        for key in PER_CHAT_ENV_KEYS { env.remove(key); }
        env.into_iter().collect()
    }

    fn start_child(&self, script: &Path) -> Result<Arc<Mutex<ChildState>>, WebError> {
        // Node runs the package's script; the child's own env may carry no PATH, so resolve it here.
        let node = std::env::var_os("NODE").map(PathBuf::from).or_else(|| find_node()).unwrap_or_else(|| PathBuf::from("node"));
        let mut command = Command::new(node);
        command.arg(script).env_clear().envs(self.child_env()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = awui_core::process::spawn_kept(command).map_err(|_| WebError::new(502, "web_failed", "Web tools stopped unexpectedly; the next call starts them again."))?;
        let stdin = child.stdin.take().ok_or_else(|| WebError::new(502, "web_failed", "Web tools stopped unexpectedly; the next call starts them again."))?;
        let stdout = child.stdout.take().ok_or_else(|| WebError::new(502, "web_failed", "Web tools stopped unexpectedly; the next call starts them again."))?;
        let stderr = child.stderr.take();
        let init_id = 1;
        let state = Arc::new(Mutex::new(ChildState { child, stdin, pending: HashMap::new(), ready: false, ready_rx: None, dead: None, too_long: false, next_id: init_id + 1 }));
        let shared = Arc::clone(&self.shared);
        // stderr is never kept or shown: the child may print configuration that names keys.
        if let Some(stderr) = stderr {
            std::thread::spawn(move || { let _ = std::io::copy(&mut BufReader::new(stderr), &mut std::io::sink()); });
        }
        let reader_state = Arc::clone(&state);
        let reader_shared = Arc::clone(&shared);
        std::thread::spawn(move || read_lines(reader_state, reader_shared, stdout));
        {
            let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
            held.pending.insert(init_id, Pending { tool: "initialize".into(), waiters: Vec::new() });
        }
        let frame = json!({"jsonrpc":"2.0","id":init_id,"method":"initialize","params":{"protocolVersion":MCP_PROTOCOL_VERSION,"capabilities":{},"clientInfo":{"name":CLIENT_NAME,"version":CLIENT_VERSION}}});
        if let Err(error) = write_frame(&state, &frame) {
            terminate_state(&state);
            return Err(error);
        }
        *shared.state.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&state));
        Ok(state)
    }

    async fn ensure_child(&self) -> Result<Arc<Mutex<ChildState>>, WebError> {
        if self.shared.disposed.load(std::sync::atomic::Ordering::SeqCst) { return Err(WebError::new(409, "unsupported", "Web tools are stopped")); }
        let Some(script) = self.find() else { return Err(WebError::new(409, "unsupported", "Web tools need pi-web-access installed under the Pi agent folder")); };
        *self.shared.idle_generation.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        let existing = self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (state, fresh) = match existing.filter(|state| state.lock().unwrap_or_else(|e| e.into_inner()).dead.is_none()) {
            Some(state) => (state, false),
            None => (self.start_child(&script)?, true),
        };
        let init_timeout = Duration::from_millis(self.options.init_timeout_ms.unwrap_or(INIT_TIMEOUT_MS));
        let wait = {
            let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
            if held.dead.is_some() { Err(WebError::new(502, "web_failed", "Web tools stopped unexpectedly; the next call starts them again.")) }
            else if held.ready { Ok(None) }
            else { let (tx, rx) = tokio::sync::oneshot::channel(); held.ready_rx.get_or_insert_with(Vec::new).push(tx); Ok(Some(rx)) }
        }?;
        if let Some(rx) = wait {
            match tokio::time::timeout(init_timeout, rx).await {
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(error))) => {
                    drop_child(&self.shared, &state);
                    return Err(error);
                }
                Ok(Err(_)) => {
                    drop_child(&self.shared, &state);
                    return Err(WebError::new(502, "web_failed", "Web tools stopped unexpectedly; the next call starts them again."));
                }
                Err(_) => {
                    // A child that never answered the handshake is not kept: the next call starts a fresh one.
                    drop_child(&self.shared, &state);
                    return Err(WebError::new(504, "web_timeout", "Web tools did not start in time"));
                }
            }
        }
        if fresh {
            let shared = Arc::clone(&self.shared);
            let generation = *shared.idle_generation.lock().unwrap_or_else(|e| e.into_inner());
            let state_weak = Arc::downgrade(&state);
            let idle_ms = WEB_IDLE_MS;
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(idle_ms)).await;
                    let Some(state) = state_weak.upgrade() else { return };
                    let same_generation = *shared.idle_generation.lock().unwrap_or_else(|e| e.into_inner()) == generation;
                    if !same_generation { return; }
                    let quiet = {
                        let held = state.lock().unwrap_or_else(|e| e.into_inner());
                        held.dead.is_some() == false && held.pending.is_empty()
                    };
                    let active = *shared.active.lock().unwrap_or_else(|e| e.into_inner());
                    if !quiet || active > 0 { continue; }
                    let is_current = shared.state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|current| Arc::ptr_eq(current, &state));
                    if !is_current { return; }
                    *shared.state.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    fail_child(&state, "Web tools went idle and stopped; the next call starts them again.");
                    terminate_state(&state);
                    return;
                }
            });
        }
        Ok(state)
    }

    async fn request(&self, tool: &str, args: Value, deadline: Instant, timeout_ms: u64) -> Result<String, WebError> {
        let state = self.ensure_child().await?;
        let remaining = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        let (id, rx) = {
            let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(dead) = &held.dead { return Err(WebError::new(502, "web_failed", dead.clone())); }
            let id = held.next_id;
            held.next_id += 1;
            let (tx, rx) = tokio::sync::oneshot::channel();
            held.pending.insert(id, Pending { tool: tool.to_string(), waiters: vec![tx] });
            (id, rx)
        };
        let frame = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":tool,"arguments":args}});
        if let Err(error) = write_frame(&state, &frame) {
            state.lock().unwrap_or_else(|e| e.into_inner()).pending.remove(&id);
            return Err(error);
        }
        match tokio::time::timeout(remaining, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(WebError::new(502, "web_failed", "Web tools stopped unexpectedly; the next call starts them again.")),
            Err(_) => {
                let removed = state.lock().unwrap_or_else(|e| e.into_inner()).pending.remove(&id).is_some();
                if removed {
                    let dead = state.lock().unwrap_or_else(|e| e.into_inner()).dead.is_some();
                    if !dead {
                        let cancel = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id,"reason":"timeout"}});
                        let _ = write_frame(&state, &cancel);
                    }
                }
                Err(WebError::new(504, "web_timeout", format!("{tool} timed out after {} s", (timeout_ms + 500) / 1000)))
            }
        }
    }
}

fn write_frame(state: &Arc<Mutex<ChildState>>, frame: &Value) -> Result<(), WebError> {
    let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dead) = &held.dead { return Err(WebError::new(502, "web_failed", dead.clone())); }
    let line = format!("{frame}\n");
    if held.stdin.write_all(line.as_bytes()).and_then(|()| held.stdin.flush()).is_err() {
        return Err(WebError::new(502, "web_failed", "Web tools stopped unexpectedly; the next call starts them again."));
    }
    Ok(())
}

fn read_lines(state: Arc<Mutex<ChildState>>, shared: Arc<Shared>, stdout: std::process::ChildStdout) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut byte = [0u8; 1];
        loop {
            match reader.read(&mut byte) {
                Ok(0) => {
                    // EOF: the child exited.
                    let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
                    if !held.too_long { mark_dead(&mut held, "Web tools stopped unexpectedly; the next call starts them again."); }
                    drop(held);
                    let is_current = shared.state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|current| Arc::ptr_eq(current, &state));
                    if is_current { *shared.state.lock().unwrap_or_else(|e| e.into_inner()) = None; }
                    reap(&state);
                    return;
                }
                Ok(_) => {
                    if byte[0] == b'\n' { break; }
                    line.push(byte[0]);
                    if line.len() > WEB_MAX_LINE_CHARS {
                        let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
                        held.too_long = true;
                        mark_dead(&mut held, &format!("Web tools wrote a line over {WEB_MAX_LINE_CHARS} characters and were stopped; the next call starts them again."));
                        drop(held);
                        let is_current = shared.state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|current| Arc::ptr_eq(current, &state));
                        if is_current { *shared.state.lock().unwrap_or_else(|e| e.into_inner()) = None; }
                        terminate_state(&state);
                        return;
                    }
                }
                Err(_) => {
                    let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
                    if !held.too_long { mark_dead(&mut held, "Web tools stopped unexpectedly; the next call starts them again."); }
                    drop(held);
                    reap(&state);
                    return;
                }
            }
        }
        let text = String::from_utf8_lossy(&line).to_string();
        if !text.trim().is_empty() { read_line(&state, &text); }
    }
}

fn mark_dead(held: &mut ChildState, message: &str) {
    if held.dead.is_some() { return; }
    held.dead = Some(message.to_string());
    if let Some(waiters) = held.ready_rx.take() {
        for waiter in waiters { let _ = waiter.send(Err(WebError::new(502, "web_failed", message))); }
    }
    for (_, pending) in held.pending.drain() {
        for waiter in pending.waiters { let _ = waiter.send(Err(WebError::new(502, "web_failed", message))); }
    }
}

fn read_line(state: &Arc<Mutex<ChildState>>, line: &str) {
    let Ok(frame) = serde_json::from_str::<Value>(line) else { return };
    let Some(id) = frame.get("id").and_then(|id| match id { Value::Number(n) => n.as_u64(), Value::String(text) => text.parse::<u64>().ok(), _ => None }) else { return };
    let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entry) = held.pending.remove(&id) else { return };
    if let Some(error) = frame.get("error").filter(|error| !error.is_null()) {
        let message = error.get("message").and_then(Value::as_str).unwrap_or("unknown error");
        let error = WebError::new(502, "web_failed", format!("Web tool {} failed: {}", entry.tool, reason_of(message)));
        for waiter in entry.waiters { let _ = waiter.send(Err(error.clone())); }
        return;
    }
    let result = frame.get("result").cloned().unwrap_or(Value::Null);
    let parts: Vec<String> = result.get("content").and_then(Value::as_array).map(|items| {
        items.iter().filter_map(|part| (part.get("type").and_then(Value::as_str) == Some("text")).then(|| part.get("text").and_then(Value::as_str).map(str::to_string)).flatten()).collect()
    }).unwrap_or_default();
    let text = parts.join("\n");
    if entry.tool == "initialize" {
        held.ready = true;
        if let Ok(()) = write_frame_raw(&mut held, &json!({"jsonrpc":"2.0","method":"notifications/initialized"})) {}
        if let Some(waiters) = held.ready_rx.take() { for waiter in waiters { let _ = waiter.send(Ok(())); } }
        return;
    }
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        let error = WebError::new(502, "web_failed", format!("{} failed: {}", entry.tool, reason_of(&text)));
        for waiter in entry.waiters { let _ = waiter.send(Err(error.clone())); }
        return;
    }
    for waiter in entry.waiters { let _ = waiter.send(Ok(text.clone())); }
}

fn write_frame_raw(held: &mut ChildState, frame: &Value) -> std::io::Result<()> {
    let line = format!("{frame}\n");
    held.stdin.write_all(line.as_bytes()).and_then(|()| held.stdin.flush())
}

fn fail_child(state: &Arc<Mutex<ChildState>>, message: &str) {
    let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
    mark_dead(&mut held, message);
}

fn drop_child(shared: &Arc<Shared>, state: &Arc<Mutex<ChildState>>) {
    let is_current = shared.state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|current| Arc::ptr_eq(current, state));
    if is_current { *shared.state.lock().unwrap_or_else(|e| e.into_inner()) = None; }
    terminate_state(state);
}

fn terminate_state(state: &Arc<Mutex<ChildState>>) {
    let mut held = state.lock().unwrap_or_else(|e| e.into_inner());
    let _ = held.child.kill();
    let _ = held.child.wait();
}

fn terminate_child(state: Arc<Mutex<ChildState>>) { terminate_state(&state); }

fn reap(state: &Arc<Mutex<ChildState>>) {
    let _ = state.lock().unwrap_or_else(|e| e.into_inner()).child.try_wait();
}
