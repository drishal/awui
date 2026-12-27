//! Attaching to a running Hermes gateway (`src/server/harness/hermes-gateway.ts`): the client path
//! Hermes's own TUI, desktop app, and dashboard use.
//!
//! One gateway owns a profile home at a time (`gateway.lock`), and the stdio session server awui
//! used to start per chat refuses to start beside a live owner (exit 1). A chat started next to
//! `hermes gateway` must therefore attach: find the home's control socket, ask it for its verdict
//! and identity, mint a short-lived single-use session ticket, dial `/api/ws` with it, and speak
//! the same JSON-RPC there. Nothing is written to the home.
//!
//! The contract followed here is upstream's public one (`docs/developer-guide/gateway-internals`,
//! "Local control socket") rather than the home's files: `gateway.sock` (a socket only this user
//! can reach), else the `gateway.sock.path` pointer a gateway under a private temp root leaves;
//! `resolve-profile` for the verdict and the endpoint; `session-ticket` for the ticket, checked
//! against the profile and instance it echoes back. A gateway older than `resolve-profile`
//! (Hermes 0.23 and earlier) still answers `identify`, read the same way, so callers never branch
//! on which owner they talk to.
//!
//! The WebSocket is hand-written (RFC 6455, text frames only) because the workspace declares no
//! WebSocket library: one handshake with the ticket as a subprotocol, masked client frames, and
//! one reader thread that settles pending calls.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};


/// How long the home's control socket has to answer. It is a local socket: seconds mean trouble.
pub const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);
/// The gateway's canonical WebSocket subprotocol (`gateway/session_contract.py`).
pub const GATEWAY_PROTOCOL: &str = "hermes-gateway-v1";
/// The ticket rides the second subprotocol; the owner accepts exactly one of these.
pub const TICKET_PREFIX: &str = "hermes-gateway-ticket.";
/// The owner's own readiness budget (`tui_gateway`'s clients use 30 s).
pub const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// A control answer is one line of JSON; anything longer is not one.
#[cfg(unix)]
const MAX_CONTROL_BYTES: usize = 1_000_000;
/// Where a gateway under a private temp root points at the socket it actually serves.
#[cfg(unix)]
const SOCKET_POINTER: &str = "gateway.sock.path";
#[cfg(unix)]
const MAX_POINTER_BYTES: u64 = 4_096;
/// One upgrade's header block: the contract's is a few hundred bytes.
const MAX_HEADERS: usize = 16_384;

fn str_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_string()
}

/// A gateway error with its JSON-RPC code (4018: "run this through command.dispatch") and its
/// `data`: a canonical fence refusal (`revision_conflict`, `stale_generation`) names the fence the
/// next attempt has to present there.
#[derive(Debug, Clone)]
pub struct RpcError {
    pub message: String,
    pub code: Option<i64>,
    pub data: Value,
}

impl RpcError {
    pub fn new(message: impl Into<String>) -> RpcError {
        RpcError { message: message.into(), code: None, data: Value::Null }
    }
    /// The refusal's own word (`stale_generation`), or its message when it names none.
    pub fn reason(&self) -> String {
        let named = self.data.get("reason").and_then(Value::as_str).unwrap_or_default();
        if named.is_empty() { self.message.clone() } else { named.to_string() }
    }
}

impl From<RpcError> for String {
    fn from(error: RpcError) -> String { error.message }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// The endpoint a home's owner publishes: where it listens, and which profile that is.
#[derive(Debug, Clone, PartialEq)]
pub struct GatewayEndpoint {
    /// Loopback origin, e.g. `http://127.0.0.1:40233` (`/api/ws` is dialled under it).
    pub api_origin: String,
    /// The owner's own WebSocket URL when it names one.
    pub ws_url: Option<String>,
    /// The subprotocol it expects, when it names one.
    pub ws_protocol: Option<String>,
    /// The prefix the ticket subprotocol rides under, when the owner names one.
    pub ticket_prefix: Option<String>,
    /// The owner's profile id for this home; a ticket is minted for exactly it.
    pub profile_id: String,
    /// The running instance; a ticket for another one is stale.
    pub instance_id: String,
    pub version: Option<String>,
    pub code_sha: Option<String>,
}

/// What the home's owner says about itself: the discovery verdict, and the endpoint when there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct GatewayVerdict {
    pub state: String,
    pub reason_code: String,
    pub detail: Option<String>,
    pub message: Option<String>,
    /// True when a client may dial the endpoint now.
    pub attachable: bool,
    /// An update owns the install: starting a gateway must go through the CLI.
    pub update_fenced: bool,
    pub endpoint: Option<GatewayEndpoint>,
    /// The commit installed on disk now; unlike an endpoint's, the gateway outlived an update.
    pub install_code_sha: Option<String>,
    /// True when this came from `identify` rather than `resolve-profile`.
    pub legacy: bool,
}

impl GatewayVerdict {
    fn no_owner(state: &str, reason: &str, detail: Option<String>) -> GatewayVerdict {
        GatewayVerdict {
            state: state.to_string(),
            reason_code: reason.to_string(),
            detail,
            message: None,
            attachable: false,
            update_fenced: false,
            endpoint: None,
            install_code_sha: None,
            legacy: true,
        }
    }
}

/// What `hermes gateway attach --json` hands a client: the URL, the subprotocols to dial with
/// (the ticket rides the second), the ticket, and the endpoint it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct GatewayGrant {
    pub url: String,
    pub protocols: Vec<String>,
    pub ticket: String,
    pub endpoint: GatewayEndpoint,
    pub client_code_sha: Option<String>,
}

/// What a live chat needs from its gateway, whichever transport carries it. Synchronous, as the
/// chat trait is: a caller waits on the transport's own pending table.
pub trait Link: Send + Sync {
    /// True for an attachment to a gateway awui did not start: closing does not end its session.
    fn attached(&self) -> bool;
    fn exited(&self) -> bool;
    fn request(&self, method: &str, params: Value) -> Result<Value, RpcError>;
    /// Answer a server→client request, by its frame id.
    fn respond(&self, id: &Value, result: Value);
    /// Pass already-translated events and prompts to the owning chat. The translator stops calling
    /// itself recursively: this sink is the real consumer after grammar adaptation.
    fn listen(&self, _events: Arc<dyn Fn(Value) + Send + Sync>, _requests: Arc<dyn Fn(Value) + Send + Sync>) {}
    /// Wait until the gateway says it is ready (`gateway.ready`).
    fn ready(&self) -> Result<(), String>;
    fn on_exit(&self, listener: Arc<dyn Fn(String) + Send + Sync>);
    fn kill(&self);
}

// ---- loopback and rendezvous checks ------------------------------------------------------------

/// `https?://127.0.0.1:<port>` exactly: a gateway the client cannot reach privately is not one.
fn loopback_origin(url: &str) -> bool {
    let rest = match url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")) {
        Some(rest) => rest,
        None => return false,
    };
    match rest.strip_prefix("127.0.0.1:") {
        Some(port) => !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) && !port.contains('/'),
        None => false,
    }
}

/// `wss?://127.0.0.1:<port>/` and nothing else on the authority.
fn loopback_ws(url: &str) -> bool {
    let rest = match url.strip_prefix("ws://").or_else(|| url.strip_prefix("wss://")) {
        Some(rest) => rest,
        None => return false,
    };
    let Some((authority, path)) = rest.split_once('/') else { return false };
    if path.is_empty() { return false }
    match authority.strip_prefix("127.0.0.1:") {
        Some(port) => !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()),
        None => false,
    }
}

/// The same home, however each side spelled it (a trailing slash).
fn same_home(left: &str, right: &str) -> bool {
    left.trim_end_matches('/') == right.trim_end_matches('/')
}

/// This user's uid, or `None` where there is none to compare (the tests run on Unix).
#[cfg(unix)]
fn uid() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    let info = std::fs::metadata(".").ok()?;
    Some(info.uid())
}

#[cfg(unix)]
fn owned(info: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    match uid() {
        Some(uid) => info.uid() == uid,
        None => true,
    }
}

/// True for a path that is a socket this user owns, with no group or other access.
#[cfg(unix)]
fn private_socket(file: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::fs::PermissionsExt;
    let Ok(info) = std::fs::symlink_metadata(file) else { return false };
    info.file_type().is_socket() && owned(&info) && info.permissions().mode() & 0o077 == 0
}

/// Hermes's control socket is a Unix socket: without them no gateway can be attached, and awui starts its own.
#[cfg(not(unix))]
fn private_socket(_file: &Path) -> bool { false }

/// `<temp>/hermes-gw-<16 hex>/control.sock`: the pointer's shape, from the contract.
#[cfg(unix)]
fn pointer_shape(target: &str) -> bool {
    let Some(rest) = target.rsplit_once('/') else { return false };
    let (directory, file) = rest;
    if file != "control.sock" { return false }
    let Some((parent, name)) = directory.rsplit_once('/') else { return false };
    if name.len() != "hermes-gw-".len() + 16 || !name.starts_with("hermes-gw-") { return false }
    let hex = &name["hermes-gw-".len()..];
    hex.bytes().all(|byte| byte.is_ascii_hexdigit()) && !parent.is_empty() && Path::new(target).is_absolute()
}

/// The socket `gateway.sock.path` points at, when the pointer itself is the one the contract describes.
#[cfg(not(unix))]
fn pointer_target(_home: &Path) -> Option<PathBuf> { None }

#[cfg(unix)]
fn pointer_target(home: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let pointer = home.join(SOCKET_POINTER);
    // Read through lstat, not the name's target: the pointer is a file the owner wrote.
    let info = std::fs::symlink_metadata(&pointer).ok()?;
    if !info.file_type().is_file() || info.len() > MAX_POINTER_BYTES { return None }
    if info.permissions().mode() & 0o777 != 0o600 || !owned(&info) { return None }
    let target = std::fs::read_to_string(&pointer).ok()?.trim().to_string();
    if !pointer_shape(&target) { return None }
    let target = PathBuf::from(target);
    let directory = std::fs::symlink_metadata(target.parent()?).ok()?;
    if !directory.is_dir() || directory.permissions().mode() & 0o077 != 0 || !owned(&directory) { return None }
    Some(target)
}

/// A home's control socket, per the public contract: `gateway.sock` when it is a socket only this
/// user can reach, else the pointer a gateway under a private temp root leaves. Never a guessed path.
fn private_socket_at(home: &Path) -> Option<PathBuf> {
    let direct = home.join("gateway.sock");
    if private_socket(&direct) { return Some(direct) }
    let target = pointer_target(home)?;
    if private_socket(&target) { Some(target) } else { None }
}

/// The homes the rendezvous names for `home`: the home itself, and for a named profile
/// (`<root>/profiles/<name>`) the root, whose multiplexer answers for the profiles it serves.
fn rendezvous_homes(home: &Path) -> Vec<PathBuf> {
    let Some(parent) = home.parent() else { return vec![home.to_path_buf()] };
    let named_profile = parent.file_name().and_then(|name| name.to_str()) == Some("profiles")
        && home.file_name().and_then(|name| name.to_str()).is_some_and(|name| !name.starts_with('.'));
    if !named_profile { return vec![home.to_path_buf()] }
    let Some(root) = parent.parent() else { return vec![home.to_path_buf()] };
    vec![home.to_path_buf(), root.to_path_buf()]
}

// ---- control socket ----------------------------------------------------------------------------

/// One line of JSON to the home's control socket, and its one-line answer.
#[cfg(not(unix))]
fn control_request(_socket_path: &Path, _payload: &Value, _timeout: Duration) -> Result<Value, String> {
    Err("no Hermes gateway control socket".to_string())
}

#[cfg(unix)]
fn control_request(socket_path: &Path, payload: &Value, timeout: Duration) -> Result<Value, String> {
    use std::os::unix::net::UnixStream;
    let mut socket = UnixStream::connect(socket_path).map_err(|error| error.to_string())?;
    let _ = socket.set_read_timeout(Some(timeout));
    let _ = socket.set_write_timeout(Some(timeout));
    let name = socket_path.file_name().and_then(|name| name.to_str()).unwrap_or("control.sock").to_string();
    socket.write_all(format!("{payload}\n").as_bytes()).map_err(|error| error.to_string())?;
    let mut data = Vec::new();
    let mut byte = [0u8; 1];
    let deadline = Instant::now() + timeout;
    loop {
        if Instant::now() > deadline { return Err(format!("{name} did not answer")) }
        match socket.read(&mut byte) {
            Ok(0) => return Err(format!("{name} did not answer")),
            Ok(_) => {
                if byte[0] == b'\n' { break }
                data.push(byte[0]);
                if data.len() > MAX_CONTROL_BYTES { return Err("oversized control answer".to_string()) }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    let frame: Value = serde_json::from_slice(&data).map_err(|_| "unreadable control answer".to_string())?;
    // The envelope echoes the request's `id` and protocol; anything else is not this answer.
    if frame.get("protocol").and_then(Value::as_u64) != Some(1) || frame.get("id") != payload.get("id") {
        return Err("unreadable control answer".to_string());
    }
    if frame.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = str_of(frame.get("error"));
        return Err(if error.is_empty() { "the control socket refused the request".to_string() } else { error });
    }
    Ok(frame.get("result").cloned().filter(Value::is_object).unwrap_or(json!({})))
}

/// A socket whose owner is gone refuses the connection: a crashed gateway's leftover, not an answer.
fn owner_gone(error: &str) -> bool {
    error.contains("Connection refused") || error.contains("No such file") || error.contains("os error 2") || error.contains("os error 111")
}

/// The first candidate whose socket answers wins; a leftover socket means trying the next one.
fn ask_control<F>(home: &Path, ask: F) -> Result<Value, String>
where
    F: Fn(&Path) -> Result<Value, String>,
{
    let mut last: Option<String> = None;
    for candidate in rendezvous_homes(home) {
        let Some(socket) = private_socket_at(&candidate) else { continue };
        match ask(&socket) {
            Ok(answer) => return Ok(answer),
            Err(error) if owner_gone(&error) => last = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last.unwrap_or_else(|| "no Hermes gateway control socket".to_string()))
}

fn serve_home(home: &Path) -> String {
    // `~`, a symlink, and a trailing slash are all the same home to the owner; resolve it first.
    awui_core::platform::real_path(home).map(|path| path.to_string_lossy().to_string()).unwrap_or_else(|_| home.to_string_lossy().to_string())
}

/// The endpoint an `identify` answer names for `home`, or `None` when this home is not served. The
/// checks mirror the owner's own `_endpoint`: ready, session authority, loopback, and this home
/// among the profiles it serves.
pub fn endpoint_from_identify(payload: &Value, home: &str) -> Option<GatewayEndpoint> {
    if payload.get("runtime_protocol").and_then(Value::as_u64) != Some(1) || payload.get("state").and_then(Value::as_str) != Some("ready") {
        return None;
    }
    let capability = payload.get("capabilities").and_then(Value::as_array).into_iter().flatten().any(|value| value.as_str() == Some("session-authority-v1"));
    if !capability { return None }
    let api_origin = str_of(payload.get("api_origin"));
    if !loopback_origin(&api_origin) { return None }
    let profiles = payload.get("served_profiles").and_then(Value::as_array).cloned().unwrap_or_default();
    let mine = profiles.iter().find(|entry| same_home(&str_of(entry.get("home")), home))?;
    let profile_id = str_of(mine.get("profile_id"));
    let instance_id = str_of(payload.get("instance_id"));
    if profile_id.is_empty() || instance_id.is_empty() { return None }
    let version = str_of(payload.get("code_version"));
    let code_sha = str_of(payload.get("code_sha"));
    Some(GatewayEndpoint {
        api_origin,
        ws_url: None,
        ws_protocol: None,
        ticket_prefix: None,
        profile_id,
        instance_id,
        version: (!version.is_empty()).then_some(version),
        code_sha: (!code_sha.is_empty()).then_some(code_sha),
    })
}

/// The endpoint `resolve-profile` (or a grant's `endpoint`) names, or `None` when it is not one to dial.
pub fn endpoint_from_resolved(raw: &Value) -> Option<GatewayEndpoint> {
    let profile_id = str_of(raw.get("profile_id"));
    let instance_id = str_of(raw.get("instance_id"));
    if profile_id.is_empty() || instance_id.is_empty() { return None }
    let ws_url = str_of(raw.get("ws_url"));
    let named_origin = str_of(raw.get("api_origin"));
    let api_origin = if loopback_origin(&named_origin) {
        named_origin
    } else {
        ws_url.replacen("ws", "http", 1).trim_end_matches("/api/ws").to_string()
    };
    if !loopback_origin(&api_origin) { return None }
    let ws_protocol = str_of(raw.get("ws_protocol"));
    let ticket_prefix = str_of(raw.get("ticket_protocol_prefix"));
    let version = str_of(raw.get("code_version"));
    let code_sha = str_of(raw.get("code_sha"));
    Some(GatewayEndpoint {
        api_origin,
        ws_url: loopback_ws(&ws_url).then_some(ws_url),
        ws_protocol: (!ws_protocol.is_empty()).then_some(ws_protocol),
        ticket_prefix: (!ticket_prefix.is_empty()).then_some(ticket_prefix),
        profile_id,
        instance_id,
        version: (!version.is_empty()).then_some(version),
        code_sha: (!code_sha.is_empty()).then_some(code_sha),
    })
}

/// The verdict `resolve-profile` returns, in the shape callers read.
pub fn verdict_from_resolve(answer: &Value) -> GatewayVerdict {
    let state = str_of(answer.get("state"));
    let state = if state.is_empty() { "unknown".to_string() } else { state };
    let reason = str_of(answer.get("reason_code"));
    let detail = str_of(answer.get("detail"));
    let message = str_of(answer.get("message"));
    let attachable = answer.get("attachable").and_then(Value::as_bool) == Some(true);
    let endpoint = if attachable { answer.get("endpoint").and_then(endpoint_from_resolved) } else { None };
    let install = str_of(answer.get("install_code_sha"));
    let mut verdict = GatewayVerdict {
        state,
        reason_code: if reason.is_empty() { str_of(answer.get("state")) } else { reason },
        detail: (!detail.is_empty()).then_some(detail),
        message: (!message.is_empty()).then_some(message),
        attachable: attachable && endpoint.is_some(),
        update_fenced: answer.get("update_fenced").and_then(Value::as_bool) == Some(true),
        endpoint,
        install_code_sha: (!install.is_empty()).then_some(install),
        legacy: false,
    };
    if verdict.reason_code.is_empty() { verdict.reason_code = "unknown".to_string() }
    // Attachable but nothing dialable: say that, rather than "ready" and no endpoint.
    if attachable && verdict.endpoint.is_none() { verdict.message = Some("gateway ready: the owner named no endpoint to dial".to_string()) }
    verdict
}

/// The verdict the same fields make when an older gateway answered `identify`.
pub fn verdict_from_identify(answer: &Value, home: &str) -> GatewayVerdict {
    let endpoint = endpoint_from_identify(answer, home);
    let state = str_of(answer.get("state"));
    let reason = str_of(answer.get("reason_code"));
    let detail = str_of(answer.get("detail"));
    let state = if state.is_empty() { "unknown".to_string() } else { state };
    let reason = if reason.is_empty() { state.clone() } else { reason };
    GatewayVerdict {
        message: endpoint.is_none().then(|| format!("gateway {state}: {reason}")),
        state,
        reason_code: reason,
        detail: (!detail.is_empty()).then_some(detail),
        attachable: endpoint.is_some(),
        update_fenced: false,
        endpoint,
        install_code_sha: None,
        legacy: true,
    }
}

/// What the home's owner says about itself: `resolve-profile` when it has that verb, `identify`
/// when it is older. A home with no control socket is `absent`, which is a verdict too.
pub fn gateway_verdict(home: &Path) -> GatewayVerdict {
    let served = serve_home(home);
    let resolved = ask_control(home, |socket| {
        control_request(socket, &json!({ "protocol": 1, "id": 1, "verb": "resolve-profile", "params": { "home": served } }), CONTROL_TIMEOUT)
    });
    match resolved {
        Ok(answer) => verdict_from_resolve(&answer),
        Err(refusal) if owner_gone(&refusal) => GatewayVerdict::no_owner("absent", "no_control_socket", None),
        // A root socket that does not serve this named profile: no gateway here.
        Err(refusal) if refusal.contains("profile_mismatch") => GatewayVerdict::no_owner("absent", "profile_mismatch", Some(refusal)),
        // Only "this gateway is older than the verb" falls through to identify.
        Err(refusal) if refusal.contains("unknown verb") && refusal.contains("resolve-profile") => {
            match ask_control(home, |socket| control_request(socket, &json!({ "protocol": 1, "id": 1, "verb": "identify" }), CONTROL_TIMEOUT)) {
                Ok(answer) => verdict_from_identify(&answer, &served),
                Err(refusal) if owner_gone(&refusal) => GatewayVerdict::no_owner("absent", "no_control_socket", None),
                Err(refusal) => GatewayVerdict::no_owner("inaccessible", "control_refused", Some(refusal)),
            }
        }
        Err(refusal) => GatewayVerdict::no_owner("inaccessible", "control_refused", Some(refusal)),
    }
}

/// One ticket for `endpoint` (`interactive`: create, read, submit, control, approve, respond).
/// Single-use and 30 s, so it is minted at dial time and never kept.
///
/// `restart_wait: refuse` keeps a poller from parking on a restart's wait; an owner older than that
/// key refuses the parameters, and the retry without it is the contract's own instruction.
pub fn gateway_ticket(home: &Path, endpoint: &GatewayEndpoint) -> Result<String, String> {
    let params = json!({
        "profile_id": endpoint.profile_id,
        "instance_id": endpoint.instance_id,
        "purpose": "interactive",
        "restart_wait": "refuse",
    });
    let mint = |params: Value| {
        ask_control(home, |socket| control_request(socket, &json!({ "protocol": 1, "id": 1, "verb": "session-ticket", "params": params }), CONTROL_TIMEOUT))
    };
    let answer = match mint(params.clone()) {
        Err(refusal) if refusal.contains("invalid bootstrap parameters") => {
            mint(json!({
                "profile_id": endpoint.profile_id,
                "instance_id": endpoint.instance_id,
                "purpose": "interactive",
            }))?
        }
        other => other?,
    };
    let ticket = str_of(answer.get("ticket"));
    // What the owner must echo back: a ticket for another instance or profile is refused at the
    // upgrade, so it is refused here with a message that says so.
    let profile = answer.get("profile_id");
    let echoes = profile.is_none() || str_of(profile) == endpoint.profile_id;
    let protocol = answer.get("runtime_protocol");
    let ticket_ok = !ticket.is_empty() && echoes && str_of(answer.get("instance_id")) == endpoint.instance_id
        && (protocol.is_none() || protocol.and_then(Value::as_u64) == Some(1));
    if !ticket_ok {
        return Err("Hermes refused a gateway ticket".to_string());
    }
    Ok(ticket)
}

/// The grant the command printed, or `None` when the line is not one it prints. The command emits
/// one JSON object (a verdict object when it cannot attach: no `url`, no `ticket`).
pub fn grant_from_attach(stdout: &str) -> Option<GatewayGrant> {
    let line = stdout.trim().split('\n').next_back()?.trim();
    let data: Value = serde_json::from_str(line).ok()?;
    if data.get("state").and_then(Value::as_str) != Some("ready") { return None }
    let url = str_of(data.get("url"));
    if !loopback_ws(&url) { return None }
    let protocols: Vec<String> = data.get("protocols").and_then(Value::as_array).into_iter().flatten()
        .filter_map(Value::as_str).filter(|value| !value.is_empty()).map(str::to_string).collect();
    let ticket = str_of(data.get("ticket"));
    let mut endpoint = data.get("endpoint").and_then(endpoint_from_resolved)?;
    if ticket.is_empty() || protocols.is_empty() { return None }
    // The URL and protocol the command names win over what its endpoint record implies.
    endpoint.ws_url = Some(url.clone());
    let protocol = str_of(data.get("protocol"));
    if !protocol.is_empty() { endpoint.ws_protocol = Some(protocol) }
    let client_code_sha = str_of(data.get("client_code_sha"));
    Some(GatewayGrant { url, protocols, ticket, endpoint, client_code_sha: (!client_code_sha.is_empty()).then_some(client_code_sha) })
}

// ---- the WebSocket -----------------------------------------------------------------------------

/// SHA-1, for the upgrade's `Sec-WebSocket-Accept` check. WebSocket is the only user.
fn sha1(input: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut message = input.to_vec();
    let bit_len = (message.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 { message.push(0) }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 80];
        for (index, word) in block.chunks(4).enumerate() {
            w[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for index in 16..80 { w[index] = (w[index - 3] ^ w[index - 8] ^ w[index - 14] ^ w[index - 16]).rotate_left(1) }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (index, word) in w.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*word);
            e = d; d = c; c = b.rotate_left(30); b = a; a = temp;
        }
        h[0] = h[0].wrapping_add(a); h[1] = h[1].wrapping_add(b); h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d); h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (index, word) in h.iter().enumerate() { out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes()) }
    out
}

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// One server frame: its opcode and payload.
struct Frame {
    opcode: u8,
    payload: Vec<u8>,
}

/// A masked client frame.
fn client_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mask: [u8; 4] = rand::random();
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | opcode);
    if payload.len() < 126 {
        out.push(0x80 | payload.len() as u8);
    } else if payload.len() < 65536 {
        out.push(0x80 | 126);
        out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    out.extend_from_slice(&payload.iter().enumerate().map(|(index, byte)| byte ^ mask[index % 4]).collect::<Vec<u8>>());
    out
}

fn read_frame(stream: &mut TcpStream) -> std::io::Result<Frame> {
    let mut header = [0u8; 2];
    stream.read_exact(&mut header)?;
    let opcode = header[0] & 0x0f;
    let masked = header[1] & 0x80 != 0;
    let mut length = u64::from(header[1] & 0x7f);
    if length == 126 {
        let mut wider = [0u8; 2];
        stream.read_exact(&mut wider)?;
        length = u64::from(u16::from_be_bytes(wider));
    } else if length == 127 {
        let mut wider = [0u8; 8];
        stream.read_exact(&mut wider)?;
        length = u64::from_be_bytes(wider);
    }
    // A gateway frame is a session row at most: 16 MiB is the refusal point.
    if length > 16 * 1024 * 1024 { return Err(std::io::Error::other("oversized gateway frame")) }
    let mut mask = [0u8; 4];
    if masked { stream.read_exact(&mut mask)? }
    let mut payload = vec![0u8; length as usize];
    stream.read_exact(&mut payload)?;
    if masked {
        for (index, byte) in payload.iter_mut().enumerate() { *byte ^= mask[index % 4] }
    }
    Ok(Frame { opcode, payload })
}

/// One attachment to the owner: the socket, the calls waiting on it, and the readiness handshake.
pub struct SocketLink {
    socket: Mutex<TcpStream>,
    calls: Arc<Calls>,
    ready: Arc<Ready>,
    exited: AtomicBool,
    closing: AtomicBool,
    next_id: AtomicU64,
    exits: Mutex<Vec<Arc<dyn Fn(String) + Send + Sync>>>,
    on_event: Arc<dyn Fn(Value) + Send + Sync>,
    on_request: Arc<dyn Fn(Value) + Send + Sync>,
}

#[derive(Default)]
struct Calls {
    answered: Mutex<HashMap<String, PendingAnswer>>,
    wake: Condvar,
}

#[derive(Clone)]
enum PendingAnswer { Pending, Answer(Result<Value, RpcError>), Gone(RpcError) }

#[derive(Default)]
struct Ready {
    state: Mutex<Option<Result<(), String>>>,
    wake: Condvar,
}

impl SocketLink {
    fn from_stream(
        stream: TcpStream,
        on_event: Arc<dyn Fn(Value) + Send + Sync>,
        on_request: Arc<dyn Fn(Value) + Send + Sync>,
    ) -> Arc<SocketLink> {
        let link = Arc::new(SocketLink { socket: Mutex::new(stream), calls: Arc::new(Calls::default()), ready: Arc::new(Ready::default()), exited: AtomicBool::new(false), closing: AtomicBool::new(false), next_id: AtomicU64::new(1), exits: Mutex::new(Vec::new()), on_event, on_request });
        // The reader owns its own handle on the socket: a blocked read must never hold the
        // write lock, or the first request after `gateway.ready` would wait on it forever.
        let reader_stream = link.socket.lock().ok().and_then(|socket| socket.try_clone().ok()).expect("the gateway socket clones");
        let reader = Arc::clone(&link);
        std::thread::spawn(move || reader.read_loop(reader_stream));
        // The owner's readiness budget: a socket that never says `gateway.ready` is a failed start.
        let timer = Arc::clone(&link);
        std::thread::spawn(move || {
            let deadline = Instant::now() + READY_TIMEOUT;
            while Instant::now() < deadline {
                if timer.exited.load(Ordering::SeqCst) || timer.is_ready() { return }
                std::thread::sleep(Duration::from_millis(25));
            }
            timer.failed("the Hermes gateway did not become ready");
        });
        link
    }

    fn is_ready(&self) -> bool {
        self.ready.state.lock().map(|state| state.is_some()).unwrap_or(false)
    }

    fn send(&self, payload: &[u8]) -> Result<(), RpcError> {
        if self.exited.load(Ordering::SeqCst) { return Err(RpcError::new("the Hermes gateway connection is not open")) }
        let mut socket = self.socket.lock().map_err(|_| RpcError::new("the gateway socket is poisoned"))?;
        socket.write_all(&client_frame(0x1, payload)).map_err(|error| RpcError::new(error.to_string()))
    }

    fn send_value(&self, frame: &Value) -> Result<(), RpcError> {
        self.send(serde_json::to_string(frame).unwrap_or_default().as_bytes())
    }

    fn read_loop(self: Arc<Self>, mut socket: TcpStream) {
        // The reader read ahead: bytes the owner already sent sit unread in this handle.
        loop {
            let frame = read_frame(&mut socket);
            let frame = match frame {
                Ok(frame) => frame,
                Err(_error) => {
                    self.failed("the Hermes gateway closed the connection");
                    return;
                }
            };
            match frame.opcode {
                0x9 => { let _ = socket.write_all(&client_frame(0xA, &frame.payload)); }
                0x8 => {
                    let reason = String::from_utf8_lossy(&frame.payload).to_string();
                    self.failed(&format!("the Hermes gateway closed the connection ({reason})"));
                    return;
                }
                0x1 => {
                    let Ok(text) = String::from_utf8(frame.payload) else { continue };
                    let Ok(message) = serde_json::from_str::<Value>(&text) else { continue };
                    if message.get("method").and_then(Value::as_str) == Some("event") {
                        if message.get("params").and_then(|params| params.get("type")).and_then(Value::as_str) == Some("gateway.ready") {
                            self.mark_ready();
                            continue;
                        }
                        if let Some(params) = message.get("params").filter(|params| params.is_object()) {
                            (self.on_event)(params.clone());
                        }
                        continue;
                    }
                    let Some(id) = message.get("id") else { continue };
                    let key = match id {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    };
                    let mut took = false;
                    if let Ok(mut answered) = self.calls.answered.lock()
                        && let Some(slot) = answered.get_mut(&key)
                    {
                        if matches!(slot, PendingAnswer::Pending) {
                            *slot = PendingAnswer::Answer(match message.get("error") {
                                Some(error) => Err(RpcError {
                                    message: str_of(error.get("message")),
                                    code: error.get("code").and_then(Value::as_i64),
                                    data: error.get("data").cloned().unwrap_or(Value::Null),
                                }),
                                None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                            });
                        }
                        took = true;
                    }
                    if took {
                        self.calls.wake.notify_all();
                        continue;
                    }
                    // No pending call matches: a server→client request (approval, clarify, sudo).
                    if message.get("method").is_some() { (self.on_request)(message) }
                }
                _ => {}
            }
        }
    }


    fn mark_ready(&self) {
        if let Ok(mut state) = self.ready.state.lock() {
            if state.is_none() { *state = Some(Ok(())) }
        }
        self.ready.wake.notify_all();
    }

    fn failed(&self, detail: &str) {
        if self.exited.load(Ordering::SeqCst) || self.closing.load(Ordering::SeqCst) { return }
        self.exited.store(true, Ordering::SeqCst);
        if let Ok(mut state) = self.ready.state.lock() {
            if state.is_none() { *state = Some(Err(detail.to_string())) }
        }
        self.ready.wake.notify_all();
        if let Ok(mut answered) = self.calls.answered.lock() {
            for slot in answered.values_mut() {
                if matches!(slot, PendingAnswer::Pending) { *slot = PendingAnswer::Gone(RpcError::new(detail)); }
            }
        }
        self.calls.wake.notify_all();
        if let Ok(exits) = self.exits.lock() {
            for listener in exits.iter() { listener(detail.to_string()) }
        }
    }

    /// Dial the owner's URL with its subprotocols and wait only for the socket. `ready` waits for
    /// the owner's `gateway.ready`, as the stdio child's does.
    pub fn dial(
        url: &str,
        protocols: &[String],
        protocol: &str,
        on_event: Arc<dyn Fn(Value) + Send + Sync>,
        on_request: Arc<dyn Fn(Value) + Send + Sync>,
    ) -> Result<Arc<SocketLink>, String> {
        // The workspace declares no TLS stack, and a local gateway serves plain ws on loopback;
        // a wss endpoint is refused in its own words rather than dialled as if it were plain.
        let Some(rest) = url.strip_prefix("ws://") else {
            if url.starts_with("wss://") { return Err("the Hermes gateway named a wss:// URL; this build dials plain ws only".to_string()) }
            return Err("the Hermes gateway named no WebSocket URL".to_string());
        };
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let path = format!("/{path}");
        let mut stream = TcpStream::connect(authority).map_err(|_| "the Hermes gateway refused the connection".to_string())?;
        let _ = stream.set_read_timeout(Some(CONTROL_TIMEOUT));
        let _ = stream.set_write_timeout(Some(CONTROL_TIMEOUT));
        let key: [u8; 16] = rand::random();
        let key = base64::engine::general_purpose::STANDARD.encode(key);
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {authority}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {}\r\n\r\n",
            protocols.join(", ")
        );
        stream.write_all(request.as_bytes()).map_err(|_| "the Hermes gateway refused the connection".to_string())?;
        let mut headers = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            match stream.read(&mut byte) {
                Ok(0) => return Err("the Hermes gateway refused the connection".to_string()),
                Ok(_) => {
                    headers.push(byte[0]);
                    if headers.len() > MAX_HEADERS { return Err("the Hermes gateway sent oversized headers".to_string()) }
                    if headers.ends_with(b"\r\n\r\n") { break }
                }
                Err(_) => return Err("the Hermes gateway refused the connection".to_string()),
            }
        }
        let headers = String::from_utf8_lossy(&headers).to_string();
        let mut lines = headers.split("\r\n");
        let status = lines.next().unwrap_or_default();
        if !status.contains(" 101 ") { return Err("the Hermes gateway refused the connection".to_string()) }
        let mut negotiated = String::new();
        let mut accept = String::new();
        for line in lines {
            let Some((name, value)) = line.split_once(':') else { continue };
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            if name == "sec-websocket-accept" { accept = value.clone() }
            if name == "sec-websocket-protocol" { negotiated = value }
        }
        let expected = base64::engine::general_purpose::STANDARD.encode(sha1(format!("{key}{WS_GUID}").as_bytes()));
        // A 101 without the exact accept is a proxy answering, not this owner's upgrade.
        if accept != expected { return Err("the Hermes gateway accepted the wrong key".to_string()) }
        // The owner echoes its protocol when the ticket was accepted; anything else is a mismatch.
        if negotiated != protocol {
            let _ = stream.write_all(&client_frame(0x8, &[0x03, 0xEA]));
            return Err(format!("the Hermes gateway negotiated {} protocol", if negotiated.is_empty() { "no" } else { &negotiated }));
        }
        let _ = stream.set_read_timeout(None);
        Ok(SocketLink::from_stream(stream, on_event, on_request))
    }

    /// Dial the endpoint with the ticket as the second subprotocol.
    pub fn open(
        endpoint: &GatewayEndpoint,
        ticket: &str,
        on_event: Arc<dyn Fn(Value) + Send + Sync>,
        on_request: Arc<dyn Fn(Value) + Send + Sync>,
    ) -> Result<Arc<SocketLink>, String> {
        let origin = endpoint.api_origin.replacen("https:", "wss:", 1).replacen("http:", "ws:", 1);
        let url = endpoint.ws_url.clone().unwrap_or_else(|| format!("{origin}/api/ws"));
        let protocol = endpoint.ws_protocol.clone().unwrap_or_else(|| GATEWAY_PROTOCOL.to_string());
        let prefix = endpoint.ticket_prefix.clone().unwrap_or_else(|| TICKET_PREFIX.to_string());
        SocketLink::dial(&url, &[protocol.clone(), format!("{prefix}{ticket}")], &protocol, on_event, on_request)
    }

    /// Dial a grant the CLI minted: its URL, its own subprotocols, the protocol it says the owner speaks.
    pub fn open_grant(
        grant: &GatewayGrant,
        on_event: Arc<dyn Fn(Value) + Send + Sync>,
        on_request: Arc<dyn Fn(Value) + Send + Sync>,
    ) -> Result<Arc<SocketLink>, String> {
        let protocol = grant.endpoint.ws_protocol.clone().or_else(|| grant.protocols.first().cloned()).unwrap_or_else(|| GATEWAY_PROTOCOL.to_string());
        SocketLink::dial(&grant.url, &grant.protocols, &protocol, on_event, on_request)
    }
}

impl Link for SocketLink {
    fn attached(&self) -> bool { true }
    fn exited(&self) -> bool { self.exited.load(Ordering::SeqCst) }

    fn request(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        if self.exited.load(Ordering::SeqCst) { return Err(RpcError::new("hermes is not running")) }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        if let Ok(mut answered) = self.calls.answered.lock() { answered.insert(id.clone(), PendingAnswer::Pending); }
        self.send_value(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut answered = match self.calls.answered.lock() {
            Ok(answered) => answered,
            Err(_) => return Err(RpcError::new("the gateway call table is poisoned")),
        };
        loop {
            match answered.get(&id) {
                Some(PendingAnswer::Answer(_)) | Some(PendingAnswer::Gone(_)) => {
                    let answer = match answered.remove(&id) {
                        Some(PendingAnswer::Answer(answer)) => answer,
                        Some(PendingAnswer::Gone(error)) => Err(error),
                        _ => Err(RpcError::new("the gateway answered nothing")),
                    };
                    return answer;
                }
                Some(PendingAnswer::Pending) | None => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                answered.remove(&id);
                return Err(RpcError::new(format!("hermes did not answer {method}")));
            }
            let Ok((next, _)) = self.calls.wake.wait_timeout(answered, left) else {
                answered = self.calls.answered.lock().map_err(|_| RpcError::new("the gateway call table is poisoned"))?;
                continue;
            };
            answered = next;
        }
    }

    fn respond(&self, id: &Value, result: Value) {
        if self.exited.load(Ordering::SeqCst) { return }
        let _ = self.send_value(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn ready(&self) -> Result<(), String> {
        let mut state = match self.ready.state.lock() {
            Ok(state) => state,
            Err(_) => return Err("the gateway readiness is poisoned".to_string()),
        };
        loop {
            if let Some(answer) = state.clone() { return answer }
            let Ok((next, _)) = self.ready.wake.wait_timeout(state, Duration::from_millis(500)) else {
                return Err("the gateway readiness is poisoned".to_string());
            };
            state = next;
        }
    }

    fn on_exit(&self, listener: Arc<dyn Fn(String) + Send + Sync>) {
        if let Ok(mut exits) = self.exits.lock() { exits.push(listener) }
    }

    fn kill(&self) {
        if self.exited.load(Ordering::SeqCst) { return }
        // `closing` keeps the socket's own close from being reported as a failure, but the listeners
        // still hear about it, the way a child's exit reaches them.
        self.closing.store(true, Ordering::SeqCst);
        if let Ok(mut socket) = self.socket.lock() {
            let _ = socket.write_all(&client_frame(0x8, &[0x03, 0xE8]));
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
        self.exited.store(true, Ordering::SeqCst);
        if let Ok(mut answered) = self.calls.answered.lock() {
            for slot in answered.values_mut() {
                if matches!(slot, PendingAnswer::Pending) { *slot = PendingAnswer::Gone(RpcError::new("hermes is not running")); }
            }
        }
        self.calls.wake.notify_all();
        if let Ok(exits) = self.exits.lock() {
            for listener in exits.iter() { listener("hermes detached from the gateway".to_string()) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_origins_and_urls_are_the_only_ones() {
        assert!(loopback_origin("http://127.0.0.1:1234"));
        assert!(!loopback_origin("http://localhost:1234"));
        assert!(!loopback_origin("https://127.0.0.1:1234/x"));
        assert!(loopback_ws("ws://127.0.0.1:1234/api/ws"));
        assert!(!loopback_ws("ws://127.0.0.1:1234"));
        assert!(!loopback_ws("ws://10.0.0.1:1234/api/ws"));
    }

    #[test]
    fn the_pointer_shape_is_the_contract_s_one() {
        assert!(pointer_shape("/tmp/hermes-gw-0123456789abcdef/control.sock"));
        assert!(!pointer_shape("/tmp/hermes-gw-0123456789abcde/control.sock"));
        assert!(!pointer_shape("/tmp/other/control.sock"));
        assert!(!pointer_shape("relative/hermes-gw-0123456789abcdef/control.sock"));
    }

    #[test]
    fn an_identify_answer_must_name_this_home_ready_and_private() {
        let answer = json!({
            "runtime_protocol": 1,
            "state": "ready",
            "capabilities": ["session-authority-v1"],
            "served_profiles": [{ "profile_id": "/home/u/.hermes", "home": "/home/u/.hermes/" }],
            "instance_id": "i",
            "api_origin": "http://127.0.0.1:42",
        });
        assert!(endpoint_from_identify(&answer, "/home/u/.hermes").is_some());
        assert!(endpoint_from_identify(&answer, "/home/u/other").is_none());
        let mut not_ready = answer.clone();
        not_ready["state"] = json!("starting");
        assert!(endpoint_from_identify(&not_ready, "/home/u/.hermes").is_none());
        let mut public = answer.clone();
        public["api_origin"] = json!("http://192.168.1.5:42");
        assert!(endpoint_from_identify(&public, "/home/u/.hermes").is_none());
    }

    #[test]
    fn a_verdict_without_an_endpoint_is_not_attachable_and_says_so() {
        let verdict = verdict_from_resolve(&json!({ "state": "ready", "attachable": true, "endpoint": null }));
        assert!(!verdict.attachable);
        assert_eq!(verdict.message.as_deref(), Some("gateway ready: the owner named no endpoint to dial"));
    }

    #[test]
    fn an_identify_verdict_names_the_owner_s_own_words_when_not_attachable() {
        let verdict = verdict_from_identify(&json!({ "state": "incompatible", "reason_code": "too_old" }), "/home/u/.hermes");
        assert!(!verdict.attachable);
        assert_eq!(verdict.message.as_deref(), Some("gateway incompatible: too_old"));
        assert!(verdict.legacy);
    }

    fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

    #[test]
    fn sha1_matches_the_known_digest() {
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }

    #[test]
    fn the_accept_key_is_the_rfc_one() {
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        let accept = base64::engine::general_purpose::STANDARD.encode(sha1(format!("{key}{WS_GUID}").as_bytes()));
        assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn a_grant_must_be_ready_loopback_and_carry_a_ticket() {
        let line = json!({
            "state": "ready",
            "url": "ws://127.0.0.1:42/api/ws",
            "protocol": "hermes-gateway-v1",
            "protocols": ["hermes-gateway-v1", "hermes-gateway-ticket.t"],
            "ticket": "t",
            "endpoint": { "profile_id": "p", "instance_id": "i", "api_origin": "http://127.0.0.1:42" },
        }).to_string();
        assert!(grant_from_attach(&line).is_some());
        let mut not_ready = serde_json::from_str::<Value>(&line).unwrap();
        not_ready["state"] = json!("absent");
        assert!(grant_from_attach(&not_ready.to_string()).is_none());
        let mut no_ticket = serde_json::from_str::<Value>(&line).unwrap();
        no_ticket["ticket"] = json!("");
        assert!(grant_from_attach(&no_ticket.to_string()).is_none());
    }

    #[test]
    fn only_a_named_profile_walks_up_to_its_root() {
        assert_eq!(rendezvous_homes(Path::new("/h/.hermes")), vec![PathBuf::from("/h/.hermes")]);
        assert_eq!(
            rendezvous_homes(Path::new("/h/.hermes/profiles/work")),
            vec![PathBuf::from("/h/.hermes/profiles/work"), PathBuf::from("/h/.hermes")]
        );
        assert_eq!(rendezvous_homes(Path::new("/h/.hermes/profiles/.hidden")), vec![PathBuf::from("/h/.hermes/profiles/.hidden")]);
    }
}
