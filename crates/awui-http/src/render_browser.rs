//! The bounded Chromium driver behind `POST /api/render/action` and the html-render
//! preview. There is no Rust browser-automation crate worth its dependency weight here,
//! so the server spawns the checked-in Node helper (`assets/render-browser.mjs`), which
//! uses the repo's own `playwright-core` exactly as `src/server/render-preview.ts` and
//! `render-browser.ts` do. Chromium semantics — one fixed in-memory origin, every other
//! request aborted, memory-only contexts, bounded selectors, no caller script, no remote
//! cookie state — live in that one file; this module owns the process policy around it.
//!
//! One helper process holds one shared Chromium (at most 16 pages, the oldest evicted).
//! Actions on one chat/render page are serialized there. Each request is one JSON line
//! carrying a unique id, answered by one JSON line with the same id inside a hard deadline
//! (a preview 8 s, an action 6 s). A late answer is dropped, an oversized one refused, and
//! the child is killed on drop or timeout, so a hung page cannot leak a browser or let one
//! caller eat another's answer. When Node or Chromium is missing the routes degrade to
//! TS's own codes (`browser_missing`, 503), never a hang.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};

use awui_core::html_render;

/// The one origin a preview serves; the helper accepts no other URL, ever.
const PREVIEW_URL: &str = "http://preview.awui/";
/// The preview viewport, the tool card's aspect (render-preview.ts).
const PREVIEW_WIDTH: u32 = 1280;
const PREVIEW_HEIGHT: u32 = 900;
/// Bounds the whole preview: launch, navigation, screenshot — one clock, not each its own.
const PREVIEW_TIMEOUT: Duration = Duration::from_millis(8_000);
/// One action's bound (render-browser.ts's ACTION_TIMEOUT); a close gets the same.
const ACTION_TIMEOUT: Duration = Duration::from_millis(6_000);
/// A helper answer is one bounded line: a 1280x900 PNG base64'd cannot fill this, but a
/// malfunctioning child must never grow the server's memory without limit.
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
/// Requests waiting for the helper; past this the caller is refused rather than queued
/// behind a page that never settles.
const MAX_PENDING: usize = 64;

/// Why a preview or action did not run. Each maps to TS's own status and error code.
#[derive(Debug)]
pub struct DriverError {
    pub code: &'static str,
    pub status: axum::http::StatusCode,
    pub message: String,
}

impl DriverError {
    fn new(code: &'static str, status: axum::http::StatusCode, message: impl Into<String>) -> Self {
        Self { code, status, message: message.into() }
    }
    fn one_line(text: &str, max: usize) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
    }
    /// A missing Node or Playwright browser: TS's 503 `browser_missing`.
    fn browser_missing(message: impl Into<String>) -> Self {
        Self::new("browser_missing", axum::http::StatusCode::SERVICE_UNAVAILABLE, message)
    }
    fn timeout(message: impl Into<String>) -> Self {
        Self::new("timeout", axum::http::StatusCode::UNPROCESSABLE_ENTITY, message)
    }
    fn failed(message: impl AsRef<str>) -> Self {
        Self::new("failed", axum::http::StatusCode::UNPROCESSABLE_ENTITY, Self::one_line(message.as_ref(), 500))
    }
    /// An action's domain refusal (ambiguous selector, navigation, editability…): TS's 422.
    fn action(code: &'static str, message: impl AsRef<str>) -> Self {
        let status = match code {
            "browser_missing" => axum::http::StatusCode::SERVICE_UNAVAILABLE,
            _ => axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        };
        Self::new(code, status, Self::one_line(message.as_ref(), 500))
    }
}

/// A finished preview: the PNG bytes base64'd, what the page printed, and the viewport.
pub struct Preview {
    pub image_base64: String,
    pub console: Vec<String>,
    pub width: u32,
    pub height: u32,
}

/// An action's report as the route answers it (an image stays base64 until remember_image).
pub struct ActionReport {
    pub elements: Vec<Value>,
    pub console: Vec<String>,
    pub image_base64: Option<String>,
}

/// A caller's action, already validated by `render_routes`' schema and ownership checks.
pub struct ActionRequest<'a> {
    pub chat_id: &'a str,
    pub render_id: &'a str,
    pub input: &'a Value,
    pub html: &'a str,
}

// --- Process management: one child, a writer task, a reader task, id-matched answers ---

type Answer = oneshot::Sender<Result<Value, DriverError>>;

struct Helper {
    child: Child,
    requests: mpsc::Sender<Value>,
}

/// The shared driver: one helper process, and every in-flight request keyed by its id.
#[derive(Default)]
struct Shared {
    helper: Option<Helper>,
    pending: HashMap<String, Answer>,
}

fn shared() -> &'static Mutex<Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    SHARED.get_or_init(|| Mutex::new(Shared::default()))
}

/// The helper script, embedded at build time and materialized into the state folder the
/// way `materialize_extensions` writes the Pi/omp extensions — the source checkout needs
/// no install step, and a deployed binary carries its own copy.
const HELPER_SOURCE: &str = include_str!("../assets/render-browser.mjs");

fn helper_script(state_dir: &Path) -> Result<PathBuf, DriverError> {
    let dir = state_dir.join("extensions");
    std::fs::create_dir_all(&dir).map_err(|error| DriverError::failed(error.to_string()))?;
    let path = dir.join("render-browser.mjs");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(HELPER_SOURCE) {
        // Overwrite this generated copy (an older version), never an operator's other files.
        std::fs::write(&path, HELPER_SOURCE).map_err(|error| DriverError::failed(error.to_string()))?;
    }
    Ok(path)
}

/// Where `playwright-core` resolves from: `AWUI_PLAYWRIGHT_MODULE` (a package root or a
/// `load.js`-style entry beside a packaged binary, binary-runtime.ts's trick), else the
/// repo's `node_modules` beside the crate's manifest.
fn playwright_anchor() -> String {
    if let Ok(dir) = std::env::var("AWUI_PLAYWRIGHT_MODULE") {
        if !dir.is_empty() {
            return dir;
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../node_modules").to_string_lossy().to_string()
}

/// Locate a Node binary; a missing Node is a clean degradation, never a spawned failure
/// that hangs. `AWUI_NODE` wins, then the PATH.
fn node_binary() -> Option<PathBuf> {
    let candidate = std::env::var("AWUI_NODE").unwrap_or_else(|_| "node".into());
    let path = PathBuf::from(&candidate);
    if path.is_absolute() {
        return path.is_file().then_some(path);
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        let full = dir.join(&candidate);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}

/// Spawn the helper and its pump tasks. The reader answers by request id and fails
/// everything still waiting when the child dies, so no caller hangs on a dead browser.
fn spawn_helper(state_dir: &Path) -> Result<Helper, DriverError> {
    let node = node_binary().ok_or_else(|| DriverError::browser_missing("HTML preview is unavailable: no Node runtime was found (set AWUI_NODE)"))?;
    let script = helper_script(state_dir)?;
    let mut child = Command::new(node)
        .arg(script)
        .arg(playwright_anchor())
        .current_dir(state_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // The helper never inherits a chat's scoped credentials.
        .env_remove("AWUI_RENDER_TOKEN")
        .env_remove("AWUI_ORCH_TOKEN")
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| DriverError::failed(error.to_string()))?;
    let stdin = child.stdin.take().ok_or_else(|| DriverError::failed("helper stdin"))?;
    let stdout = child.stdout.take().ok_or_else(|| DriverError::failed("helper stdout"))?;
    let (requests, receiver) = mpsc::channel::<Value>(MAX_PENDING);
    tokio::spawn(pump_writer(stdin, receiver));
    tokio::spawn(pump_reader(stdout));
    Ok(Helper { child, requests })
}

async fn pump_writer(mut stdin: ChildStdin, mut requests: mpsc::Receiver<Value>) {
    while let Some(request) = requests.recv().await {
        let mut line = serde_json::to_vec(&request).unwrap_or_else(|_| b"{}".to_vec());
        line.push(b'\n');
        if stdin.write_all(&line).await.is_err() {
            break;
        }
    }
    // EOF tells the helper to close its browser and exit, leaving no process behind.
    let _ = stdin.shutdown().await;
}

async fn pump_reader(stdout: ChildStdout) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let parsed = if line.len() <= MAX_RESPONSE_BYTES { serde_json::from_slice::<Value>(&line).ok() } else { None };
        let Some(value) = parsed else { continue };
        let id = value["id"].as_str().unwrap_or("").to_string();
        let sender = {
            let mut held = shared().lock().unwrap_or_else(|poison| poison.into_inner());
            held.pending.remove(&id)
        };
        let Some(sender) = sender else {
            // A late answer for a timed-out request: dropped, never given to another caller.
            continue;
        };
        let answer = if value["ok"] == Value::Bool(true) {
            Ok(value)
        } else {
            let error = &value["error"];
            let code = error["code"].as_str().unwrap_or("failed");
            let message = error["message"].as_str().unwrap_or("The page driver failed");
            Err(match code {
                "browser_missing" => DriverError::browser_missing(message),
                "timeout" => DriverError::timeout(message),
                other => DriverError::action(intern_code(other), message),
            })
        };
        let _ = sender.send(answer);
    }
    // EOF: the child went away. Fail every request still in flight rather than hang.
    let waiting: Vec<Answer> = {
        let mut held = shared().lock().unwrap_or_else(|poison| poison.into_inner());
        held.helper = None;
        held.pending.drain().map(|(_, sender)| sender).collect()
    };
    for sender in waiting {
        let _ = sender.send(Err(DriverError::failed("The page driver exited before answering")));
    }
}

/// Error codes are a fixed set; intern so `DriverError` can stay `&'static str`.
fn intern_code(code: &str) -> &'static str {
    match code {
        "selector_ambiguous" => "selector_ambiguous",
        "navigation_blocked" => "navigation_blocked",
        "not_editable" => "not_editable",
        "invalid_input" => "invalid_input",
        "browser_execution_failed" => "browser_execution_failed",
        "failed" => "failed",
        "bad_request" => "bad_request",
        _ => "failed",
    }
}

/// Send one request and wait its bounded answer. A timeout kills the helper: its page may
/// loop forever, and the next request must not inherit a corrupted browser conversation.
async fn call(state_dir: &Path, mut request: Value, deadline: Duration, timeout_message: &str) -> Result<Value, DriverError> {
    let id = format!("r{}", rand::random::<u64>());
    request["id"] = json!(id.clone());
    let receiver = {
        let mut held = shared().lock().unwrap_or_else(|poison| poison.into_inner());
        if held.helper.is_none() {
            held.helper = Some(spawn_helper(state_dir)?);
        }
        if held.pending.len() >= MAX_PENDING {
            return Err(DriverError::failed("Too many page requests are already in flight"));
        }
        let (sender, receiver) = oneshot::channel();
        held.pending.insert(id.clone(), sender);
        let helper = held.helper.as_ref().ok_or_else(|| DriverError::failed("The page driver is not running"))?;
        if helper.requests.try_send(request).is_err() {
            held.pending.remove(&id);
            return Err(DriverError::failed("The page driver's request queue is full or closed"));
        }
        receiver
    };
    match tokio::time::timeout(deadline, receiver).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(_dropped)) => Err(DriverError::failed("The page driver dropped a request without answering")),
        Err(_elapsed) => {
            let mut held = shared().lock().unwrap_or_else(|poison| poison.into_inner());
            held.pending.remove(&id);
            if let Some(mut helper) = held.helper.take() {
                // Reclaim the browser now; the reader's EOF path fails other waiters.
                tokio::spawn(async move { let _ = helper.child.kill().await; });
            }
            Err(DriverError::timeout(timeout_message))
        }
    }
}

/// Close every live page a chat held. Called from `Chats`' dispose hook; no answer is
/// needed, and an absent helper means nothing was live.
pub fn close_chat_pages(chat_id: &str) {
    let requests = {
        let held = shared().lock().unwrap_or_else(|poison| poison.into_inner());
        held.helper.as_ref().map(|helper| helper.requests.clone())
    };
    if let Some(requests) = requests {
        let _ = requests.try_send(json!({"op":"close_chat","chatId":chat_id}));
    }
}

/// Whether a live browser helper is held right now (tests and diagnostics).
pub fn browser_running() -> bool {
    shared().lock().ok().is_some_and(|held| held.helper.is_some())
}

/// Shut the shared helper down and fail anything in flight; used by tests and teardown.
pub fn shutdown() {
    let helper = {
        let mut held = shared().lock().unwrap_or_else(|poison| poison.into_inner());
        held.helper.take()
    };
    if let Some(helper) = helper {
        tokio::spawn(async move {
            let _ = helper.requests.try_send(json!({"op":"shutdown"}));
            let mut child = helper.child;
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            let _ = child.kill().await;
        });
    }
}

/// Render one stored page to a PNG, in a private browser closed when the run ends.
pub async fn preview(state_dir: &Path, html: &str, theme: &Value, appearance: &str) -> Result<Preview, DriverError> {
    if html.trim().is_empty() {
        return Err(DriverError::failed("HTML preview needs a document"));
    }
    let request = json!({"op":"preview","html":html,"theme":theme,"appearance":appearance});
    let answer = call(state_dir, request, PREVIEW_TIMEOUT, "HTML preview did not finish within 8s").await?;
    let image_base64 = answer["image"].as_str().filter(|image| !image.is_empty()).ok_or_else(|| DriverError::failed("The browser produced no image for this page"))?;
    Ok(Preview {
        image_base64: image_base64.to_string(),
        console: strings_of(&answer["console"]),
        width: answer["width"].as_u64().unwrap_or(u64::from(PREVIEW_WIDTH)) as u32,
        height: answer["height"].as_u64().unwrap_or(u64::from(PREVIEW_HEIGHT)) as u32,
    })
}

/// Perform one page action, serialized per chat/render inside the helper.
pub async fn action(state_dir: &Path, request: ActionRequest<'_>) -> Result<ActionReport, DriverError> {
    let mut payload = request.input.clone();
    payload["op"] = json!("action");
    payload["key"] = json!(format!("{}:{}", request.chat_id, request.render_id));
    payload["html"] = json!(request.html);
    let answer = call(state_dir, payload, ACTION_TIMEOUT, "The page action did not finish within its 6s deadline").await?;
    Ok(ActionReport {
        elements: answer["elements"].as_array().cloned().unwrap_or_default(),
        console: strings_of(&answer["console"]),
        image_base64: answer["image"].as_str().filter(|image| !image.is_empty()).map(str::to_string),
    })
}

/// The route-facing `close`: dispose this page's context, keep the shared browser. An
/// absent helper means no page was ever opened, so closing is acknowledged idempotently.
pub async fn close_page(state_dir: &Path, chat_id: &str, render_id: &str) -> Result<(), DriverError> {
    let running = shared().lock().ok().is_some_and(|held| held.helper.is_some());
    if !running {
        return Ok(());
    }
    let request = json!({"op":"close_page","key":format!("{chat_id}:{render_id}")});
    call(state_dir, request, ACTION_TIMEOUT, "The page close did not finish within its 6s deadline").await.map(|_| ())
}

fn strings_of(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

/// Keep a screenshot in the bounded image store, which decodes and hashes the bytes.
pub fn remember_png(base64: &str) -> Option<Value> {
    awui_core::image_store::remember_image("image/png", base64)
}

/// Read a stored page back; the store's own MAX_BYTES bound is the oversized-page refusal.
pub fn read_page(state_dir: &Path, render_id: &str) -> Option<String> {
    html_render::read(state_dir, render_id)
}

pub fn preview_origin() -> &'static str {
    PREVIEW_URL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_is_checked_in_and_speaks_the_fixed_origin() {
        assert!(HELPER_SOURCE.contains("http://preview.awui/"));
        assert!(HELPER_SOURCE.contains("playwright-core"));
        // No caller-supplied script channel anywhere in the helper.
        assert!(!HELPER_SOURCE.contains("page.evaluate(args"));
    }

    #[test]
    fn error_codes_match_the_typescript_golden() {
        assert_eq!(DriverError::browser_missing("x").status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(DriverError::browser_missing("x").code, "browser_missing");
        assert_eq!(DriverError::timeout("x").code, "timeout");
        assert_eq!(DriverError::timeout("x").status, axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(DriverError::action("navigation_blocked", "x").code, "navigation_blocked");
        assert_eq!(DriverError::action("selector_ambiguous", "x").status, axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn a_nonexistent_node_is_refused_before_any_spawn() {
        // An absolute path to a missing binary is refused outright: never a spawned hang.
        let previous = std::env::var("AWUI_NODE").ok();
        unsafe { std::env::set_var("AWUI_NODE", "/nonexistent/awui-no-node") };
        assert!(node_binary().is_none());
        match previous {
            Some(value) => unsafe { std::env::set_var("AWUI_NODE", value) },
            None => unsafe { std::env::remove_var("AWUI_NODE") },
        }
    }
}
