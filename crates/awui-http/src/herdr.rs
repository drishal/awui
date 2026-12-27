//! herdr's JSON socket (`src/server/herdr.ts`): one request per connection, a line of JSON
//! each way. awui reads its pane list to mark the sessions open in a herdr pane, refuses a
//! resume that would start a second harness on the same session file, and can show one pane.
//! Herdr not running is the normal case, so every failure here is quiet: no panes.
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Replies past this are not a pane list anyone runs.
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
/// Herdr answers in a millisecond or two; a slow one is skipped, not waited on.
const TIMEOUT_MS: u64 = 1000;
/// One pane list serves every request in this window (the sidebar, search, and a resume).
const PANES_TTL_MS: u128 = 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct HerdrPane {
    pub pane_id: String,
    pub agent: String,
    pub status: String,
    /// The session the pane's harness reported: (kind, value, source).
    pub session: Option<(String, String, String)>,
}

/// The socket this process was started with, else config.yml's, else the default session's.
pub fn socket_path(env_value: Option<&str>, configured: Option<&str>, home: &std::path::Path) -> PathBuf {
    if let Some(value) = env_value.filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    if let Some(value) = configured.filter(|value| !value.is_empty()) {
        return if value == "~" || value.starts_with("~/") {
            home.join(&value[1..].trim_start_matches('/'))
        } else {
            PathBuf::from(value)
        };
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    base.join("herdr").join("herdr.sock")
}

#[cfg(unix)]
async fn open_socket(socket: &std::path::Path) -> std::io::Result<tokio::net::UnixStream> { tokio::net::UnixStream::connect(socket).await }

/// herdr has no Windows build, so there is never one to ask.
#[cfg(not(unix))]
async fn open_socket(_socket: &std::path::Path) -> std::io::Result<tokio::io::DuplexStream> { Err(std::io::ErrorKind::Unsupported.into()) }

/// One request on herdr's socket: its `result`, or why it could not be asked.
pub async fn request(socket: &std::path::Path, method: &str, params: Value) -> Result<Value, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let connect = tokio::time::timeout(Duration::from_millis(TIMEOUT_MS), open_socket(socket)).await;
    let mut stream = match connect {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => return Err(format!("not_running: {error}")),
        Err(_) => return Err("timeout: herdr did not answer".to_string()),
    };
    let id = format!("awui:{method}:{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0));
    let line = serde_json::to_string(&json!({ "id": id, "method": method, "params": params })).unwrap_or_default();
    if stream.write_all(format!("{line}\n").as_bytes()).await.is_err() {
        return Err("socket: herdr closed the connection".to_string());
    }
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    let read = tokio::time::timeout(Duration::from_millis(TIMEOUT_MS), reader.read_line(&mut reply)).await;
    match read {
        Ok(Ok(0)) => return Err("closed: herdr closed the socket before answering".to_string()),
        Ok(Ok(size)) if size > MAX_REPLY_BYTES => return Err("too_large: herdr's reply is too large".to_string()),
        Ok(Ok(_)) => {}
        Ok(Err(error)) => return Err(format!("socket: {error}")),
        Err(_) => return Err("timeout: herdr did not answer".to_string()),
    }
    let parsed: Value = serde_json::from_str(reply.trim()).map_err(|_| "bad_reply: herdr's reply is not JSON".to_string())?;
    if let Some(error) = parsed.get("error") {
        let code = error.get("code").and_then(Value::as_str).unwrap_or("error");
        let message = error.get("message").and_then(Value::as_str).unwrap_or("herdr refused");
        return Err(format!("{code}: {message}"));
    }
    Ok(parsed.get("result").cloned().unwrap_or(Value::Null))
}

/// `agent.list`'s agents, keeping only what awui uses (herdr adds fields freely).
pub fn panes_from(result: &Value) -> Vec<HerdrPane> {
    let Some(agents) = result.get("agents").and_then(Value::as_array) else { return Vec::new() };
    let statuses = ["idle", "done", "working", "blocked", "unknown"];
    let mut out = Vec::new();
    for agent in agents {
        let (Some(pane_id), Some(name)) = (agent.get("pane_id").and_then(Value::as_str), agent.get("agent").and_then(Value::as_str)) else { continue };
        let status = agent.get("agent_status").and_then(Value::as_str).filter(|status| statuses.contains(status)).unwrap_or("unknown");
        let session = agent.get("agent_session").and_then(Value::as_object).and_then(|session| {
            let kind = session.get("kind").and_then(Value::as_str)?;
            if kind != "id" && kind != "path" {
                return None;
            }
            let value = session.get("value").and_then(Value::as_str).filter(|value| !value.is_empty())?;
            let source = session.get("source").and_then(Value::as_str).unwrap_or("");
            Some((kind.to_string(), value.to_string(), source.to_string()))
        });
        out.push(HerdrPane { pane_id: pane_id.to_string(), agent: name.to_string(), status: status.to_string(), session });
    }
    out
}

/// The awui session a pane runs, as `<harness>:<native id>`, or None. A pane that atui
/// reported is awui's own chat, so it never counts.
pub fn pane_session_id(pane: &HerdrPane) -> Option<String> {
    let (kind, value, source) = pane.session.as_ref()?;
    if source.starts_with("awui") {
        return None;
    }
    if kind == "id" {
        return Some(format!("{}:{value}", pane.agent));
    }
    // Pi and omp report the session file `<time>_<id>.jsonl`; its id is awui's native id.
    let file = value.rsplit('/').next()?;
    let stem = file.strip_suffix(".jsonl")?;
    let id = stem.rsplit_once('_')?.1;
    (!id.is_empty()).then(|| format!("{}:{id}", pane.agent))
}

/// The server's view of herdr: its panes by session, while the setting is on.
pub struct Herdr {
    socket: PathBuf,
    cached: Mutex<Option<(Instant, Vec<HerdrPane>)>>,
}

impl Herdr {
    pub fn new(socket: PathBuf) -> Self {
        Self { socket, cached: Mutex::new(None) }
    }

    pub async fn panes(&self) -> Vec<HerdrPane> {
        if let Ok(cache) = self.cached.lock()
            && let Some((at, panes)) = cache.as_ref()
            && at.elapsed().as_millis() < PANES_TTL_MS
        {
            return panes.clone();
        }
        let panes = match request(&self.socket, "agent.list", json!({})).await {
            Ok(result) => panes_from(&result),
            Err(_) => Vec::new(),
        };
        if let Ok(mut cache) = self.cached.lock() {
            *cache = Some((Instant::now(), panes.clone()));
        }
        panes
    }

    /// Session id (`<harness>:<native id>`) → the pane running it.
    pub async fn by_session(&self) -> std::collections::HashMap<String, HerdrPane> {
        let mut out = std::collections::HashMap::new();
        for pane in self.panes().await {
            if let Some(id) = pane_session_id(&pane) {
                out.entry(id).or_insert(pane);
            }
        }
        out
    }

    /// Show `paneId` in herdr, and mark its finish seen.
    pub async fn focus(&self, pane_id: &str) -> Result<(), String> {
        let result = request(&self.socket, "agent.focus", json!({ "target": pane_id })).await;
        if let Ok(mut cache) = self.cached.lock() {
            *cache = None;
        }
        result.map(|_| ())
    }
}
