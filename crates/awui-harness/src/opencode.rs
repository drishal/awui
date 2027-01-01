//! OpenCode 2's HTTP API, as a server shared by one adapter (`opencode.ts`).
//! Sessions are created on the first prompt, not on opening a chat. All model
//! catalogs, roles, events and transcripts come from OpenCode itself.
use std::io::BufRead;
use std::process::Stdio;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc::UnboundedSender};
use crate::http;
use crate::opencode_messages as messages;
use crate::opencode_updates as updates;
use crate::types::{Adapter, Capabilities, HarnessEvent, HarnessStatus, LiveChat, NoticeLevel, SessionRow, TodoItem};

#[derive(Clone)]
struct Connection { child: Arc<Mutex<Option<Arc<awui_core::process::OwnedChild>>>>, base: http::Base, password: String }
impl Connection {
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let request = match body { Some(body) => http::Request::json(body.to_string()), None => http::Request::default() }.basic("opencode", &self.password);
        let bytes = http::call(&self.base, method, path, &request)?;
        if bytes.is_empty() { Ok(Value::Null) } else { serde_json::from_slice(&bytes).map_err(|error| error.to_string()) }
    }
    /// Whether the child this connection was made for is still running. An attached server has
    /// no child of ours, so only a failed call can tell it is gone.
    fn alive(&self) -> bool {
        self.child.lock().ok().and_then(|mut child| child.as_mut().map(|child| matches!(child.try_wait(), Ok(None)))).unwrap_or(true)
    }
    /// End the child, when it is ours.
    fn stop(&self) {
        if let Ok(mut child) = self.child.lock() && let Some(child) = child.take() { child.terminate(); }
    }
    fn catalog(&self, cwd: &str) -> Result<Value, String> {
        let location = location_query(cwd);
        let raw_models = self.call("GET", &format!("/api/model?{location}"), None)?.get("data").cloned().unwrap_or_else(|| json!([]));
        let raw_agents = self.call("GET", &format!("/api/agent?{location}"), None)?.get("data").cloned().unwrap_or_else(|| json!([]));
        let fallback = self.call("GET", &format!("/api/model/default?{location}"), None)?.get("data").cloned().unwrap_or(Value::Null);
        let (models, windows) = messages::models(&raw_models);
        let agents = messages::primary_agents(&raw_agents);
        let model = messages::model_key(&fallback);
        let thinking_level = messages::level_of(&fallback);
        let thinking_levels = model.as_ref().and_then(|key| models.iter().find(|entry| entry["key"] == *key))
            .and_then(|model| model.get("levels").cloned()).unwrap_or_else(|| json!([]));
        let window = model.as_ref().and_then(|key| windows.get(key)).copied().unwrap_or(0);
        Ok(json!({"models":models,"agents":agents,"thinkingLevels":thinking_levels,
            "defaultModel":{"model":model,"thinkingLevel":thinking_level},"_rawModels":raw_models,"_rawAgents":raw_agents,"_window":window}))
    }
}

/// One chat's config: the project's models and roles, with the choices its own session record makes.
fn chat_config(mut catalog: Value, record: &Value) -> Value {
    let model = record.get("model").unwrap_or(&Value::Null);
    catalog["model"] = messages::model_key(model).map(Value::String).unwrap_or(Value::Null);
    catalog["thinkingLevel"] = messages::level_of(model).map(Value::String).unwrap_or(Value::Null);
    // The levels are the chat's own model's: the catalogue knows only the default model's.
    catalog["thinkingLevels"] = catalog["models"].as_array().into_iter().flatten().find(|entry| !entry["key"].is_null() && entry["key"] == catalog["model"])
        .and_then(|entry| entry.get("levels").cloned()).unwrap_or_else(|| json!([]));
    catalog["agent"] = record.get("agent").cloned().unwrap_or(Value::Null);
    // A session can run under a role this project does not list; the picker must still name it.
    if let Some(agent) = catalog["agent"].as_str().map(str::to_string)
        && let Some(agents) = catalog["agents"].as_array_mut()
        && !agents.iter().any(|entry| entry["id"].as_str() == Some(&agent))
    { agents.insert(0, json!({"id":agent,"label":agent,"description":"This session's primary agent"})); }
    catalog.as_object_mut().map(|fields|fields.retain(|key,_|!key.starts_with('_')));
    catalog
}

/// Mutable native state is behind Arcs so prompt/config tasks can synchronize
/// without duplicating server connections or accidentally mixing session ids.
struct OwnedToolServer { name:String, config:Value }
struct ChatState {
    /// The adapter's shared server, resolved per call: a restarted child must not strand a chat
    /// on a dead connection.
    server: Arc<Server>,
    cwd: String,
    record: Mutex<Value>,
    catalog: Mutex<Value>,
    session: Mutex<String>,
    creating: Mutex<bool>,
    ready: Notify,
    events: UnboundedSender<HarnessEvent>,
    tools: Mutex<std::collections::HashMap<String, String>>,
    delegations: Mutex<crate::opencode_children::Delegations>,
    forms: Arc<Mutex<std::collections::HashMap<String, Value>>>,
    todos: Mutex<Vec<TodoItem>>,
    /// What OpenCode holds undelivered: id, text, delivery, and how many files came with it.
    inbox: Mutex<Vec<(String, String, String, u32)>>,

    /// Forms whose cards were answered or withdrawn elsewhere (the harness's own reply
    /// event, a stop): their field cards close without a second answer, and a re-created
    /// form with the same id is not asked twice.
    withdrawn: Mutex<HashSet<String>>,
    /// Cards the connection already raised, by request id. A form whose cards were
    /// answered in another client is not asked again when OpenCode re-announces it.
    raised: Arc<Mutex<HashSet<String>>>,
    /// What the last model call held: the context figure. The session's own totals count every
    /// call's re-read prompt again, so they are `usage`, never this.
    tokens: Mutex<u64>,
    usage: Mutex<crate::types::HarnessUsage>,
    streamed: Mutex<String>,
    starting_stream: Mutex<bool>,
    /// The event stream has answered and is receiving events; a prompt waits for it so a
    /// fast turn cannot finish before the stream that reports its end is attached.
    stream: Attached,
    /// A prompt was accepted and its execution's end has not been folded yet.
    turn_open: std::sync::atomic::AtomicBool,
    /// The assistant message whose final text streamed in: a reconnect settling a turn it
    /// already saw end must not show that answer a second time.
    answered: Mutex<String>,
    disposed: std::sync::atomic::AtomicBool,
    tool_env: Vec<(String,String)>,
    tool_servers: Mutex<Option<Vec<OwnedToolServer>>>,
    /// This open chat's claim on the shared server, released after its tools unregister.
    lease: Mutex<Option<Lease>>,
}
pub struct OpenCodeChat { shared: Arc<ChatState> }
#[derive(Clone)]
pub struct OpenCodeAdapter {
    pub id: String,
    pub display_name: String,
    pub program: String,
    server: Arc<Server>,
    env: awui_core::user_config::EnvMap,
    listing: crate::listing_cache::Listing,
}
impl OpenCodeAdapter {
    pub fn new() -> Self {
        let program = std::env::var("OPENCODE_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "opencode".to_string());
        let adapter = Self { id:"opencode".to_string(), display_name:"OpenCode".to_string(), program, server: Arc::new(Server::default()), env: Default::default(), listing: Default::default() };
        adapter.server.set_program(adapter.program.clone());
        adapter
    }
    /// An attached server for one test or caller, without mutating the process environment.
    pub fn with_external(base_url:&str,password:&str)->Self {
        let adapter=Self::new();
        if let Ok(base)=http::parse_base(base_url){
            adapter.server.attach(Connection { child:Arc::new(Mutex::new(None)),base,password:password.into() });
        }
        adapter
    }
    /// One shared server takes command and environment, but no per-chat argument list.
    pub fn with_launch(launch: Option<&awui_core::user_config::LaunchSetting>) -> Self {
        let mut adapter = Self::new();
        if let Some(launch) = launch {
            adapter.set_program(launch.command.clone().unwrap_or_else(|| adapter.program.clone()));
            adapter.env = launch.env.clone();
            adapter.server.set_env(launch.env.clone());
        }
        adapter
    }
    /// The shared server's working directory, as the reference's home folder is.
    pub fn with_launch_dir(self, dir: impl Into<std::path::PathBuf>) -> Self { self.server.set_launch_dir(dir); self }
    fn set_program(&mut self, program: String) { self.program = program.clone(); self.server.set_program(program); }
    /// The one OpenCode server, attached or started once, restarted when its child died. Asking for it starts its
    /// idle minute over: a list read with no chat open must not leave a server behind.
    fn connect(&self, cwd: &std::path::Path) -> Option<Connection> {
        let _lease = self.server.acquire();
        self.server.current(cwd)
    }
    /// Every row the shared server lists, unfiltered by workspace so one refresh serves any root.
    fn fetch_rows(&self, cwd: &std::path::Path) -> Option<crate::listing_cache::Listed> {
        let connection = self.connect(cwd)?;
        let response = connection.call("GET", "/api/session?parentID=null&limit=200", None).ok()?;
        let records = response.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
        Some(crate::listing_cache::Listed::whole(records.into_iter().map(|session| SessionRow {
            native_id: session.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            title: session.get("title").and_then(Value::as_str).unwrap_or("Untitled").to_string(),
            cwd: session.get("location").and_then(|location| location.get("directory")).and_then(Value::as_str).map(str::to_string),
            updated_at: session_date(&session, || last_message_at(&connection, session.get("id").and_then(Value::as_str).unwrap_or(""))),
        }).collect()))
    }
    fn recent_rows(rows: Vec<SessionRow>, roots: &[std::path::PathBuf], limit: usize) -> Vec<SessionRow> {
        rows.into_iter().filter(|row| row.cwd.as_deref().is_some_and(|cwd| roots.iter().any(|root| cwd.starts_with(root.to_string_lossy().as_ref())))).take(limit).collect()
    }
}

/// The one `opencode serve` every chat shares. Its runtime MCP set and its sessions live in the
/// child, so when it exits under open chats the next call starts another; a chat that names a
/// stale session finds it again in the restarted server's own store.
#[derive(Default)]
struct Server {
    /// The last start and how long a background retry waits after it.
    starts: Mutex<Option<(std::time::Instant,std::time::Duration)>>,
    /// What the last start that failed said on its way out, for the chat that asked for it.
    failure: Mutex<Option<String>>,
    connection: Mutex<Option<Connection>>,
    program: Mutex<String>,
    env: Mutex<awui_core::user_config::EnvMap>,
    launch_dir: Mutex<Option<std::path::PathBuf>>,
    /// Every live chat's session with the rules its chat writes there (None: it was given no
    /// tools). Recorded before the rules go on the wire, so the guard below can tell a chat's own
    /// session from one OpenCode made by itself.
    sessions: Mutex<std::collections::HashMap<String,Option<Vec<Value>>>>,
    /// Whether the one created-session observer has been started. With no tools on the server there
    /// is nothing to refuse, so it starts with the first tooled chat.
    watching: std::sync::atomic::AtomicBool,
    leases: Mutex<Leases>,
    /// Whether that observer's stream is attached now. A prompt waits for it: OpenCode replays nothing,
    /// so a child created before it listens would keep no rule and could call any chat's tools.
    observing: Attached,
}
/// Whether an event stream is attached, and the wait for it.
#[derive(Default)]
struct Attached { open: std::sync::atomic::AtomicBool, ready: Notify }
impl Attached {
    fn set(&self, open: bool) {
        self.open.store(open, std::sync::atomic::Ordering::SeqCst);
        if open { self.ready.notify_waiters(); }
    }
    async fn wait(&self) {
        loop {
            let waiting = self.ready.notified();
            tokio::pin!(waiting);
            waiting.as_mut().enable();
            if self.open.load(std::sync::atomic::Ordering::SeqCst) { return; }
            waiting.await;
        }
    }
}
/// How long a stop waits for the session's agents to end before it ends the session's own run.
const CHILD_STOP: std::time::Duration = std::time::Duration::from_secs(2);
/// The first wait before a background restart, doubled for each start that did not last, and its bound.
const RESTART_WAIT: std::time::Duration = std::time::Duration::from_secs(1);
const RESTART_WAIT_MAX: std::time::Duration = std::time::Duration::from_secs(60);
/// A start this long ago says nothing about the next one.
const RESTART_FORGET: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// How long the server outlives its last open chat.
const IDLE_STOP: std::time::Duration = std::time::Duration::from_secs(60);
/// Who holds the shared server, and since when nobody does.
#[derive(Default)]
struct Leases { held: usize, idle_since: Option<std::time::Instant>, timed: bool }
/// One open chat's claim on the shared OpenCode server.
struct Lease { server: Arc<Server> }
impl Drop for Lease {
    fn drop(&mut self) { Server::release(&self.server); }
}

impl Server {
    fn acquire(self: &Arc<Self>) -> Lease {
        if let Ok(mut leases)=self.leases.lock() { leases.held+=1; }
        Lease { server: Arc::clone(self) }
    }
    fn release(server: &Arc<Self>) {
        let Ok(mut leases)=server.leases.lock() else { return };
        leases.held-=1;
        if leases.held>0 { return }
        leases.idle_since=Some(std::time::Instant::now());
        // One timer, however often the server is let go in that minute.
        if std::mem::replace(&mut leases.timed,true) { return }
        let weak=Arc::downgrade(server);
        std::thread::spawn(move || {
            let mut wait=Some(IDLE_STOP);
            while let Some(left)=wait {
                std::thread::sleep(left);
                let Some(server)=weak.upgrade() else { return };
                wait=server.retire(std::time::Instant::now());
            }
        });
    }
    /// Stop our own server once nobody has held it for the grace; Some is how long to wait before looking again.
    /// The connection is taken under the lease lock, so a chat opening meanwhile starts another one.
    fn retire(&self, now: std::time::Instant) -> Option<std::time::Duration> {
        let mut leases=self.leases.lock().ok()?;
        let left=(leases.idle_since?+IDLE_STOP).saturating_duration_since(now);
        if leases.held==0 && !left.is_zero() { return Some(left) }
        leases.timed=false;
        if leases.held>0 { return None }
        let idle=self.connection.lock().ok()?.take_if(|connection|connection.child.lock().is_ok_and(|child|child.is_some()))?;
        drop(leases);
        idle.stop();
        None
    }
    /// The connection for a watcher in the background. It starts a server too, so an open chat outlives a crash, but at a
    /// growing pace: a missing or broken `opencode` was spawned again every 200 ms for as long as a chat was open. A person's
    /// own action goes through `current`, which never waits, and the watcher finds what it started at its next look.
    fn watched(&self, cwd: &std::path::Path) -> Option<Connection> {
        if let Some(live)=self.connection.lock().ok()?.as_ref().filter(|connection|connection.alive()) { return Some(live.clone()); }
        let due=self.starts.lock().ok()?.is_none_or(|(at,wait)|at.elapsed()>=wait);
        if due { self.current(cwd) } else { None }
    }
    fn note_start(&self) {
        if let Ok(mut starts)=self.starts.lock() {
            let wait=match *starts { Some((at,wait)) if at.elapsed()<RESTART_FORGET => (wait*2).min(RESTART_WAIT_MAX), _ => RESTART_WAIT };
            *starts=Some((std::time::Instant::now(),wait));
        }
    }
    fn has_chats(&self) -> bool { self.sessions.lock().is_ok_and(|sessions|!sessions.is_empty()) }
    fn attach(&self, connection: Connection) { if let Ok(mut slot)=self.connection.lock() { *slot=Some(connection); } }
    fn set_program(&self, program: String) { if let Ok(mut own)=self.program.lock() { *own=program; } }
    fn set_env(&self, env: awui_core::user_config::EnvMap) { if let Ok(mut own)=self.env.lock() { *own=env; } }
    fn set_launch_dir(&self, dir: impl Into<std::path::PathBuf>) { let dir=dir.into(); if let Ok(mut slot)=self.launch_dir.lock() { *slot=Some(dir); } }
    fn shutdown(&self) {
        if let Ok(slot)=self.connection.lock() && let Some(connection)=slot.as_ref() { connection.stop(); }
    }
    fn note_session(self: &Arc<Self>, session_id: &str, rules: Option<Vec<Value>>) {
        let tooled = rules.is_some();
        if let Ok(mut sessions)=self.sessions.lock() { sessions.insert(session_id.to_string(),rules); }
        // OpenCode's own task tool creates child sessions, and a client of the server can make one
        // too; a session with no rule allows every tool, so one awui did not scope could call a
        // chat's `awui-o-<id>_delegate_task` with that chat's token.
        if tooled && !self.watching.swap(true,std::sync::atomic::Ordering::SeqCst) { Self::watch_created(Arc::clone(self)); }
    }
    fn forget_session(&self, session_id: &str) { if let Ok(mut sessions)=self.sessions.lock() { sessions.remove(session_id); } }
    fn session_rules(&self, session_id: &str) -> Option<Option<Vec<Value>>> {
        self.sessions.lock().ok()?.get(session_id).cloned()
    }
    /// Scope a session no chat of ours opened. A child keeps its parent's rules (OpenCode copies
    /// them when it creates it), so a child of a chat gets that chat's pair — its own tools still
    /// run — and anything else gets the bare deny. A session a chat does own is left alone: its
    /// chat writes its own pair.
    fn scope_created(&self, conn: &Connection, session_id: &str, parent_id: Option<&str>) {
        if self.session_rules(session_id).is_some() { return }
        let Ok(record)=conn.call("GET",&format!("/api/session/{session_id}"),None) else { return };
        // The chat may have registered its session while this read was on its way: its rules win.
        if self.session_rules(session_id).is_some() { return }
        let current=record.get("data").and_then(|data|data.get("permissions")).and_then(Value::as_array).cloned().unwrap_or_default();
        // Already refusing awui's servers: a chat's pair or a copy of its parent's. Never narrowed
        // here — an allow in there is a chat's own tools.
        if crate::opencode_tools::denies_awui(&current) { return }
        let rules=parent_id.and_then(|parent|self.session_rules(parent)).flatten().unwrap_or_else(||vec![crate::opencode_tools::deny_rule()]);
        let wanted=crate::opencode_tools::scoped_rules(&current,&rules);
        if crate::opencode_tools::same_rules(&current,&wanted) { return }
        let _=conn.call("PATCH",&format!("/api/session/{session_id}"),Some(json!({"permissions":wanted})));
    }

    /// One observer for the whole server: the sessions OpenCode creates on its own are scoped here,
    /// once, so no chat races another chat wiring the same session.
    fn watch_created(server: Arc<Server>) {
        std::thread::spawn(move || loop {
            // With no chat open there is nobody to start a server for, only one to follow if it comes.
            if !server.has_chats() { std::thread::sleep(std::time::Duration::from_millis(200)); continue }
            let Some(conn)=server.watched(std::path::Path::new(".")) else { std::thread::sleep(std::time::Duration::from_millis(200)); continue };
            let request=http::Request::default().basic("opencode",&conn.password);
            let Ok(lines)=http::stream(&conn.base,"/api/event",&request) else { std::thread::sleep(std::time::Duration::from_millis(80)); continue };
            for line in lines {
                // A quiet stream, not an event.
                if line.is_empty() { if server.has_chats() { continue } else { break } }
                // The first line is the server saying it is attached.
                server.observing.set(true);
                let Ok(event)=serde_json::from_str::<Value>(&line) else { continue };
                if event.get("type").and_then(Value::as_str)!=Some("session.created") { continue }
                let Some(id)=event.get("data").and_then(|data|data.get("sessionID")).and_then(Value::as_str) else { continue };
                let parent=event.get("data").and_then(|data|data.get("parentID")).and_then(Value::as_str).map(str::to_string);
                server.scope_created(&conn,id,parent.as_deref());
            }
            server.observing.set(false);
        });
    }
    /// The live connection: an attached one, our own while its child runs, or a fresh start.
    fn current(&self, cwd: &std::path::Path) -> Option<Connection> {
        let mut slot = self.connection.lock().ok()?;
        if let Some(connection) = slot.as_ref() {
            let attached = connection.child.lock().ok().is_some_and(|child| child.is_none());
            if attached || connection.alive() { return Some(connection.clone()); }
            // Our own child exited (it took its MCP set and its run with it): start another.
            *slot = None;
        }
        if let Ok(url) = std::env::var("OPENCODE_URL") {
            let base = http::parse_base(&url).ok()?;
            let connection = Connection { child: Arc::new(Mutex::new(None)), base,
                password: std::env::var("OPENCODE_SERVER_PASSWORD").unwrap_or_default() };
            *slot = Some(connection.clone());
            return Some(connection);
        }
        // OpenCode reports its bound address on stdout. `--port 0` lets the OS choose it, so no
        // port is ever guessed or held across tests. The server serves every project; it starts in
        // the reference's home folder unless a caller names one.
        let password = format!("awui-{}",std::process::id());
        // The reference serves every project from the home folder, so the server belongs to none;
        // a test or caller may name another start.
        let start = self.launch_dir.lock().ok().and_then(|dir|dir.clone())
            .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))
            .unwrap_or_else(|| cwd.to_path_buf());
        let program = self.program.lock().map(|program|program.clone()).ok()?;
        let own = crate::launch::child_env(&self.env.lock().ok()?.0);
        let mut command = awui_core::process::command(&program, &own);
        command.args(["serve","--hostname","127.0.0.1","--port","0"])
            .current_dir(start).env_clear().envs(own);
        command.env("OPENCODE_SERVER_PASSWORD",&password)
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let failed = |why: Option<String>| if let Ok(mut held) = self.failure.lock() { *held = why; };
        failed(None);
        self.note_start();
        let child = Arc::new(awui_core::process::OwnedChild::spawn(command).inspect_err(|error| failed(Some(error.to_string()))).ok()?);
        // Read for as long as the server runs, which outlives every chat.
        let stderr = child.take_stderr().map(crate::stderr_tail::StderrTail::follow).unwrap_or_default();
        let mut stdout = child.take_stdout()?;
        let (reported, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let reader = std::io::BufReader::new(&mut stdout);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(url) = reported_url(&line) {
                    if reported.send(url).is_err() { return; }
                }
            }
        });
        let url = match receiver.recv_timeout(std::time::Duration::from_secs(20)).ok() {
            Some(url) => url,
            None => {
                child.terminate();
                failed(stderr.reason(crate::stderr_tail::GRACE));
                return None;
            }
        };
        let Some(base) = http::parse_base(&url).ok() else {
            child.terminate();
            return None;
        };
        let connection = Connection { child: Arc::new(Mutex::new(Some(child))), base, password };
        *slot = Some(connection.clone());
        Some(connection)
    }
}
impl Drop for Server {
    /// The last owner reaps the child, whether that is the adapter or a lingering chat.
    fn drop(&mut self) { self.shutdown(); }
}
/// The server says which OS-assigned port it got. Nothing else in stdout is
/// interpreted as a URL or reproduced in a log.
fn reported_url(line: &str) -> Option<String> {
    let at = line.find("http://127.0.0.1:")?;
    let found: String = line[at..].chars().take_while(|c|c.is_ascii_alphanumeric()||matches!(c,':'|'/'|'.'|'-'|'_')).collect();
    if found == "http://127.0.0.1:" { None } else { Some(found) }
}
/// How long an empty model list is asked again before it is taken for what it is (nobody signed in). OpenCode answers
/// each folder's first question with no models, and with the list a moment later (0.1-0.5 s measured on 2.4.2).
const EMPTY_CATALOG_GRACE: std::time::Duration = std::time::Duration::from_secs(4);
/// When an opened chat looks at the list again: a server just started can answer with every model it knows of first,
/// and leave only the signed-in providers' seconds later.
const CATALOG_SETTLED: std::time::Duration = std::time::Duration::from_secs(5);

fn has_models(catalog:&Value)->bool { catalog.get("models").and_then(Value::as_array).is_some_and(|models|!models.is_empty()) }
fn poll_catalog(connection:&Connection,cwd:&str,within:std::time::Duration)->Result<Value,String> {
    let began=std::time::Instant::now();
    loop {
        let answer=connection.catalog(cwd);
        if answer.as_ref().is_ok_and(|catalog|has_models(catalog)||began.elapsed()>EMPTY_CATALOG_GRACE) || began.elapsed()>=within { return answer; }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
}
fn wait_catalog(connection:&Connection, cwd:&str)->Option<Value> { poll_catalog(connection,cwd,std::time::Duration::from_secs(25)).ok() }

impl Adapter for OpenCodeAdapter {
    fn supports_idle_resume(&self) -> bool { true }
    fn shutdown_shared(&self) { self.server.shutdown(); }
    fn bind_state_dir(&self, dir: &std::path::Path) {
        self.listing.bind_file(dir.join("opencode").join(crate::listing_cache::listing_name(&self.program, &[], &self.env)));
    }
    fn bind_listing_changed(&self, hook: crate::listing_cache::ListingChanged) { self.listing.bind_changed(hook); }
    fn id(&self) -> &str { &self.id }
    fn display_name(&self) -> &str { &self.display_name }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            supports_steer:true, supports_follow_up:true, supports_thinking_level:true,
            supports_thinking_default:true, supports_compact:true, supports_extensions:false,
            supports_interactive_requests:true, supports_rename:true, supports_model_selection:true,
            supports_fork:true, supports_branches:false, supports_read_only_open:false, read_only_harness:false,
            supports_account_selection:false, supports_handoff:false, supports_rewind:true,
            supports_html_render:crate::opencode_tools::render_available(), supports_queue_edit:true, read_only_steering:false, supports_permission_mode:false,
            supports_agent_selection:true, supports_resume_command:false, jobs_survive_restart:false,
            supports_project_folders:true, web_only:false,
        }
    }
    fn discover(&self) -> HarnessStatus {
        let mut row = crate::version::probe(self.status(), &self.program, &[], crate::launch::child_env(&self.env.0), "The opencode CLI is not installed. Install OpenCode 2 and sign in to a provider with `opencode auth`.");
        if let Some(version) = row.version.clone().filter(|version| version.split('.').next().and_then(|major| major.parse::<u32>().ok()).is_some_and(|major| major < 2)) {
            row.available = false;
            row.reason = Some(format!("awui drives OpenCode 2's HTTP API; this is {version}. Update OpenCode."));
        }
        row
    }
    /// Cheap, and asks nothing: `discover` says whether the CLI is here and its version.
    fn status(&self) -> HarnessStatus {
        HarnessStatus {
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            base_id: None,
            available: true,
            version: None,
            version_detail: None,
            reason: None,
            warnings: Vec::new(),
            capabilities: self.capabilities(),
            overrides: serde_json::Map::new(),
            accent: "link".to_string(),
        }
    }

    fn default_model(&self, cwd: &std::path::Path) -> Option<Value> {
        let connection = self.connect(cwd)?;
        let catalog = wait_catalog(&connection, &cwd.to_string_lossy())?;
        catalog.get("defaultModel").cloned()
    }
    fn project_catalog(&self, cwd: &std::path::Path) -> Option<Value> {
        let connection = self.connect(cwd)?;
        let mut catalog = wait_catalog(&connection, &cwd.to_string_lossy())?;
        let fields = catalog.as_object_mut()?;
        fields.retain(|key, _| !key.starts_with('_'));
        Some(Value::Object(fields.clone()))
    }
    fn recent_sessions(&self, roots: &[std::path::PathBuf], limit: usize) -> Vec<SessionRow> {
        let Some(cwd) = roots.first() else { return Vec::new() };
        let at = std::time::Instant::now();
        let listed = self.fetch_rows(cwd);
        Self::recent_rows(self.listing.settle(at, listed), roots, limit)
    }
    fn sidebar_sessions(&self, roots: &[std::path::PathBuf], limit: usize) -> Vec<SessionRow> {
        let Some(cwd) = roots.first().cloned() else { return Vec::new() };
        // No runtime to put an ask behind the answer: the plain one.
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return self.recent_sessions(roots, limit) };
        let (rows, due) = self.listing.provisional();
        if due {
            let asker = self.clone();
            self.listing.refresh_behind(&handle, async move { tokio::task::spawn_blocking(move || asker.fetch_rows(&cwd)).await.ok().flatten() });
        }
        Self::recent_rows(rows, roots, limit)
    }
    fn history(&self, cwd: &std::path::Path, native_id: &str) -> Vec<Value> {
        let Some(connection) = self.connect(cwd) else { return Vec::new() };
        let Some(record) = connection.call("GET",&format!("/api/session/{native_id}"),None).ok().and_then(|response| response.get("data").cloned()) else { return Vec::new() };
        let Some(location) = record.get("location").and_then(|location|location.get("directory")).and_then(Value::as_str) else { return Vec::new() };
        let matches = awui_core::platform::real_path(location).ok().zip(awui_core::platform::real_path(cwd).ok()).is_some_and(|(session,project)|session==project);
        if !matches { return Vec::new(); }
        transcript(&connection,&read_messages(&connection,native_id))
    }
    fn stored_title(&self, cwd: &std::path::Path, native_id: &str) -> Option<String> {
        let record = self.connect(cwd)?.call("GET",&format!("/api/session/{native_id}"),None).ok()?;
        record["data"]["title"].as_str().filter(|title| !title.is_empty()).map(str::to_string)
    }
    /// Read the calls from the session's own messages in its matching project. Unpriced calls stay unpriced.
    fn native_usage(&self, cwd: &std::path::Path, native_id: &str) -> Vec<crate::types::UsageEntry> {
        let Some(connection) = self.connect(cwd) else { return Vec::new() };
        let Some(record) = connection.call("GET", &format!("/api/session/{native_id}"), None).ok().and_then(|response| response.get("data").cloned()) else { return Vec::new() };
        let Some(location) = record.get("location").and_then(|location| location.get("directory")).and_then(Value::as_str) else { return Vec::new() };
        if awui_core::platform::real_path(location).ok().zip(awui_core::platform::real_path(cwd).ok()).is_none_or(|(session, project)| session != project) { return Vec::new(); }
        messages::usage_of(&read_messages(&connection, native_id)).into_iter().map(|entry| crate::types::UsageEntry {
            at: entry.get("at").and_then(Value::as_i64).unwrap_or(0),
            model: entry.get("model").and_then(Value::as_str).map(str::to_string),
            input: entry.get("input").and_then(Value::as_i64).unwrap_or(0),
            cached_input: entry.get("cachedInput").and_then(Value::as_i64).unwrap_or(0),
            cache_write: entry.get("cacheWrite").and_then(Value::as_i64).unwrap_or(0),
            output: entry.get("output").and_then(Value::as_i64).unwrap_or(0),
            cost: entry.get("cost").and_then(Value::as_f64),
        }).collect()
    }

    /// A fork is OpenCode's own copy, before the prompt after `through_turns` (the whole session at
    /// zero). OpenCode keeps the child in its own store; the source is never rewritten.
    fn fork_session(&self, cwd: &std::path::Path, native_id: &str, through_turns: u32) -> Result<String, String> {
        let Some(connection) = self.connect(cwd) else { return Err("OpenCode's server is gone".to_string()) };
        let record = connection.call("GET",&format!("/api/session/{native_id}"),None).ok().and_then(|response| response.get("data").cloned()).ok_or_else(||"Session not found in this project's OpenCode sessions".to_string())?;
        let location = record.get("location").and_then(|location|location.get("directory")).and_then(Value::as_str).unwrap_or("");
        let matches = awui_core::platform::real_path(location).ok().zip(awui_core::platform::real_path(cwd).ok()).is_some_and(|(session,project)|session==project);
        if !matches { return Err("Session not found in this project's OpenCode sessions".to_string()) }
        // A failed read is an error, never "no such prompt", which would copy the whole session.
        let before = messages::prompt_ids(&all_messages(&connection,native_id)?).into_iter().nth(through_turns as usize);
        let body = before.map(|before|json!({"before":before})).unwrap_or_else(||json!({}));
        let forked = connection.call("POST",&format!("/api/session/{native_id}/fork"),Some(body)).map_err(|error|error)?;
        let id = forked.get("data").and_then(|data|data.get("id")).and_then(Value::as_str).filter(|id|!id.is_empty()).ok_or_else(||"OpenCode made no copy".to_string())?;
        Ok(id.to_string())
    }
    fn open(&self, resume: Option<&str>, cwd: &std::path::Path, options: crate::types::OpenChat) -> (Box<dyn LiveChat>,tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let (events,rx) = tokio::sync::mpsc::unbounded_channel();
        // Held before connecting: an idle server is never stopped between the two.
        let lease = self.server.acquire();
        let Some(conn) = self.connect(cwd) else {
            let why = self.server.failure.lock().ok().and_then(|why| why.clone()).map(|why| format!(" ({why})")).unwrap_or_default();
            let message = format!("OpenCode could not start{why}. Check the CLI and workspace, then reopen this chat.");
            let _ = events.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: message.clone() });
            let _ = events.send(HarnessEvent::Settled);
            return (Box::new(crate::types::DeadChat { message, events }),rx);
        };
        let directory = cwd.to_string_lossy().to_string();
        let catalog = retry_catalog(&conn,&directory,events.clone());
        let record = resume.and_then(|id| conn.call("GET",&format!("/api/session/{id}"),None).ok()?.get("data").cloned()).unwrap_or_else(|| fresh_record(&catalog));
        let prior = resume.map(|id| read_messages(&conn,id)).unwrap_or_default();
        // The last answer already in the stored transcript: a reconnect must not show it again.
        let answered = prior.iter().rev().find(|message| message.get("type").and_then(Value::as_str) == Some("assistant")).and_then(|message| message.get("id").and_then(Value::as_str)).unwrap_or("").to_string();
        let session_id = resume.unwrap_or("").to_string();
        let mut usage = crate::types::HarnessUsage { turns: messages::prompt_ids(&prior).len() as u64, ..Default::default() };
        take_usage(&mut usage, &record);
        let state = Arc::new(ChatState {
            server:Arc::clone(&self.server),cwd:directory.clone(),record:Mutex::new(record),catalog:Mutex::new(catalog),session:Mutex::new(session_id),
            creating:Mutex::new(false),ready:Notify::new(),events,tools:Mutex::new(Default::default()),delegations:Mutex::new(Default::default()),forms:Arc::new(Mutex::new(Default::default())),withdrawn:Mutex::new(HashSet::new()),raised:Arc::new(Mutex::new(HashSet::new())),
            todos:Mutex::new(messages::latest_todos(&prior)),inbox:Mutex::new(Vec::new()),
            tokens:Mutex::new(messages::context_tokens(&prior)),usage:Mutex::new(usage),
            streamed:Mutex::new(String::new()),starting_stream:Mutex::new(false),stream:Attached::default(),turn_open:std::sync::atomic::AtomicBool::new(false),answered:Mutex::new(answered),disposed:std::sync::atomic::AtomicBool::new(false),
            tool_env: options.tool_env.unwrap_or_default(),
            tool_servers: Mutex::new(None),
            lease: Mutex::new(Some(lease)),
        });
        if resume.is_some() {
            let id=state.session.lock().map(|id|id.clone()).unwrap_or_default();
            // Scoped before the event stream opens, so a resumed turn is never unobserved.
            register_tools(&state);
            wire_tools(&state,&id);
            let _ = state.events.send(HarnessEvent::Session { native_id:id });
        } else if crate::opencode_tools::open_code_tools(&state.tool_env).is_some() {
            // Register this chat's servers now (its session is made on the first prompt, and the
            // guard needs them on the shared server before that). A chat with no tools registers none.
            register_tools(&state);
        }
        start_events(state.clone());
        settle_catalog(&state);
        if resume.is_some() {
            // A request that waits from before this chat opened (another client, a restart of
            // the page): the session's pending cards are re-asked, and a card this connection
            // never raised is not stacked twice (`raised` decides).
            reopen_requests(&state);
        }
        // A deferred resume seeds the file's transcript and starts in `starting`. The open
        // itself already read the catalog, session and messages above, so this open is ready:
        // `Ready` moves the chat to `idle`, as every other adapter does for a deferred open.
        if options.deferred {
            let _ = state.events.send(HarnessEvent::Ready);
        }
        (Box::new(OpenCodeChat { shared:state }),rx)
    }
}

/// The session's pending permission requests and forms, asked again when a chat reopens.
/// Cards this connection already raised (`raised`) are not stacked twice, and a form whose
/// cards were answered or withdrawn elsewhere is not asked again (`withdrawn`).
fn reopen_requests(state:&Arc<ChatState>) {
    let Some(conn)=state.conn() else { return };
    let Some(session)=state.session.lock().ok().filter(|id|!id.is_empty()).map(|id|id.clone()) else { return };
    if let Ok(response)=conn.call("GET",&format!("/api/session/{session}/permission"),None)
        && let Some(pending)=response.get("data").and_then(Value::as_array).cloned() {
            for request in pending {
                let pid=request.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                if pid.is_empty() {continue}
                let raised=state.raised.lock().map(|mut raised|raised.insert(pid.clone())).unwrap_or(true);
                if !raised {continue}
                if state.withdrawn.lock().map(|withdrawn|withdrawn.contains(&pid)).unwrap_or(true) {continue}
                let _=state.events.send(HarnessEvent::Request(updates::permission(&request,chrono_now())));
            }
        }
    if let Ok(response)=conn.call("GET",&format!("/api/session/{session}/form"),None)
        && let Some(pending)=response.get("data").and_then(Value::as_array).cloned() {
            for form in pending {
                let fid=form.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                if fid.is_empty() {continue}
                if state.withdrawn.lock().map(|withdrawn|withdrawn.contains(&fid)).unwrap_or(true) {continue}
                if let Ok(mut forms)=state.forms.lock() {forms.insert(fid.clone(),form.clone());}
                for (request,_) in updates::form_questions(&form,chrono_now()) {
                    let raised=state.raised.lock().map(|mut raised|raised.insert(request.id.clone())).unwrap_or(true);
                    if !raised {continue}
                    let _=state.events.send(HarnessEvent::Request(request));
                }
            }
        }
}

// This is never constructed with state; it only keeps the broken-server opening notice honest.

impl ChatState {
    /// The shared server as it stands now. Resolved per call, so a chat outlives a restart of the
    /// one child: its sessions come back from the harness's own store on the new server.
    fn conn(&self) -> Option<Connection> { self.server.current(std::path::Path::new(&self.cwd)) }
}

impl OpenCodeChat {
    pub fn remove_tools(&self) {
        let owned=self.shared.tool_servers.lock().unwrap().take().unwrap_or_default();
        let Some(conn)=self.shared.conn() else { return };
        for server in owned {
            if server.config["type"]!="local" {continue;}
            let route=format!("/api/experimental/mcp/{}?{}",server.name,location_query(&self.shared.cwd));
            let _=conn.call("DELETE",&route,None);
        }
    }
    fn config(&self) -> Value {
        let shared = &self.shared;
        let catalog = shared.catalog.lock().map(|catalog|catalog.clone()).unwrap_or_else(|_|json!({"models":[],"agents":[]}));
        let record = shared.record.lock().map(|record|record.clone()).unwrap_or(Value::Null);
        chat_config(catalog, &record)
    }
    fn publish_config(&self) {
        let config = self.config();
        let _ = self.shared.events.send(HarnessEvent::Config { config });
    }
    fn wait_identity(&self) -> String { self.shared.session.lock().map(|id|id.clone()).unwrap_or_default() }
    /// A prompt into OpenCode's inbox; "/name args" runs a command OpenCode knows. False when an attachment cannot go.
    fn send(&self, text: String, images: &[Value], delivery: Option<&str>) -> bool {
        let files = match crate::types::inline_images(images) {
            Ok(images) => images.into_iter().enumerate().map(|(at, image)| json!({
                "uri": format!("data:{};base64,{}", image.mime_type, image.data),
                "name": format!("image-{}.{}", at + 1, image.mime_type.rsplit('/').next().unwrap_or("png")),
            })).collect::<Vec<_>>(),
            Err(message) => {
                if delivery.is_none() { let _ = self.shared.events.send(HarnessEvent::Rejected { message: message.clone() }); }
                let _ = self.shared.events.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:message });
                if delivery.is_none() { let _ = self.shared.events.send(HarnessEvent::Settled); }
                return false;
            }
        };
        let shared = Arc::clone(&self.shared);
        let delivery = delivery.map(str::to_string);
        tokio::spawn(async move {
            let id = ensure_session(Arc::clone(&shared)).await;
            if id.is_none() { let _ = shared.events.send(HarnessEvent::Settled); return; }
            let id = id.unwrap_or_default();
            // Before the turn, so the tools are in the session's set even after a server restart.
            register_tools(&shared);
            wire_tools(&shared,&id);
            let Some(conn) = shared.conn() else { let _ = shared.events.send(HarnessEvent::Settled); return; };
            // A prompt must not start before the event stream is attached: a quick turn could
            // finish with nobody listening and never send its end, leaving the chat running. Nor before
            // the server's observer is: a subagent the turn starts would go unscoped.
            let attached = async { shared.stream.wait().await; shared.server.observing.wait().await; };
            if tokio::time::timeout(std::time::Duration::from_secs(5), attached).await.is_err() {
                let _ = shared.events.send(HarnessEvent::Notice { level:NoticeLevel::Error, text:"OpenCode's event stream did not open; the prompt was not sent".to_string() });
                let _ = shared.events.send(HarnessEvent::Settled);
                return;
            }
            let cwd = shared.cwd.clone();
            shared.turn_open.store(true, std::sync::atomic::Ordering::SeqCst);
            let answer = tokio::task::spawn_blocking(move || {
                let slash = text.strip_prefix('/').map(|rest| rest.split_once(char::is_whitespace).unwrap_or((rest, "")))
                    .filter(|(name, _)| !name.is_empty() && command_list(&conn, &cwd).iter().any(|command| command["name"] == **name));
                let (route, mut body) = match slash {
                    Some((name, rest)) => ("command", json!({"name":name,"text":rest.trim_start()})),
                    None => ("prompt", json!({"text":text})),
                };
                if !files.is_empty() { body["files"] = Value::Array(files); }
                if let Some(delivery) = delivery { body["delivery"] = json!(delivery); }
                conn.call("POST",&format!("/api/session/{id}/{route}"),Some(body))
            }).await;
            if let Err(error) = answer.unwrap_or_else(|join|Err(join.to_string())) {
                shared.turn_open.store(false, std::sync::atomic::Ordering::SeqCst);
                let _ = shared.events.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:error });
                let _ = shared.events.send(HarnessEvent::Settled);
            }
        });
        true
    }
    fn set_agent(&self, role: &str) -> bool {
        let allowed = self.shared.catalog.lock().ok().and_then(|catalog|catalog.get("agents").and_then(Value::as_array).cloned())
            .map(|agents|agents.iter().any(|agent|agent.get("id").and_then(Value::as_str)==Some(role))).unwrap_or(false);
        if !allowed { return false; }
        let id = self.wait_identity();
        // A choice before the first prompt is applied by ensure_session's single
        // create request. Do not manufacture a native session by changing a chip.
        if !id.is_empty() {
            let Some(conn)=self.shared.conn() else { return false };
            let response = conn.call("POST",&format!("/api/session/{id}/agent"),Some(json!({"agent":role})));
            if response.is_err() { return false; }
        }
        if let Ok(mut record) = self.shared.record.lock() { record["agent"] = json!(role); }
        return true;
    }
    fn set_model(&self, patch: &Value) -> bool {
        if patch.get("model").is_none() && patch.get("thinkingLevel").is_none() { return self.current_model_is_valid(patch); }
        // Handle an ordinary model/effort request only when the model string is valid.
        if let Some(reference) = model_patch(self,patch) {
            let id = self.wait_identity();
            if !id.is_empty() {
                let Some(conn)=self.shared.conn() else { return false };
                if conn.call("POST",&format!("/api/session/{id}/model"),Some(json!({"model":reference}))).is_err() { return false; }
            }
            if let Ok(mut record) = self.shared.record.lock() { record["model"] = reference; }
            return true;
        }
        false
    }
    fn current_model_is_valid(&self,_patch:&Value)->bool { true }
}

/// The commands OpenCode offers in this folder, as the slash menu lists them.
fn command_list(conn: &Connection, cwd: &str) -> Vec<Value> {
    conn.call("GET",&format!("/api/command?{}",location_query(cwd)),None).ok()
        .and_then(|response|response.get("data").and_then(Value::as_array).cloned()).unwrap_or_default().into_iter()
        .filter_map(|command| {
            let name = command.get("name").and_then(Value::as_str).filter(|name|!name.is_empty())?;
            let mut row = json!({"name":name});
            if let Some(text) = command.get("description").and_then(Value::as_str).filter(|text|!text.is_empty()) { row["description"] = json!(text); }
            row["source"] = json!("command");
            Some(row)
        }).collect()
}

impl LiveChat for OpenCodeChat {
    fn can_park(&self, cwd: &std::path::Path) -> bool {
        let id = self.shared.session.lock().map(|id| id.clone()).unwrap_or_default();
        if id.is_empty() || self.shared.disposed.load(std::sync::atomic::Ordering::SeqCst) { return false; }
        if self.shared.turn_open.load(std::sync::atomic::Ordering::SeqCst) || !self.shared.inbox.lock().unwrap().is_empty() || !self.shared.forms.lock().unwrap().is_empty() { return false; }
        let Some(conn) = self.shared.conn() else { return false };
        // No answer is not "nothing is running": an unanswered check refuses the release.
        let Ok(active) = conn.call("GET", "/api/session/active", None) else { return false };
        if active.get("data").and_then(|data| data.get(&id)).is_some() { return false; }
        let Ok(info) = conn.call("GET", &format!("/api/session/{id}"), None) else { return false };
        let directory = info["data"]["location"]["directory"].as_str().unwrap_or("");
        awui_core::platform::real_path(directory).ok().zip(awui_core::platform::real_path(cwd).ok()).is_some_and(|(session, project)| session == project)
    }
    fn native_id(&self) -> String { self.wait_identity() }
    fn start_session(&self) {
        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move { ensure_session(shared).await });
    }
    fn subagent_transcript(&self, parent: &str, child: &str) -> Option<Vec<Value>> {
        if !child.starts_with("ses_") || !child.chars().skip(4).all(|ch| ch.is_ascii_alphanumeric()) { return None; }
        let conn = self.shared.conn()?;
        let info = conn.call("GET", &format!("/api/session/{child}"), None).ok()?;
        if info.get("data").and_then(|s| s.get("parentID")).and_then(Value::as_str) != Some(parent) { return None; }
        Some(messages::transcript_of(&read_messages(&conn, child)))
    }
    fn prompt_images(&self, _images: &[crate::types::InlineImage]) -> Result<(), String> { Ok(()) }
    fn prompt(&self, text:String,_source:Option<&'static str>) { self.send(text,&[],None); }
    fn steer(&self,text:String)->bool { self.send(text,&[],Some("steer")) }
    fn follow_up(&self,text:String)->bool { self.send(text,&[],Some("queue")) }
    fn prompt_with_images(&self, text:String,_source:Option<&'static str>,images:Vec<Value>) { self.send(text,&images,None); }
    fn steer_with_images(&self,text:String,images:Vec<Value>)->bool { self.send(text,&images,Some("steer")) }
    fn follow_up_with_images(&self,text:String,images:Vec<Value>)->bool { self.send(text,&images,Some("queue")) }
    fn compact(&self,_instructions:Option<&str>)->bool {
        let id=self.wait_identity();if id.is_empty(){return false}
        let Some(conn)=self.shared.conn() else { return false };
        // OpenCode only accepts the request here; its own events say when the compaction ends, so they must be heard.
        if crate::jsonrpc::block_on(tokio::time::timeout(std::time::Duration::from_secs(10),self.shared.stream.wait())).is_err() { return false }
        conn.call("POST",&format!("/api/session/{id}/compact"),Some(json!({}))).is_ok()
    }
    fn stop(&self) {
        let id = self.wait_identity();
        if id.is_empty() { return; }
        let Some(connection) = self.shared.conn() else { return };
        let shared = Arc::clone(&self.shared);
        let _ = tokio::task::spawn_blocking(move || {
            // OpenCode's interrupt ends the session's own run and leaves its background agents working. An agent's end is
            // a message to the session, which wakes it: they are ended before the session is, so it takes that message
            // with it.
            let working = || shared.delegations.lock().map(|delegations| delegations.working()).unwrap_or_default();
            let stop_children = || {
                for child in working() { let _=connection.call("POST",&format!("/api/session/{child}/interrupt"),Some(json!({}))); }
                let by = std::time::Instant::now() + CHILD_STOP;
                while !working().is_empty() && std::time::Instant::now() < by { std::thread::sleep(std::time::Duration::from_millis(20)); }
            };
            stop_children();
            let _=connection.call("POST",&format!("/api/session/{id}/interrupt"),Some(json!({})));
            stop_children(); // one the run started meanwhile
        });
    }
    /// Take back every queued prompt and queue these instead.
    fn replace_queue(&self, steering: &[String], follow_up: &[String]) -> bool {
        let Some(conn)=self.shared.conn() else { return false };
        let id=self.wait_identity();
        let queued=self.shared.inbox.lock().map(|inbox|inbox.iter().map(|(id, ..)| id.clone()).collect::<Vec<_>>()).unwrap_or_default();
        for inbox_id in queued {
            let _=conn.call("DELETE",&format!("/api/session/{id}/inbox/{inbox_id}"),None);
            if let Ok(mut inbox)=self.shared.inbox.lock() { inbox.retain(|(id, ..)| id != &inbox_id); }
        }
        for text in steering { self.send(text.clone(),&[],Some("steer")); }
        for text in follow_up { self.send(text.clone(),&[],Some("queue")); }
        true
    }
    fn rename(&self, name: &str) -> bool {
        let id = self.wait_identity();
        if id.is_empty() { return false; }
        let Some(conn)=self.shared.conn() else { return false };
        conn.call("PATCH",&format!("/api/session/{id}"),Some(json!({"title":name}))).is_ok()
    }
    /// Revert the session to before prompt `turn` (the conversation only), then run `text` in its place.
    fn rewind(&self, turn: u64, text: String, images: Vec<Value>) -> bool {
        let id = self.wait_identity();
        if id.is_empty() { return false; }
        let Some(conn)=self.shared.conn() else { return false };
        let target = messages::prompt_ids(&read_messages(&conn,&id)).into_iter().nth(turn.saturating_sub(1) as usize);
        let Some(target)=target else { return false };
        if conn.call("POST",&format!("/api/session/{id}/revert/stage"),Some(json!({"messageID":target,"files":false}))).is_err() { return false }
        let _=conn.call("POST",&format!("/api/session/{id}/revert/commit"),Some(json!({})));
        // The prompt sent below counts itself when it is delivered.
        if let Ok(mut usage)=self.shared.usage.lock() {usage.turns=turn.saturating_sub(1);}
        self.send(text,&images,None)
    }
    fn dispose(&self) {
        let _ = self.stop();
        self.remove_tools();
        if let Ok(mut lease) = self.shared.lease.lock() { lease.take(); }
        self.shared.disposed.store(true,std::sync::atomic::Ordering::Relaxed);
        // The rules stay on the session (an "always" answer does too); only our note of it goes.
        let id = self.wait_identity();
        if !id.is_empty() { self.shared.server.forget_session(&id); }
    }
    fn models(&self)->Option<Value> { self.shared.catalog.lock().ok().and_then(|catalog|catalog.get("models").cloned()) }
    fn refresh_models(&self)->bool {
        let Some(catalog)=self.shared.conn().and_then(|conn|conn.catalog(&self.shared.cwd).ok()).filter(has_models) else { return false };
        if let Ok(mut known)=self.shared.catalog.lock() { *known=catalog; }
        true
    }
    fn raw_tool_names(&self) -> bool { true }
    fn config(&self)->Option<Value> { Some(OpenCodeChat::config(self)) }
    fn set_config(&self,_dirty:&Value)->bool {
        if let Some(role)=_dirty.get("agent").and_then(Value::as_str) { if !self.set_agent(role) { return false; } }
        let changed = self.set_model(_dirty);
        if changed { self.publish_config(); }
        changed
    }
    fn todos(&self)->Vec<TodoItem> { self.shared.todos.lock().map(|todos|todos.clone()).unwrap_or_default() }
    fn commands(&self)->Vec<Value> {
        let Some(conn)=self.shared.conn() else { return Vec::new() };
        command_list(&conn,&self.shared.cwd)
    }
    fn respond(&self,request:&str,answer:Value) {
        // A withdrawn request's card was closed by the harness's own reply event (another
        // client answered): its answer is not sent twice to the harness.
        if self.shared.withdrawn.lock().map(|withdrawn|withdrawn.contains(request)).unwrap_or(true) { return }
        let Some(connection) = self.shared.conn() else { return };
        let sid = self.wait_identity();
        let forms = Arc::clone(&self.shared.forms);
        let raised = Arc::clone(&self.shared.raised);
        let request_id = request.to_string();
        tokio::task::spawn_blocking(move || {
            let Some((id,field_key)) = request_id.rsplit_once(':').and_then(|(id,key)|(!id.is_empty()&&!key.is_empty()).then_some((id,key))) else {
                let decision = updates::permission_reply(&answer);
                let message = (decision=="reject").then(||"Denied in awui");
                let _=connection.call("POST",&format!("/api/session/{sid}/permission/{request_id}/reply"),Some(json!({"decision":decision,"message":message})));
                return;
            };
            let Some(form)=forms.lock().ok().and_then(|forms|forms.get(id).cloned()) else { return };
            let fields=updates::fields(&form);
            let Some(field)=fields.iter().find(|field|field.get("key").and_then(Value::as_str)==Some(field_key)) else { return };
            let value = if answer.get("kind").and_then(Value::as_str)==Some("cancel") {
                let _=connection.call("DELETE",&format!("/api/session/{sid}/form/{id}"),None);
                if let Ok(mut forms)=forms.lock() {forms.remove(id);}
                return;
            } else if let Some(value)=updates::form_value(field,&answer) { value } else { return };
            // This chat's card is answered here: the raised entry goes before the reply
            if let Ok(mut raised)=raised.lock() {raised.remove(&request_id);}
            // goes on the wire, so the harness's own ack for this answer finds no card of
            // this connection to close and never overwrites the recorded outcome.
            // Sequentially collected answers: the form stores the fields answered so far, the
            // replay's typed answers stand beside them, and a complete set goes as one reply.
            let mut values=serde_json::Map::new();
            values.insert(field_key.to_string(),value);
            if let Ok(mut forms)=forms.lock()
                && let Some(stored)=forms.get_mut(id) {
                if let Some(previous)=stored.get("answers").and_then(Value::as_object).cloned() {
                    for (key,value) in previous { values.entry(key).or_insert(value); }
                }
                stored["answers"]=json!(values.clone());
            }
            let complete = fields.iter().all(|field| values.contains_key(field.get("key").and_then(Value::as_str).unwrap_or("")));
            let values=complete.then_some(values);
            if let Some(values)=values && connection.call("POST",&format!("/api/session/{sid}/form/{id}/reply"),Some(json!({"answer":values}))).is_ok()
                && let Ok(mut forms)=forms.lock() {
                    forms.remove(id);
                    // The form is answered here: its re-announce (a replayed `created`) may
                    // ask again, and its raised cards are gone.
                    if let Ok(mut raised)=raised.lock() {raised.retain(|key|!key.starts_with(&format!("{id}:")));}
                }
        });
    }
    fn context(&self)->Option<Value> {
        let current = self.shared.record.lock().ok().and_then(|record|record.get("model").cloned());
        let window = self.shared.catalog.lock().ok().and_then(|catalog| {
            let key = current.as_ref().and_then(messages::model_key)?;
            catalog.get("_rawModels").and_then(Value::as_array).into_iter().flatten().find(|model|messages::model_key(model).as_deref()==Some(key.as_str()))?
                .get("limit")?.get("context")?.as_u64()
        }).unwrap_or(0);
        let tokens = self.shared.tokens.lock().ok().map(|tokens| *tokens).unwrap_or(0);
        if window==0 { Some(Value::Null) } else if tokens==0 { Some(json!({"tokens":null,"window":window,"percent":null})) } else { Some(json!({"tokens":tokens,"window":window,"percent":tokens as f64/window as f64*100.0})) }
    }
    fn usage(&self)->Option<Value> { self.shared.usage.lock().ok().map(|usage|usage.to_json()) }
}

/// OpenCode's own totals (`tokens` and `cost`, on a session's record and its usage events alike). A
/// model with no price costs nothing there, which is not a price.
fn take_usage(usage: &mut crate::types::HarnessUsage, said: &Value) {
    let tokens = said.get("tokens").unwrap_or(&Value::Null);
    let count = |value: Option<&Value>| value.and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u64;
    let cache = |key: &str| count(tokens.get("cache").and_then(|cache| cache.get(key)));
    usage.input = count(tokens.get("input"));
    usage.output = count(tokens.get("output")) + count(tokens.get("reasoning"));
    usage.cached_input = cache("read");
    usage.cache_write = cache("write");
    usage.cost = said.get("cost").and_then(Value::as_f64).filter(|cost| *cost > 0.0);
}

/// Keep the actual step's role and model distinct; no catalog order controls a role.
fn publish_config_from(shared: Arc<ChatState>) {
    let catalog = shared.catalog.lock().map(|catalog|catalog.clone()).unwrap_or(Value::Null);
    let record = shared.record.lock().map(|record|record.clone()).unwrap_or(Value::Null);
    let raw_models = catalog.get("_rawModels").cloned().unwrap_or_else(||json!([]));
    let raw_agents = catalog.get("_rawAgents").cloned().unwrap_or_else(||json!([]));
    let config = messages::config_of(&record,&raw_models,&raw_agents,&Value::Null);
    let _ = shared.events.send(HarnessEvent::Config { config });
}
/// A new chat's record before OpenCode has one: the catalogue's default model as OpenCode accepts it.
/// A model with no level carries no `variant` (OpenCode 2 refuses a null there with a 400, so every first prompt failed).
fn fresh_record(catalog:&Value)->Value {
    let fallback = catalog.get("defaultModel").unwrap_or(&Value::Null);
    let level = fallback.get("thinkingLevel").and_then(Value::as_str);
    let model = fallback.get("model").and_then(Value::as_str).and_then(|key|messages::reference_of(key,level)).unwrap_or(Value::Null);
    json!({"agent":Value::Null,"model":model})
}

fn retry_catalog(connection:&Connection,cwd:&str,events:UnboundedSender<HarnessEvent>)->Value {
    match poll_catalog(connection,cwd,std::time::Duration::from_secs(20)) {
        Ok(catalog) => catalog,
        Err(error) => {
            let _=events.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:format!("OpenCode's server did not become ready: {error}") });
            json!({"models":[],"agents":[],"thinkingLevels":[],"defaultModel":null})
        }
    }
}

/// Read the list once more after the open, and tell the chat only when it changed.
fn settle_catalog(state:&Arc<ChatState>) {
    let state=Arc::downgrade(state);
    std::thread::spawn(move || {
        std::thread::sleep(CATALOG_SETTLED);
        let Some(state)=state.upgrade() else { return };
        let Some(catalog)=state.conn().and_then(|conn|conn.catalog(&state.cwd).ok()).filter(has_models) else { return };
        {
            let Ok(mut known)=state.catalog.lock() else { return };
            if *known==catalog { return; }
            *known=catalog;
        }
        publish_config_from(Arc::clone(&state));
        // The windows came with the list: a figure read before it had none to stand over.
        let _=state.events.send(HarnessEvent::ContextChanged);
    });
}

/// When a session was last talked in. OpenCode moves `updated` for any change, awui's own tool rules on open
/// among them, so a chat only opened would jump to Today: its last run's times say it instead. A session from
/// before OpenCode kept those has neither, and once awui has scoped it only its last message can tell.
fn session_date(session:&Value,last_message:impl FnOnce()->Option<i64>)->Option<i64> {
    let time=|key:&str|session.get("time").and_then(|time|time.get(key)).and_then(Value::as_i64).filter(|at|*at>0);
    if let Some(ran)=time("idle").max(time("busy")) { return Some(ran) }
    let scoped=session.get("permissions").and_then(Value::as_array).is_some_and(|rules|crate::opencode_tools::denies_awui(rules));
    scoped.then(last_message).flatten().or_else(||time("updated")).or_else(||time("created"))
}
fn last_message_at(connection:&Connection,native_id:&str)->Option<i64> {
    let response=connection.call("GET",&format!("/api/session/{native_id}/message?order=desc&limit=1"),None).ok()?;
    response.get("data")?.get(0)?.get("time")?.get("created")?.as_i64()
}

fn read_messages(connection:&Connection,native_id:&str)->Vec<Value> {
    all_messages(connection,native_id).unwrap_or_else(|error|{
        eprintln!("awui: could not read OpenCode session {native_id}: {error}");
        Vec::new()
    })
}

/// OpenCode answers a session's messages a page at a time, oldest first: the first page alone leaves out a long chat's newest turns.
const PAGE: usize = 200;
const MAX_MESSAGES: usize = 5000;
fn all_messages(connection:&Connection,native_id:&str)->Result<Vec<Value>,String> {
    let mut out: Vec<Value> = Vec::new();
    let mut cursor = String::new();
    while out.len() < MAX_MESSAGES {
        let mut page = connection.call("GET",&format!("/api/session/{native_id}/message?order=asc&limit={PAGE}{cursor}"),None)?;
        let Value::Array(data) = page["data"].take() else { break };
        let full = data.len() >= PAGE;
        out.extend(data);
        let Some(next) = page["cursor"]["next"].as_str().filter(|next| full && !next.is_empty()) else { break };
        cursor = format!("&cursor={}",percent(next));
    }
    Ok(out)
}

/// A session's rows, each subagent run filled in from its child session (model, tokens, cost, time), which the call's own
/// result does not keep. At most 50 children are asked about, all at once.
fn transcript(connection:&Connection,messages:&[Value])->Vec<Value> {
    let mut rows = messages::pi_messages(messages);
    let runs: Vec<&mut Value> = rows.iter_mut().filter_map(|row| row.get_mut("details")?.get_mut("results")?.as_array_mut()).flatten().take(50).collect();
    std::thread::scope(|scope| for run in runs {
        scope.spawn(move || {
            let Some(info) = run["id"].as_str().and_then(|id| connection.call("GET",&format!("/api/session/{id}"),None).ok()).map(|mut answer| answer["data"].take()) else { return };
            if run.get("model").is_none_or(Value::is_null) && let Some(model) = messages::model_key(&info["model"]) { run["model"] = json!(model); }
            let tokens = crate::opencode_children::spent(&info["tokens"]);
            if tokens > 0 { run["tokens"] = json!(tokens); }
            if let Some(cost) = info["cost"].as_f64().filter(|cost| *cost > 0.0) { run["cost"] = json!(cost); }
            let time = |key: &str| info["time"][key].as_f64().filter(|at| *at > 0.0);
            if let (Some(from),Some(to)) = (time("created"),time("idle").or_else(||time("updated"))) { run["durationMs"] = json!((to - from) as i64); }
        });
    });
    crate::history::messages_items(&rows,&[])
}

/// Scope one session to this chat's tool servers: its own pair allowed, every other awui server
/// denied. OpenCode copies a parent's rules to a child, but nothing scopes a session another client
/// created, and a session with no rule allows every tool — another chat's bridge would run with that
/// chat's token. Called on open, before each turn, and for a session this chat resumes.
fn wire_tools(shared: &Arc<ChatState>, session_id: &str) {
    if session_id.is_empty() { return }
    let rules = crate::opencode_tools::open_code_tools(&shared.tool_env).map(|(_,rules)|rules)
        .unwrap_or_else(||vec![crate::opencode_tools::deny_rule()]);
    // Recorded before the rules go on the wire, so the server's guard on created sessions never
    // narrows the rules this chat is about to write.
    shared.server.note_session(session_id,Some(rules.clone()));
    scope_session(shared,session_id,&rules);
}

/// Register this chat's servers on the shared server. Re-adding an unchanged config keeps its
/// connection, and a restart has cleared the runtime set, so this is written again on every turn
/// rather than tracked as done. A chat given no tools registers none, so a bridge never runs alone.
fn register_tools(shared: &Arc<ChatState>) {
    let Some((servers,_)) = crate::opencode_tools::open_code_tools(&shared.tool_env) else { return };
    let Some(conn)=shared.conn() else { return };
    let mut owned=shared.tool_servers.lock().unwrap_or_else(|error|error.into_inner());
    owned.get_or_insert_with(Vec::new).clear();
    for (name,config) in servers {
        let route=format!("/api/experimental/mcp/{}?{}",name,location_query(&shared.cwd));
        match conn.call("PUT",&route,Some(json!({"type":"local","config":config.clone()}))) {
            Ok(_) => owned.get_or_insert_with(Vec::new).push(OwnedToolServer{name,config}),
            Err(error) => eprintln!("awui's tools could not be registered on OpenCode; the chat will continue without them ({error})"),
        }
    }
}

/// Write these rules onto the session in front of anything awui did not write. The rule check is
/// last-match-wins, so a broad allow an "always" answer appended must stay before the deny.
fn scope_session(shared: &Arc<ChatState>, session_id: &str, rules: &[Value]) {
    let Some(conn)=shared.conn() else { return };
    let stored = conn.call("GET",&format!("/api/session/{session_id}"),None).ok()
        .and_then(|record|record.get("data").and_then(|data|data.get("permissions")).and_then(Value::as_array).cloned())
        .unwrap_or_default();
    let wanted = crate::opencode_tools::scoped_rules(&stored,rules);
    if crate::opencode_tools::same_rules(&stored,&wanted) { return }
    let _=conn.call("PATCH",&format!("/api/session/{session_id}"),Some(json!({"permissions":wanted})));
}

async fn ensure_session(shared:Arc<ChatState>)->Option<String> {
    loop {
        let waiting = shared.ready.notified();
        tokio::pin!(waiting);
        waiting.as_mut().enable();
        let id = shared.session.lock().map(|id|id.clone()).unwrap_or_default();
        if !id.is_empty() { return Some(id); }
        let busy = shared.creating.lock().map(|creating|*creating).unwrap_or(true);
        if busy { waiting.await; continue; }
        if let Ok(mut creating)=shared.creating.lock() {
            *creating=true;
            break;
        }
        return None;
    }
    let mut body=json!({"location":{"directory":shared.cwd}});
    if let Ok(record)=shared.record.lock() {
        if let Some(model)=record.get("model").filter(|model|!model.is_null()) { body["model"]=model.clone(); }
        if let Some(agent)=record.get("agent").and_then(Value::as_str).filter(|agent|!agent.is_empty()) { body["agent"]=json!(agent); }
    }
    let Some(conn)=shared.conn() else {
        if let Ok(mut creating)=shared.creating.lock() {*creating=false;}
        shared.ready.notify_waiters();
        let _=shared.events.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:"OpenCode's server is gone".to_string() });
        return None
    };
    let result=tokio::task::spawn_blocking(move || conn.call("POST","/api/session",Some(body))).await;
    match result {
        Ok(Ok(response))=>{
            let record=response.get("data").cloned().unwrap_or(Value::Null);
            let id=record.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if !id.is_empty() {
                if let Ok(mut session)=shared.session.lock() { *session=id.clone(); }
                if let Ok(mut state)=shared.record.lock() { *state=record; }
                let _=shared.events.send(HarnessEvent::Session { native_id:id.clone() });
            } else { let _=shared.events.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:"OpenCode started no session".to_string() }); }
        }
        Ok(Err(error))=>{let _=shared.events.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:error });},
        Err(error)=>{let _=shared.events.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:error.to_string() });},
    }
    if let Ok(mut creating)=shared.creating.lock() {*creating=false;}
    shared.ready.notify_waiters();
    let identifier=shared.session.lock().map(|id|id.clone()).unwrap_or_default();
    (!identifier.is_empty()).then_some(identifier)
}

/// The stream just (re)opened. A turn that ended while nothing was listening sends no end event:
/// ask the server whether this session is still running, and close the turn from its stored reply.
fn reconcile_turn(shared: &Arc<ChatState>, conn: &Connection) {
    if !shared.turn_open.load(std::sync::atomic::Ordering::SeqCst) { return }
    let session = shared.session.lock().map(|id| id.clone()).unwrap_or_default();
    if session.is_empty() { return }
    let active = conn.call("GET", "/api/session/active", None).ok()
        .is_some_and(|response| response.get("data").and_then(|running| running.get(&session)).is_some());
    if active { return }
    if !shared.turn_open.swap(false, std::sync::atomic::Ordering::SeqCst) { return }
    let Some(message) = read_messages(conn, &session).into_iter().rev().find(|message| message.get("type").and_then(Value::as_str) == Some("assistant")) else {
        let _ = shared.events.send(HarnessEvent::Settled);
        return;
    };
    let id = message.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let seen = shared.answered.lock().map(|answered| *answered == id).unwrap_or(false);
    if !seen {
        let text = message.get("content").and_then(Value::as_array).into_iter().flatten()
            .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>().join("");
        if !text.is_empty() {
            let model = message.get("model").and_then(crate::opencode_messages::model_key);
            let _ = shared.events.send(HarnessEvent::AssistantStart { model });
            let _ = shared.events.send(HarnessEvent::AssistantEnd { text, thinking: String::new(), error: None, usage: None });
        }
    }
    let _ = shared.events.send(HarnessEvent::Settled);
}

/// Start the stream before the first prompt. Event ownership is by native session, so a child
/// delegate can't publish its answer on the parent's conversation. The stream follows a restarted
/// server: its events are the live ones, and the session it carried is still the chat's own.
fn start_events(shared:Arc<ChatState>) {
    if let Ok(mut starting)=shared.starting_stream.lock() {
        if *starting {return;}
        *starting=true;
    }
    std::thread::spawn(move || {
        let mut seen: Option<(String,u16)> = None;
        // Messages OpenCode queued for the agent itself, by inbox id: a background job's end, or None for its other notes.
        let mut own_notes = std::collections::HashMap::<String, Option<crate::jobs::BackgroundJob>>::new();
        loop {
            if shared.disposed.load(std::sync::atomic::Ordering::Relaxed) { return }
            let Some(conn)=shared.server.watched(std::path::Path::new(&shared.cwd)) else {std::thread::sleep(std::time::Duration::from_millis(80));continue;};
            // Only re-open when the server endpoint actually changed; a dropped stream on a live
            // server is retried against the same one.
            let endpoint=(conn.base.host.clone(),conn.base.port);
            if seen.as_ref()==Some(&endpoint) { std::thread::sleep(std::time::Duration::from_millis(200)); }
            seen=Some(endpoint);
            let request=http::Request::default().basic("opencode",&conn.password);
            // Wait past the first event line before a prompt can start: a server answers the
            // stream when it is attached, so a quick turn's end is never emitted before that.
            let Ok(lines)=http::stream(&conn.base,"/api/event",&request) else {std::thread::sleep(std::time::Duration::from_millis(80));continue;};
            let mut opened = false;
            for line in lines {
                // A quiet stream, not an event.
                if line.is_empty() { if shared.disposed.load(std::sync::atomic::Ordering::Relaxed) { return } else { continue } }
                if !opened {
                    opened = true;
                    shared.stream.set(true);
                    reconcile_turn(&shared, &conn);
                }
                let Ok(mut event)=serde_json::from_str::<Value>(&line) else {continue};
                if follow_child(&shared,&event) {continue;}
                if !belongs(&shared,&event) {continue;}
                let kind=event.get("type").and_then(Value::as_str).unwrap_or("").to_string();
                let data=event.get("data").cloned().unwrap_or(Value::Null);
                // A child (or a session another client made) is scoped by the server's one observer:
                // it keeps its parent's pair or gets the bare deny, and never takes this chat's own.
                if kind=="session.created" {continue}
                let now=chrono_now();
                if kind=="session.inbox.enqueued" || kind=="session.inbox.delivered" {
                    let Some(id) = data.get("inboxID").and_then(Value::as_str) else { continue };
                    if kind == "session.inbox.delivered" && let Some(note) = own_notes.remove(id) {
                        // OpenCode told the agent something itself; with no run going, that started one.
                        let wakes = !shared.turn_open.swap(true, std::sync::atomic::Ordering::SeqCst);
                        if wakes { let _ = shared.events.send(HarnessEvent::Busy); }
                        for event in note.iter().flat_map(|job| crate::jobs::job_end_events(job, wakes)) { let _ = shared.events.send(event); }
                        continue;
                    }
                    let mut inbox = shared.inbox.lock().unwrap_or_else(|error|error.into_inner());
                    let delivered = if kind == "session.inbox.delivered" {
                        inbox.iter().position(|(known, ..)| known == id).map(|at| inbox.remove(at))
                    } else {
                        let item = &data["item"];
                        if item["type"] == "synthetic" { own_notes.insert(id.to_string(), messages::background_end(&item["payload"])); }
                        if item["type"] != "user" { continue }
                        if !inbox.iter().any(|(known, ..)| known == id) {
                            let text = item["payload"]["text"].as_str().unwrap_or_default();
                            let delivery = item["delivery"].as_str().unwrap_or_default();
                            let files = item["payload"]["files"].as_array().map_or(0, Vec::len) as u32;
                            inbox.push((id.to_string(), text.to_string(), delivery.to_string(), files));
                        }
                        None
                    };
                    let steering = inbox.iter().filter(|(_, _, mode, _)| mode == "steer").map(|(_, text, ..)| text.clone()).collect();
                    let follow_up = inbox.iter().filter(|(_, _, mode, _)| mode == "queue").map(|(_, text, ..)| text.clone()).collect();
                    drop(inbox);
                    let _=shared.events.send(HarnessEvent::Queue { steering,follow_up });
                    if let Some((_, text, delivery, files)) = delivered {
                        if let Ok(mut usage) = shared.usage.lock() { usage.turns += 1; }
                        let _ = shared.events.send(HarnessEvent::Busy);
                        let _ = shared.events.send(HarnessEvent::UserMessage {
                            text, image_count: (files > 0).then_some(files), images: Vec::new(), source: None, interjected: delivery == "steer",
                        });
                    }
                    continue;
                }
                if kind=="session.model.selected" || kind=="session.agent.selected" {
                    if let Ok(mut record) = shared.record.lock() {
                        if kind=="session.agent.selected" { record["agent"]=data.get("agent").cloned().unwrap_or(Value::Null); }
                        if kind=="session.model.selected" { record["model"]=data.get("model").cloned().unwrap_or(Value::Null); }
                    }
                    publish_config_from(shared.clone());
                }
                if kind=="session.step.started" {
                    if let Ok(mut record) = shared.record.lock() {
                        if data.get("agent").is_some() { record["agent"]=data.get("agent").cloned().unwrap_or(Value::Null); }
                        if data.get("model").is_some() { record["model"]=data.get("model").cloned().unwrap_or(Value::Null); }
                    }
                    publish_config_from(shared.clone());
                }
                if kind=="session.usage.updated" && let Ok(mut usage)=shared.usage.lock() { take_usage(&mut usage,&data); }
                if kind=="session.step.ended" {
                    let mut call=crate::types::HarnessUsage::default();
                    take_usage(&mut call,&data);
                    if let Ok(mut tokens)=shared.tokens.lock() {*tokens=call.input+call.cached_input+call.cache_write+call.output;}
                    let _=shared.events.send(HarnessEvent::ContextChanged);
                    if let Ok(mut usage)=shared.usage.lock() {usage.steps+=1;}
                }
                if kind=="session.tool.input.started" {
                    if let (Some(id),Some(name))=(data.get("id").and_then(Value::as_str),data.get("name").and_then(Value::as_str)) {
                        if let Ok(mut tools)=shared.tools.lock() {tools.insert(id.to_string(),name.to_string());}
                    }
                    continue;
                }
                if kind=="session.tool.called" {
                    let id = data.get("id").and_then(Value::as_str).unwrap_or("");
                    let name=shared.tools.lock().ok().and_then(|tools|tools.get(data.get("id").and_then(Value::as_str).unwrap_or("")).cloned()).unwrap_or_else(||"tool".to_string());
                    if let Some(args)=event["data"]["input"].as_object_mut() {
                        if name.to_ascii_lowercase().contains("todo")&&args.get("todos").is_some() {if let Ok(mut todos)=shared.todos.lock() {*todos=updates::todos_of(&args["todos"]);}}
                    }
                    if crate::opencode_messages::is_agent_call(&name) {
                        if let Ok(mut delegations) = shared.delegations.lock() { delegations.started(id, &event["data"]["input"]); }
                    }
                    event["data"]["_openCodeName"]=json!(name.clone());
                    event["data"]["name"]=json!(name);
                }
                if kind=="permission.asked" {
                    // A card is raised once: a replayed `asked` (a reconnected stream) and a
                    // reopen's GET must not stack a second copy of the same question.
                    let pid=data.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                    let raised=shared.raised.lock().map(|mut raised|raised.insert(pid.clone())).unwrap_or(true);
                    if !raised {continue}
                    let _=shared.events.send(HarnessEvent::Request(updates::permission(&data,now)));
                    continue;
                }
                if kind=="permission.replied" {
                    // The harness's own reply event: awui's answer resolves its card in the
                    // response task, so the ack changes nothing; another client's answer
                    // closes this chat's card without a second reply going to the harness.
                    withdraw_form(&shared,data.get("requestID").and_then(Value::as_str).unwrap_or(""),false);
                    continue;
                }
                if kind=="form.created" {
                    // One card per field. A re-announced form (a replayed event, or the same
                    // id after a reopen) replays only the cards this connection never raised.
                    let form=data.get("form").cloned().unwrap_or(Value::Null);
                    let fid=form.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                    if fid.is_empty() {continue}
                    if let Ok(mut forms)=shared.forms.lock() {forms.insert(fid.clone(),form.clone());}
                    for (request,_) in updates::form_questions(&form,now) {
                        let raised=shared.raised.lock().map(|mut raised|raised.insert(request.id.clone())).unwrap_or(true);
                        if !raised {continue}
                        let _=shared.events.send(HarnessEvent::Request(request));
                    }
                    continue;
                }
                if kind=="form.replied" || kind=="form.cancelled" {
                    withdraw_form(&shared,data.get("id").and_then(Value::as_str).unwrap_or(""),true);
                    continue;
                }
                // A queued prompt starts right after: settling now would flash Idle, and say "finished", between them.
                if kind=="session.execution.succeeded" && shared.inbox.lock().is_ok_and(|inbox|!inbox.is_empty()) {continue}
                let id=shared.session.lock().map(|id|id.clone()).unwrap_or_default();
                let mut streamed=shared.streamed.lock().unwrap_or_else(|error|error.into_inner());
                if kind=="session.tool.progress" {
                    let id = data.get("id").and_then(Value::as_str).unwrap_or("");
                    if let Some(child) = updates::child(data.get("metadata")) {
                        let told = shared.delegations.lock().ok().and_then(|mut delegations| delegations.adopt(id, &child, now));
                        if let Some(told) = told { let _ = shared.events.send(told); }
                    }
                    continue;
                }
                if kind == "session.tool.success" || kind == "session.tool.failed" {
                    // The result event does not repeat the call's name or agent; its `called` event did.
                    let call = data.get("id").and_then(Value::as_str).unwrap_or("");
                    if let Some(name) = shared.tools.lock().ok().and_then(|tools| tools.get(call).cloned()) {
                        event["data"]["_openCodeName"] = json!(name);
                    }
                    if let Ok(delegations) = shared.delegations.lock() { delegations.returning(call, &mut event["data"]); }
                }
                for mut folded in updates::fold_event(&event,&id,&mut streamed) {
                    if let HarnessEvent::ToolEnd { tool_call_id, details, .. } = &mut folded && let Ok(mut delegations) = shared.delegations.lock() {
                        delegations.returned(tool_call_id, details.as_mut(), now);
                    }
                    let _=shared.events.send(folded);
                }
                if kind == "session.tool.success" || kind == "session.tool.failed" {
                    let call_id = data.get("id").and_then(Value::as_str).unwrap_or("");
                    if let Ok(mut tools) = shared.tools.lock() { tools.remove(call_id); }
                }
                if kind == "session.execution.succeeded" || kind == "session.execution.failed" || kind == "session.execution.interrupted" {
                    shared.turn_open.store(false, std::sync::atomic::Ordering::SeqCst);
                }
                if kind == "session.text.ended" && let Some(id) = data.get("assistantMessageID").and_then(Value::as_str) {
                    if let Ok(mut answered) = shared.answered.lock() { *answered = id.to_string(); }
                }
            }
            shared.stream.set(false);
        }
    });
}

/// A delegation's child session reports on its call's row, never on the parent's conversation: true when the event was a child's.
fn follow_child(shared:&Arc<ChatState>,event:&Value)->bool {
    let (kind,data)=(event["type"].as_str().unwrap_or(""),&event["data"]);
    let Some(session)=data["sessionID"].as_str() else { return false };
    let Ok(mut delegations)=shared.delegations.lock() else { return false };
    let told = if delegations.follows(session) {
        delegations.event(session,kind,data,chrono_now())
    } else if kind=="session.created" && shared.session.lock().is_ok_and(|id|!id.is_empty()&&data["parentID"]==json!(*id)) {
        delegations.created(session,chrono_now())
    } else { return false };
    drop(delegations);
    if let Some(told)=told { let _=shared.events.send(told); }
    true
}

fn belongs(shared:&Arc<ChatState>,event:&Value)->bool {
    let kind=event.get("type").and_then(Value::as_str).unwrap_or("");
    if !["session.created","session.execution.succeeded","session.execution.failed","session.execution.interrupted","session.usage.updated","session.step.started","session.step.ended","session.step.failed","session.text.delta","session.text.ended","session.reasoning.delta","session.reasoning.ended","session.tool.progress","session.tool.called","session.tool.success","session.tool.failed","permission.asked","permission.replied","form.created","form.replied","form.cancelled","session.inbox.enqueued","session.inbox.delivered","session.tool.input.started","session.renamed","session.model.selected","session.agent.selected","session.compaction.started","session.compaction.ended","session.compaction.failed"].contains(&kind) {return false;}
    let id=shared.session.lock().map(|id|id.clone()).unwrap_or_default();
    if id.is_empty() {return false;}
    let data=event.get("data").unwrap_or(&Value::Null);
    let actual=data.get("sessionID").and_then(Value::as_str).or_else(||data.get("form").and_then(|form|form.get("sessionID")).and_then(Value::as_str)).unwrap_or("");
    actual==id
}

fn chrono_now()->i64 {std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|a|a.as_millis()as i64).unwrap_or(0)}
/// One request id and, for a form, every field card it raised: their cards close
/// without a second answer, their answers are dropped, and the form's id is marked
/// withdrawn so a re-announced form with the same id replays nothing. Called from the
/// harness's own `form.replied`/`form.cancelled`/`permission.replied` events, which say
/// the request was answered or withdrawn somewhere else (OpenCode's TUI, another client).
fn withdraw_form(shared:&Arc<ChatState>,id:&str,form:bool) {
    if id.is_empty() {return}
    if let Ok(mut withdrawn)=shared.withdrawn.lock() {withdrawn.insert(id.to_string());}
    if form {
        if let Ok(mut forms)=shared.forms.lock() {forms.remove(id);}
        if let Ok(mut raised)=shared.raised.lock() {
            // Field cards are keyed by their request id (`form:id:key`), not by position.
            // Only cards this connection still holds are cancelled: the harness's own ack
            // for this chat's answer must not close a card the answer already resolved.
            let prefix=format!("{id}:");
            let open:Vec<String>=raised.iter().filter(|request|request.as_str()==id||request.starts_with(&prefix)).cloned().collect();
            for request in open { raised.remove(&request); let _=shared.events.send(HarnessEvent::RequestCancelled { request_id: request, outcome: "answered elsewhere".into() }); }
        }
    } else {
        if let Ok(mut raised)=shared.raised.lock() {
            if raised.remove(id) { let _=shared.events.send(HarnessEvent::RequestCancelled { request_id: id.to_string(), outcome: "answered elsewhere".into() }); }
        }
    }
}
fn location_query(cwd:&str)->String {
    format!("location%5Bdirectory%5D={}",percent(cwd))
}
fn percent(value:&str)->String {
    let mut query=String::new();
    for byte in value.bytes() { if byte.is_ascii_alphanumeric()||matches!(byte,b'/'|b'.'|b'_'|b'-') {query.push(byte as char)} else {query.push_str(&format!("%{byte:02x}"));}}
    query
}

/// Model choice without turning an agent profile into a silent model rewrite.
fn model_patch(chat:&OpenCodeChat,patch:&Value)->Option<Value> {
    let old=chat.shared.record.lock().ok().and_then(|record|record.get("model").cloned());
    let key=patch.get("model").and_then(Value::as_str).map(str::to_string).or_else(||old.as_ref().and_then(messages::model_key));
    let empty=patch.get("thinkingLevel").and_then(Value::as_str);
    let level=if let Some(level)=empty { if level.is_empty() { Some("default".to_string()) } else { Some(level.to_string()) } } else if patch.get("model").is_some() { None } else { old.as_ref().and_then(messages::level_of) };
    let model=key.and_then(|key|messages::reference_of(&key,level.as_deref()));
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_dated_by_its_runs_not_by_being_opened() {
        let rules=json!([crate::opencode_tools::deny_rule()]);
        let ran=json!({"time":{"created":1,"updated":900,"busy":20,"idle":30},"permissions":rules});
        assert_eq!(session_date(&ran,||panic!("its run already says when")),Some(30));
        let running=json!({"time":{"created":1,"updated":900,"busy":40,"idle":30}});
        assert_eq!(session_date(&running,||panic!("its run already says when")),Some(40));
        let opened=json!({"time":{"created":1,"updated":900},"permissions":rules});
        assert_eq!(session_date(&opened,||Some(12)),Some(12));
        assert_eq!(session_date(&opened,||None),Some(900),"nothing said in it: OpenCode's own date");
        let untouched=json!({"time":{"created":1,"updated":900}});
        assert_eq!(session_date(&untouched,||panic!("awui never touched it")),Some(900));
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_cannot_start_says_why() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = crate::testing::Scratch::new("opencode-refuses");
        let program = scratch.path.join("opencode");
        std::fs::write(&program, "#!/bin/sh\necho 'the config file is not valid' >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let adapter = OpenCodeAdapter::with_launch(Some(&awui_core::user_config::LaunchSetting { command: Some(program.to_string_lossy().into_owned()), ..Default::default() })).with_launch_dir(&scratch.path);
        let (_chat, mut rx) = adapter.open(None, &scratch.path, crate::types::OpenChat::default());
        match rx.try_recv().unwrap() {
            HarnessEvent::Notice { text, .. } => assert!(text.contains("the config file is not valid"), "{text}"),
            other => panic!("expected the reason, got {other:?}"),
        }
    }

    /// A broken `opencode` under an open chat is tried again at a growing pace; the person's own action never waits for it.
    #[cfg(unix)]
    #[test]
    fn a_server_that_will_not_start_is_not_spawned_in_a_loop() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = crate::testing::Scratch::new("opencode-paced");
        let (program, log) = (scratch.path.join("opencode"), scratch.path.join("starts"));
        std::fs::write(&program, "#!/bin/sh\necho start >>\"$STARTS\"\nexit 1\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let adapter = OpenCodeAdapter::with_launch(Some(&awui_core::user_config::LaunchSetting {
            command: Some(program.to_string_lossy().into_owned()), args: Vec::new(),
            env: [("STARTS".to_string(), log.to_string_lossy().into_owned())].into_iter().collect(),
        })).with_launch_dir(&scratch.path);
        let starts = || std::fs::read_to_string(&log).map_or(0, |text| text.lines().count());
        let server = &adapter.server;
        server.note_session("ses_open", Some(Vec::new()));
        std::thread::sleep(std::time::Duration::from_millis(2500));
        let paced = starts();
        assert!((1..=3).contains(&paced), "{paced} starts in 2.5 s");
        assert!(server.current(&scratch.path).is_none());
        assert!(starts() > paced, "an action of the person's own starts at once");
        server.forget_session("ses_open");
    }

    #[test]
    fn a_fresh_chat_names_its_default_model_without_a_null_variant() {
        let plain = fresh_record(&json!({"defaultModel":{"model":"opencode-go/mini","thinkingLevel":null}}));
        assert_eq!(plain["model"], json!({"providerID":"opencode-go","id":"mini"}));
        let levelled = fresh_record(&json!({"defaultModel":{"model":"opencode-go/mini","thinkingLevel":"high"}}));
        assert_eq!(levelled["model"], json!({"providerID":"opencode-go","id":"mini","variant":"high"}));
        // No default at all: no model, which the prompt body then leaves out for OpenCode to choose.
        assert_eq!(fresh_record(&json!({"defaultModel":null}))["model"], Value::Null);
    }

    /// A folder's first model answer is empty and the list comes a moment later: the chat opens with the list.
    #[test]
    fn a_chat_waits_out_a_folders_empty_first_model_list() {
        let scene = Scene::new_with_env("late-models", &[("FAKE_OPENCODE_LATE_MODELS","300")]);
        let connection = scene.adapter.connect(scene.path()).expect("the stand-in");
        let cwd = scene.path().to_string_lossy();
        assert!(!has_models(&connection.catalog(&cwd).unwrap()), "the stand-in answers empty first, as OpenCode does");
        let (events,mut said) = tokio::sync::mpsc::unbounded_channel();
        assert!(has_models(&retry_catalog(&connection,&cwd,events)));
        assert!(said.try_recv().is_err(), "and nothing is reported as wrong");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refreshing_the_models_reads_opencodes_list_again() {
        let more = crate::testing::Scratch::new("refresh-more");
        let file = more.path.join("model");
        let scene = Scene::new_with_env("refresh-models", &[("FAKE_OPENCODE_MORE_MODELS", &file.to_string_lossy())]);
        let (live,_events) = scene.adapter.open(None,scene.path(),crate::types::OpenChat::default());
        let count = || live.models().and_then(|models| models.as_array().map(Vec::len)).unwrap_or(0);
        until(|| count() > 0).await;
        let before = count();
        std::fs::write(&file,"").unwrap();
        assert!(live.refresh_models());
        assert_eq!(count(),before + 1);
    }

    /// One shared scripted server on an OS-chosen port, and the scratch folder it serves. Its pid
    /// is in the state file, so a test can end it and watch a chat survive the restart.
    struct Scene {
        _scratch: crate::testing::Scratch,
        child: Option<std::process::Child>,
        state: std::path::PathBuf,
        chats: crate::chats::Chats,
        adapter: OpenCodeAdapter,
        url: String,
        password: String,
    }
    impl Scene {
        /// A server a test spawned and attached to (its pid is in the state file).
        fn new(label: &str) -> Scene { Self::new_with_env(label, &[]) }
        fn new_with_env(label: &str, env: &[(&str, &str)]) -> Scene {
            let fixture = fixture();
            let scratch = crate::testing::Scratch::new(label);
            let state = scratch.path.join("state.json");
            let password = format!("awui-test-{label}");
            let mut command = std::process::Command::new("node");
            command.arg(&fixture).args(["serve"]).env("OPENCODE_SERVER_PASSWORD",&password).env("FAKE_OPENCODE_STATE",&state)
                .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
            for (name, value) in env { command.env(name, value); }
            let mut child = command.spawn().expect("fixture starts");
            let mut first = String::new();
            std::io::BufReader::new(child.stdout.take().expect("stdout pipe")).read_line(&mut first).expect("fixture URL");
            let at = first.find("http://").expect("the stand-in announces a URL");
            let url = first[at..].trim().to_string();
            let adapter = OpenCodeAdapter::with_external(&url,&password);
            Scene { child:Some(child), state, adapter, chats: crate::chats::Chats::new(), _scratch: scratch, url: url.clone(), password: password.clone() }
        }
        /// A server the adapter starts itself (the executable fixture, via its shebang), so its death
        /// and restart are the adapter's to notice.
        fn spawned(label: &str) -> Scene {
            let scratch = crate::testing::Scratch::new(label);
            let state = scratch.path.join("state.json");
            let adapter = OpenCodeAdapter::with_launch(Some(&awui_core::user_config::LaunchSetting {
                command: Some(fixture().to_string_lossy().into_owned()), args: Vec::new(),
                env: [("FAKE_OPENCODE_STATE".to_string(), state.to_string_lossy().into_owned())].into_iter().collect(),
            })).with_launch_dir(&scratch.path);
            Scene { child: None, state, adapter, chats: crate::chats::Chats::new(), _scratch: scratch, url: String::new(), password: String::new() }
        }
        fn path(&self) -> &std::path::Path { &self._scratch.path }
        #[allow(dead_code)] fn adapter(&self) -> &OpenCodeAdapter { &self.adapter }
        /// A chat through the registry with its own tool tokens (or none), so the reducer is real.
        fn chat(&self, tools: Option<Vec<(String,String)>>) -> std::sync::Arc<crate::chats::Chat> {
            self.chats.create_with_options(&self.adapter, self.workspace(), None, Vec::new(), Some(crate::types::OpenChat { tool_env: tools, ..Default::default() }))
        }
        fn workspace(&self) -> awui_core::workspaces::WorkspaceInfo {
            awui_core::workspaces::WorkspaceInfo { id:"w".into(),path:self.path().to_string_lossy().to_string(),name:"scratch".into(), direnv: None }
        }
        fn state(&self) -> Value { std::fs::read_to_string(&self.state).ok().and_then(|raw|serde_json::from_str(&raw).ok()).unwrap_or(Value::Null) }
        fn permissions(&self, session: &str) -> Vec<Value> { self.state()["sessions"][session]["permissions"].as_array().cloned().unwrap_or_default() }
        /// Distinct servers registered (a turn re-adds an unchanged one, so raw count grows).
        fn mcp_adds(&self) -> usize { self.state()["mcpAdds"].as_array().map_or(0,|all|all.iter().filter_map(|add|add["server"].as_str()).collect::<std::collections::BTreeSet<_>>().len()) }
        /// Every PUT recorded, re-adds included.
        fn mcp_puts(&self) -> usize { self.state()["mcpAdds"].as_array().map_or(0,|all|all.len()) }
        fn pid(&self) -> Option<i32> { self.state()["pid"].as_i64().map(|pid|pid as i32) }
        /// POST to the stand-in as another client would, so the event stream carries the
        /// harness's own reply event, not a synthesized one.
        fn post(&self,path:&str,body:Value) {
            let url=format!("{}{}",self.url,path);
            let _=std::process::Command::new("curl").args(["-s","-X","POST","-H","content-type: application/json","-u",format!("opencode:{}",self.password).as_str(),"-d",body.to_string().as_str(),"-o","/dev/null",url.as_str()]).status();
        }
    }
    impl Drop for Scene { fn drop(&mut self) { if let Some(child)=self.child.as_mut() { let _=child.kill(); let _=child.wait(); } } }
    /// The stand-in's path; it carries a `node` shebang and is executable.
    fn fixture() -> std::path::PathBuf {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-opencode.mjs");
        assert!(file.exists(), "the OpenCode stand-in is missing");
        file
    }

    fn tokens(n: u8) -> Vec<(String,String)> {
        vec![
            ("AWUI_RENDER_URL".into(),"http://127.0.0.1:4783/api/render".into()),
            ("AWUI_RENDER_TOKEN".into(),format!("{n}").repeat(32)),
            ("AWUI_ORCH_URL".into(),"http://127.0.0.1:4783/api/orchestration".into()),
            ("AWUI_ORCH_TOKEN".into(),format!("{}",n+100).repeat(32)),
        ]
    }
    async fn until(mut test: impl FnMut()->bool) {
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(8);
        while !test() { if std::time::Instant::now()>=deadline { panic!("timed out") } tokio::time::sleep(std::time::Duration::from_millis(15)).await; }
    }
    fn answered(chat:&crate::chats::Chat,text:&str)->bool { chat.items().iter().any(|item|item.get("text").and_then(Value::as_str)==Some(text)) }
    fn done_with(chat:&crate::chats::Chat,text:&str)->bool { chat.status()==crate::chats::Status::Idle && answered(chat,text) }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agent_works_on_after_its_call_and_a_stop_ends_it_without_waking_the_chat() {
        let scene = Scene::new("opencode-behind");
        let chat = scene.chat(None);
        let run = |n: usize| chat.items().into_iter().filter(|item| item["kind"] == "tool").nth(n).map(|tool| tool["subagents"]["runs"][0].clone()).unwrap_or_default();
        chat.send("send an agent");
        until(|| run(0)["status"] == "running" && answered(&chat, "SENT")).await;
        until(|| done_with(&chat, "NOTED")).await;
        assert_eq!((&run(0)["agent"], &run(0)["status"], &run(0)["output"]), (&json!("explorer"), &json!("done"), &json!("AGENT ANSWER")));
        chat.send("send an agent, hold");
        until(|| run(1)["status"] == "running").await;
        chat.abort_and_wait().await;
        until(|| chat.status() == crate::chats::Status::Idle && run(1)["status"] == "stopped").await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert_eq!(chat.status(), crate::chats::Status::Idle);
        assert_eq!(chat.items().iter().filter(|item| item["text"] == "NOTED").count(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_background_command_is_a_job_and_its_end_one_line_that_starts_the_next_turn() {
        let scene = Scene::new("opencode-background");
        let chat = scene.chat(None);
        crate::testing::run_background_job(&chat, true).await;
        let id = chat.session_id().unwrap();
        crate::testing::expect_ended_job(&scene.adapter.history(scene.path(), id.trim_start_matches("opencode:")), true);
    }

    #[tokio::test]
    async fn last_lease_stops_owned_server_and_sibling_keeps_it() {
        let scene = Scene::spawned("opencode-lease");
        let one = scene.chat(None);
        let two = scene.chat(None);
        let server = Arc::clone(&scene.adapter.server);
        assert_eq!(server.leases.lock().unwrap().held, 2, "both open chats hold a lease");
        // Release the first chat's lease: the sibling keeps the owned server alive.
        one.dispose("done");
        assert_eq!(server.leases.lock().unwrap().held, 1);
        assert!(server.connection.lock().unwrap().as_ref().is_some_and(|c| c.child.lock().unwrap().is_some()), "first release keeps the sibling usable");
        // The last release arms the 60 s retirement deadline; no child is killed immediately.
        two.dispose("done");
        assert_eq!(server.leases.lock().unwrap().held, 0);
        assert!(server.connection.lock().unwrap().as_ref().is_some_and(|c| c.child.lock().unwrap().is_some()));
        // A chat that comes back in time keeps it, and an idle minute stops it.
        let since = || server.leases.lock().unwrap().idle_since.unwrap();
        let back = scene.chat(None);
        assert!(server.retire(since() + IDLE_STOP).is_none(), "a held server is never stopped");
        assert!(server.connection.lock().unwrap().is_some());
        back.dispose("done");
        assert!(server.retire(since()).is_some(), "too early: look again later");
        assert!(server.connection.lock().unwrap().is_some());
        assert!(server.retire(since() + IDLE_STOP).is_none());
        assert!(server.connection.lock().unwrap().is_none(), "nobody held it for a minute");
        // The next chat simply starts another.
        let next = scene.chat(None);
        assert!(server.connection.lock().unwrap().as_ref().is_some_and(|c| c.alive()));
        next.dispose("done");
        server.shutdown();
    }

    #[tokio::test]
    async fn attached_server_is_never_killed_and_lease_is_held_by_each_open() {
        let scene = Scene::new("opencode-attached");
        let chat = scene.chat(None);
        assert_eq!(scene.adapter.server.leases.lock().unwrap().held, 1);
        chat.dispose("done");
        assert_eq!(scene.adapter.server.leases.lock().unwrap().held, 0);
        // The attached server is an external child (None): shutdown never kills it.
        scene.adapter.server.shutdown();
        assert!(scene.adapter.server.connection.lock().unwrap().as_ref().is_some_and(|c| c.child.lock().unwrap().is_none()));
    }

    #[test]
    fn reconcile_turn_keeps_a_turn_open_while_the_server_reports_it_running() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let bytes = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..bytes]);
            assert!(request.starts_with("GET /api/session/active"), "{request}");
            // OpenCode answers an object keyed by session id, not a list.
            let body = json!({"data":{"ses_running":{"type":"running"}}}).to_string();
            stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        });
        let connection = Connection { child: Arc::new(Mutex::new(None)), base: http::parse_base(&format!("http://{address}")).unwrap(), password: "key".into() };
        let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let shared = Arc::new(ChatState {
            server:Arc::new(Server::default()),
            cwd:"/tmp".into(),record:Mutex::new(json!({})),catalog:Mutex::new(json!({})),session:Mutex::new("ses_running".into()),creating:Mutex::new(false),ready:Notify::new(),events:events.clone(),tools:Mutex::new(Default::default()),delegations:Mutex::new(Default::default()),forms:Arc::new(Mutex::new(Default::default())),withdrawn:Mutex::new(HashSet::new()),raised:Arc::new(Mutex::new(HashSet::new())),todos:Mutex::new(vec![]),inbox:Mutex::new(Vec::new()),tokens:Mutex::new(0),usage:Default::default(),streamed:Mutex::new(String::new()),starting_stream:Mutex::new(false),stream:Attached::default(),turn_open:std::sync::atomic::AtomicBool::new(true),answered:Mutex::new(String::new()),disposed:std::sync::atomic::AtomicBool::new(false),tool_env:vec![],tool_servers:Mutex::new(None),lease:Mutex::new(None),
        });
        reconcile_turn(&shared, &connection);
        worker.join().unwrap();
        assert!(shared.turn_open.load(std::sync::atomic::Ordering::SeqCst), "the turn stays open while OpenCode reports the session running");
        assert!(receiver.try_recv().is_err(), "no premature settle was sent");
    }

    #[test] fn parent_and_child_sessions_have_distinct_events() {
        let source=Arc::new(ChatState {
            server:Arc::new(Server::default()),
            cwd:"/tmp".into(),record:Mutex::new(json!({})),catalog:Mutex::new(json!({})),session:Mutex::new("ses_a".into()),creating:Mutex::new(false),ready:Notify::new(),events:tokio::sync::mpsc::unbounded_channel().0,tools:Mutex::new(Default::default()),delegations:Mutex::new(Default::default()),forms:Arc::new(Mutex::new(Default::default())),withdrawn:Mutex::new(HashSet::new()),raised:Arc::new(Mutex::new(HashSet::new())),todos:Mutex::new(vec![]),inbox:Mutex::new(Vec::new()),tokens:Mutex::new(0),usage:Default::default(),streamed:Mutex::new(String::new()),starting_stream:Mutex::new(false),stream:Attached::default(),turn_open:std::sync::atomic::AtomicBool::new(false),answered:Mutex::new(String::new()),disposed:std::sync::atomic::AtomicBool::new(false),tool_env:vec![],tool_servers:Mutex::new(None),lease:Mutex::new(None),
        });
        assert!(!belongs(&Arc::clone(&source),&json!({"type":"session.text.ended","data":{"sessionID":"ses_other"}})));
        assert!(belongs(&Arc::clone(&source),&json!({"type":"session.text.ended","data":{"sessionID":"ses_a"}})));
    }
    #[test]
    fn native_usage_reads_only_this_projects_stored_calls() {
        use std::io::{Read as _, Write as _};
        let root = crate::testing::Scratch::new("opencode-usage");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let project = awui_core::platform::real_path(&root.path).unwrap().display().to_string();
        let worker = std::thread::spawn(move || {
            for index in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut headers = [0u8; 4096];
                let bytes = stream.read(&mut headers).unwrap();
                let request = String::from_utf8_lossy(&headers[..bytes]);
                let path = request.split(' ').nth(1).unwrap();
                let content = match path {
                    "/api/session/ses-usage" => json!({"data": {"id":"ses-usage","location":{"directory":project}}}),
                    "/api/session/other" => json!({"data": {"id":"other","location":{"directory":"/"}}}),
                    "/api/session/ses-usage/message?order=asc&limit=200" => json!({"data":[{"type":"assistant","model":{"providerID":"opencode","id":"fast"},"time":{"completed":42,"created":50},"tokens":{"input":300,"output":14,"reasoning":6,"cache":{"read":200,"write":40}},"cost":0.004}]}),
                    _ => { assert!(index == 2, "unexpected extra request: {path}"); break; }
                };
                let body = content.to_string();
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).unwrap();
            }
        });
        let adapter = OpenCodeAdapter::with_external(&format!("http://{address}"), "fixture-key");
        let entries = adapter.native_usage(&root.path, "ses-usage");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].at, 42);
        assert_eq!(entries[0].input, 300);
        assert_eq!(entries[0].cached_input, 200);
        assert_eq!(entries[0].cache_write, 40);
        assert_eq!(entries[0].output, 20);
        assert_eq!(entries[0].model.as_deref(), Some("opencode/fast"));
        assert_eq!(entries[0].cost, Some(0.004));
        assert!(adapter.native_usage(&root.path, "other").is_empty(), "another project's session must not contribute tokens");
        worker.join().unwrap();
    }

    #[test] fn location_encoding_never_leaves_spaces() { assert!(!location_query("/tmp/space dir").contains(' ')); }

    #[test]
    fn a_chat_offers_its_own_models_levels_and_names_its_own_role() {
        let catalog = json!({"models":[{"key":"a/one","levels":["low"]},{"key":"a/two","levels":["high","max"]}],"agents":[{"id":"build","label":"Build"}],"thinkingLevels":["low"],"_window":1});
        let own = chat_config(catalog.clone(), &json!({"model":{"providerID":"a","id":"two"},"agent":"orchestrator"}));
        assert_eq!((&own["model"], &own["thinkingLevels"]), (&json!("a/two"), &json!(["high","max"])));
        assert_eq!(own["agents"].as_array().unwrap().iter().map(|agent| agent["id"].as_str().unwrap()).collect::<Vec<_>>(), ["orchestrator", "build"]);
        let gone = chat_config(catalog, &json!({"model":{"providerID":"a","id":"retired"},"agent":"build"}));
        assert_eq!((&gone["thinkingLevels"], gone["agents"].as_array().unwrap().len()), (&json!([]), 1));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stored_image_and_a_command_reach_opencode_as_themselves() {
        let scene = Scene::new("images");
        let chat = scene.chat(Some(Vec::new()));
        let stored = awui_core::image_store::remember_image("image/png", "b2NvZGU=").unwrap();
        let said = |text: &str| chat.items().iter().any(|item| item["kind"] == "assistant" && item["text"].as_str().is_some_and(|words| words.contains(text)));
        chat.send_with_images("look here", vec![stored.clone()]);
        until(|| said("look here") && chat.status() == crate::chats::Status::Idle).await;
        chat.send("second");
        until(|| said("second") && chat.status() == crate::chats::Status::Idle).await;
        chat.rewind(1, "look again", vec![stored.clone()]).await.expect("the message is replaced");
        until(|| said("look again") && chat.status() == crate::chats::Status::Idle).await;
        let users = chat.items().into_iter().filter(|item| item["kind"] == "user").collect::<Vec<_>>();
        assert_eq!(users.len(), 1, "sent once, in the old one's place: {users:?}");
        assert_eq!((&users[0]["imageCount"], &users[0]["images"]), (&json!(1), &json!([stored])));
        chat.send("/review the  diff");
        until(|| scene.state()["commands"] == json!([{"name":"review","text":"the  diff"}])).await;
        chat.send("/nosuch thing");
        until(|| said("/nosuch thing")).await;
        let state = scene.state();
        assert_eq!(state["commands"].as_array().unwrap().len(), 1);
        let files = state["replies"].as_array().unwrap().iter().filter(|row| row["kind"] == "files").cloned().collect::<Vec<_>>();
        assert_eq!(files, vec![json!({"kind":"files","files":[{"name":"image-1.png","uri":"data:image/png;base64,b2NvZGU="}]}); 2]);
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_steer_moves_from_the_native_inbox_to_the_transcript() {
        let scene = Scene::new("opencode-steer");
        let chat = scene.chat(Some(Vec::new()));
        chat.send("slow please");
        until(|| chat.items().iter().any(|item| item["kind"] == "assistant")).await;
        chat.send_mode("also this", "steer").await.unwrap();
        until(|| chat.snapshot()["queue"]["steering"] == json!(["also this"])).await;
        assert!(!chat.items().iter().any(|item| item["text"] == "also this"));
        until(|| chat.items().iter().any(|item| item["text"] == "also this")).await;
        let users: Vec<_> = chat.items().into_iter().filter(|item| item["kind"] == "user").collect();
        assert_eq!(users.len(), 2);
        assert_eq!(users[1]["text"], "also this");
        assert_eq!(users[1]["interjected"], true);
        assert_eq!(chat.snapshot()["queue"]["steering"], json!([]));
        chat.dispose("test");
    }

    /// Two chats share the one server but not the tools: the neighbour's bridge is refused on this
    /// chat's session by its own deny, and no card is raised for it.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn one_chat_cannot_call_another_chats_tool_server() {
        let scene=Scene::new("opencode-cross");
        let first=scene.chat(Some(tokens(1)));
        let second=scene.chat(Some(tokens(3)));
        first.send("hello");
        second.send("hello");
        until(|| scene.mcp_adds()==4 && first.status()==crate::chats::Status::Idle && second.status()==crate::chats::Status::Idle).await;
        // The server's own registry gives each chat its own pair, named for its tokens.
        let adds=scene.state()["mcpAdds"].as_array().cloned().unwrap_or_default();
        let server_for=|token:String| adds.iter()
            .find(|add|add["config"]["environment"].as_object().is_some_and(|env|env.get("AWUI_RENDER_TOKEN").and_then(Value::as_str)==Some(token.as_str())))
            .and_then(|add|add["server"].as_str().map(str::to_string)).expect("a render server");
        let ours=server_for(format!("{}",1).repeat(32));
        let theirs=server_for(format!("{}",3).repeat(32));
        assert_ne!(ours,theirs);
        // This chat runs its own tool without a card; the neighbour's call is denied.
        first.send(&format!("mcpcall {ours}_render_html"));
        until(|| first.status()==crate::chats::Status::Idle && first.items().iter().any(|item|item.get("kind").and_then(Value::as_str)==Some("tool"))).await;
        assert_eq!(first.items().iter().find(|item|item.get("kind").and_then(Value::as_str)==Some("tool")).map(|item|item["status"].clone()),Some(json!("done")));
        second.send(&format!("mcpcall {ours}_render_html"));
        until(|| second.status()==crate::chats::Status::Idle && second.items().iter().any(|item|item.get("kind").and_then(Value::as_str)==Some("tool"))).await;
        let refused=second.items().into_iter().find(|item|item.get("kind").and_then(Value::as_str)==Some("tool")).expect("the refused call");
        assert_eq!(refused["status"],json!("error"));
        assert_eq!(refused["output"],json!("Denied"));
        assert!(second.items().iter().all(|item|item.get("kind").and_then(Value::as_str)!=Some("request")));
    }

    /// A session OpenCode creates by itself (a child, another client's session) is scoped: a child
    /// keeps its parent's pair, a stray gets the bare deny, and neither can reach the chat's token.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_child_keeps_its_parents_rules_and_a_stray_session_is_refused() {
        let scene=Scene::new("opencode-created");
        let chat=scene.chat(Some(tokens(1)));
        chat.send("delegate");
        until(|| scene.state()["sessions"].as_object().is_some_and(|all|all.len()==2)).await;
        let parent=chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        let child=scene.state()["sessions"].as_object().unwrap().keys().find(|id|**id!=parent).cloned().expect("a child session");
        until(|| scene.permissions(&child).len()==3 && chat.status()==crate::chats::Status::Idle).await;
        let pair=scene.permissions(&parent);
        assert_eq!(scene.permissions(&child),pair);
        assert_eq!(pair[0]["action"],json!("awui-*"));
        assert_eq!(pair[0]["effect"],json!("deny"));

        // A session another client made has no rules and allows every tool; awui gives it the deny.
        chat.send("stray please");
        until(|| scene.state()["sessions"].as_object().is_some_and(|all|all.values().any(|session|session["title"]==json!("Made elsewhere")))).await;
        let stray=scene.state()["sessions"].as_object().unwrap().iter().find(|(_,session)|session["title"]==json!("Made elsewhere")).map(|(id,_)|id.clone()).unwrap();
        until(|| !scene.permissions(&stray).is_empty()).await;
        assert_eq!(scene.permissions(&stray),vec![json!({"action":"awui-*","resource":"*","effect":"deny"})]);
    }

    /// The observer that scopes a child attaches on its own stream: a prompt waits for it, or a child made
    /// before it listens keeps no rule at all and may call any chat's tools.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_child_made_while_the_observer_attaches_is_still_scoped() {
        let scene=Scene::new_with_env("opencode-late-observer",&[("FAKE_OPENCODE_LATER_EVENT_DELAY_MS","1000")]);
        let chat=scene.chat(Some(tokens(1)));
        chat.send("delegate");
        until(|| scene.state()["sessions"].as_object().is_some_and(|all|all.len()==2)).await;
        let parent=chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        let child=scene.state()["sessions"].as_object().unwrap().keys().find(|id|**id!=parent).cloned().expect("a child session");
        until(|| scene.permissions(&child).len()==3).await;
        assert_eq!(scene.permissions(&child),scene.permissions(&parent));
    }

    /// The ring shows what the last call held; the session's totals count every call's re-read prompt again.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn the_context_is_the_last_call_and_the_usage_is_the_session() {
        let scene=Scene::new("opencode-context");
        let chat=scene.chat(None);
        chat.send("hello");
        until(|| done_with(&chat,"Echo: hello")).await;
        // A chat is idle a moment before its last figures are read.
        until(|| chat.snapshot()["usage"]["input"].as_u64().is_some_and(|input|input>0)).await;
        let first=chat.snapshot()["context"].clone();
        assert!(first["tokens"].as_u64().is_some_and(|tokens|tokens>0),"{first}");
        let once=chat.snapshot()["usage"]["input"].as_u64().expect("a usage");
        chat.send("again");
        until(|| done_with(&chat,"Echo: again")).await;
        until(|| chat.snapshot()["usage"]["input"]==json!(once*2)).await;
        let usage=chat.snapshot()["usage"].clone();
        assert_eq!(chat.snapshot()["context"],first,"a second turn of the same size holds as much, not twice as much");
        assert_eq!((&usage["turns"],&usage["steps"]),(&json!(2),&json!(2)));
        let id=chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        let (again,_events)=scene.adapter.open(Some(&id),scene.path(),Default::default());
        assert_eq!(again.context(),Some(first));
        let again=again.usage().expect("a usage");
        assert_eq!((&again["turns"],&again["input"]),(&usage["turns"],&usage["input"]));
    }

    /// OpenCode answers a compact request at once and compacts after: the chat is busy until its event says it ended.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_compaction_lasts_until_opencode_says_it_ended() {
        let scene=Scene::new("opencode-compact");
        let chat=scene.chat(None);
        chat.send("hello");
        until(|| done_with(&chat,"Echo: hello")).await;
        chat.compact(None).expect("accepted");
        assert_eq!(chat.status(),crate::chats::Status::Compacting);
        assert!(!answered(&chat,"Compacted conversation"));
        until(|| chat.status()==crate::chats::Status::Idle).await;
        until(|| answered(&chat,"Compacted conversation")).await;
    }

    /// A delegation's row says what its child does: its model, tools and totals, live and once reopened.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_subagents_child_session_is_followed() {
        let scene=Scene::new("opencode-follow");
        let chat=scene.chat(None);
        chat.send("delegate this");
        until(|| done_with(&chat,"Echo: delegate this")).await;
        let run_of=|items:&[Value]|items.iter().find(|item|item["kind"]=="tool").expect("the call")["subagents"]["runs"][0].clone();
        let live=run_of(&chat.items());
        let id=chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        let stored=run_of(&scene.adapter.history(scene.path(),&id));
        for run in [&live,&stored] {
            assert_eq!(run["agent"],"explorer");
            assert_eq!(run["status"],"done");
            assert_eq!(run["model"],"opencode-go/mini");
            assert_eq!(run["tokens"],540);
            assert_eq!(run["cost"],0.003);
            assert_eq!(run["output"],"Found README.md, a fake project.");
        }
        assert_eq!(live["toolCount"],1);
    }

    /// A long chat's newest turns are past the first page.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_long_session_is_read_to_its_end() {
        let mut scene=Scene::new("opencode-long");
        let chat=scene.chat(None);
        chat.send("hello");
        until(|| done_with(&chat,"Echo: hello")).await;
        let id=chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        let mut state=scene.state();
        let messages=state["sessions"][&id]["messages"].as_array_mut().unwrap();
        for n in 0..450 { messages.push(json!({"id":format!("msg_long{n}"),"type":"user","time":{"created":n},"text":format!("prompt {n}")})); }
        // The stand-in reads its store when it starts.
        let _=scene.child.as_mut().unwrap().kill();
        let _=scene.child.as_mut().unwrap().wait();
        std::fs::write(&scene.state,state.to_string()).unwrap();
        let mut child=std::process::Command::new("node").arg(fixture()).args(["serve"]).env("OPENCODE_SERVER_PASSWORD",&scene.password).env("FAKE_OPENCODE_STATE",&scene.state)
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let mut first=String::new();
        std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut first).unwrap();
        scene.child=Some(child);
        let adapter=OpenCodeAdapter::with_external(first[first.find("http://").unwrap()..].trim(),&scene.password);
        let items=adapter.history(scene.path(),&id);
        assert_eq!(items.last().unwrap()["text"],"prompt 449");
        assert_eq!(items.iter().filter(|item|item["kind"]=="user").count(),451);
    }

    /// OpenCode acknowledges awui's own reply with the event another client's reply sends: the card keeps the answer.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn an_answered_permission_keeps_its_answer_after_the_acknowledgement() {
        let scene=Scene::new("opencode-permission-ack");
        let chat=scene.chat(None);
        chat.send("ask");
        until(|| !chat.pending_requests().is_empty()).await;
        let request=chat.pending_requests().first().cloned().expect("a permission");
        let id=request["id"].as_str().expect("request id");
        let choice=request["options"][0].as_str().expect("an option").to_string();
        let outcome=chat.answer(id,json!({"kind":"select","value":choice}),None).expect("answer accepted");
        until(|| scene.state()["replies"].as_array().is_some_and(|all|!all.is_empty()) && chat.status()==crate::chats::Status::Idle).await;
        let row=chat.items().into_iter().find(|item|item["kind"]=="request"&&item["request"]["id"]==id).expect("the card row");
        assert_eq!(row["outcome"],json!(outcome));
    }

    /// A chat opened without awui's tools shares the server and can see the neighbour's bridges; it
    /// still gets the bare deny, so its own turns cannot reach them.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_chat_given_no_tools_is_still_denied() {
        let scene=Scene::new("opencode-untooled");
        let tooled=scene.chat(Some(tokens(1)));
        tooled.send("hello");
        until(|| scene.mcp_adds()==2).await;
        let untooled=scene.chat(None);
        untooled.send("hello");
        until(|| done_with(&untooled,"Echo: hello")).await;
        let session=untooled.session_id().unwrap().split_once(':').unwrap().1.to_string();
        until(|| !scene.permissions(&session).is_empty()).await;
        assert_eq!(scene.permissions(&session),vec![json!({"action":"awui-*","resource":"*","effect":"deny"})]);
    }

    /// An "always" answer appends a broad allow after awui's pair, and last-match-wins hands it the
    /// check: the next turn writes the pair again in front of it.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn the_pair_is_written_again_in_front_of_a_later_allow() {
        let scene=Scene::new("opencode-always");
        let chat=scene.chat(Some(tokens(1)));
        chat.send("alwaysallow please");
        let session=|| chat.session_id().map(|id|id.split_once(':').map(|pair|pair.1.to_string()).unwrap_or_default()).unwrap_or_default();
        until(|| !session().is_empty() && scene.permissions(&session()).len()==4 && chat.status()==crate::chats::Status::Idle).await;
        chat.send("hello");
        until(|| done_with(&chat,"Echo: hello")).await;
        let rules=scene.permissions(&session());
        assert_eq!(rules[0],json!({"action":"*","resource":"*","effect":"allow"}));
        assert_eq!(rules[1]["action"],json!("awui-*"));
        assert_eq!(rules[1]["effect"],json!("deny"));
        assert_eq!(rules.len(),4);
    }

    /// Its servers come off the shared one when the chat closes; the session's rules stay.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn the_servers_are_removed_on_close() {
        let scene=Scene::new("opencode-close");
        let chat=scene.chat(Some(tokens(1)));
        chat.send("hello");
        until(|| scene.mcp_adds()==2 && scene.state()["sessions"].as_object().is_some_and(|all|all.values().any(|session|session["permissions"].as_array().is_some_and(|rules|rules.len()==3)))).await;
        chat.dispose("closed");
        let removes=|| scene.state()["mcpRemoves"].as_array().map_or(0,|all|all.iter().filter_map(|add|add["server"].as_str()).collect::<std::collections::BTreeSet<_>>().len());
        until(|| removes()==2).await;
        let mut added:Vec<String>=scene.state()["mcpAdds"].as_array().unwrap().iter().filter_map(|add|add["server"].as_str().map(str::to_string)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let mut removed:Vec<String>=scene.state()["mcpRemoves"].as_array().unwrap().iter().filter_map(|add|add["server"].as_str().map(str::to_string)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        added.sort(); removed.sort();
        assert_eq!(added,removed);
    }

    /// The child died under the chat: the next turn starts another server and registers the tools
    /// again, and the chat still answers (its own sessions come back from the harness's store).
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_turn_survives_a_restarted_server() {
        let scene=Scene::spawned("opencode-restart");
        let chat=scene.chat(Some(tokens(1)));
        chat.send("hello");
        until(|| scene.mcp_adds()==2 && done_with(&chat,"Echo: hello")).await;
        let pid=scene.pid().expect("the stand-in's pid");
        let alive=|| std::process::Command::new("kill").arg("-0").arg(pid.to_string()).stderr(std::process::Stdio::null()).status().is_ok();
        let _=std::process::Command::new("kill").arg("-TERM").arg(pid.to_string()).stderr(std::process::Stdio::null()).status();
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(5);
        while alive() && std::time::Instant::now()<deadline {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        // The restarted server has no runtime set: the next turn puts the servers back.
        chat.send("hello again");
        until(|| scene.mcp_puts()>=4 && done_with(&chat,"Echo: hello again")).await;
        assert_eq!(scene.mcp_adds(),2);
        // The chat outlives this test in the registry's threads, and would keep the second child.
        chat.dispose("closed");
        scene.adapter.server.shutdown();
    }

    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn the_scripted_server_reports_a_child_and_reads_its_transcript() {
        let scene=Scene::new("opencode-live");
        let chat=scene.chat(None);
        chat.send("delegate");
        until(|| done_with(&chat,"Echo: delegate")).await;
        until(|| chat.items().iter().any(|item|item.get("subagents").and_then(|info|info.get("runs")).and_then(Value::as_array).is_some_and(|runs|runs.iter().any(|run|run.get("status")==Some(&json!("done")))))).await;
        let item = chat.items().into_iter().find(|item| item.get("subagents").and_then(|info|info.get("runs")).and_then(Value::as_array).is_some_and(|runs|!runs.is_empty())).expect("a finished delegation");
        let call_id = item["id"].as_str().unwrap().to_string();
        let run = item["subagents"]["runs"][0].clone();
        let child_id = run["id"].as_str().unwrap().to_string();
        assert_eq!(run["agent"],"explorer");
        assert_eq!(run["status"],"done");
        assert_eq!(run["output"],"Found README.md, a fake project.");
        let (_, items) = chat.subagent_transcript(&call_id, &child_id).expect("a native child session");
        assert!(items.iter().any(|item|item.get("text").and_then(Value::as_str)==Some("Found README.md, a fake project.")));
        assert!(chat.subagent_transcript(&call_id,"ses_other").is_none());
    }
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn mcp_servers_are_per_chat_scoped_and_removed(){
        let scene=Scene::new("opencode-scoped");
        let chat=scene.chat(Some(tokens(1)));
        chat.send("hello opencode");
        until(|| scene.mcp_adds()==2).await;
        // Wait for the session's own pair (the turn creates it) before closing.
        until(|| scene.state()["sessions"].as_object().is_some_and(|all|all.values().any(|session|session["permissions"].as_array().is_some_and(|rules|rules.len()==3)))).await;
        chat.dispose("closed");
        let state=scene.state();
        assert_eq!(scene.mcp_adds(),2);
        let distinct_removes:std::collections::BTreeSet<_>=state["mcpRemoves"].as_array().unwrap().iter().filter_map(|add|add["server"].as_str()).collect();
        assert_eq!(distinct_removes.len(),2);
        assert!(state["mcpAdds"].as_array().unwrap().iter().all(|entry|entry["config"]["type"]=="local"&&entry["config"]["codemode"]==false));
        let session=state["sessions"].as_object().unwrap().values().next().unwrap();assert_eq!(session["permissions"][0]["action"],"awui-*");assert!(session["permissions"][1]["effect"]=="allow");
    }

    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn an_answered_permission_from_a_handoff_reaches_the_harness_and_the_run_settles() {
        let scene=Scene::new("opencode-handoff-permission");
        let chat=scene.chat(None);
        let seed=crate::handoff::Seed { count:1, title:Some("first tool question".into()), turns:vec![crate::handoff::SeedTurn { prompt:"first tool question".into(), steps:vec![crate::handoff::SeedStep::Text { text:"Fake: all done".into(), thinking:String::new() }], images:Vec::new() }], todos:Vec::new(), summary:None };
        let (brief,_)=crate::handoff::code_brief(&seed,"Fake","alpha",None);
        chat.send(&brief);
        until(|| !chat.pending_requests().is_empty()).await;
        let request=chat.pending_requests().first().cloned().expect("form question");
        let id=request["id"].as_str().expect("request id");
        let value=request["options"].as_array().and_then(|options|options.first().and_then(Value::as_str).map(str::to_string)).unwrap_or_else(||"Spaces".into());
        chat.answer(id,json!({"kind":"select","value":value}),None).expect("answer accepted");
        until(|| chat.pending_requests().is_empty() && chat.status()==crate::chats::Status::Idle).await;
        assert_eq!(scene.state()["replies"].as_array().map_or(0,|answers|answers.len()),1);
        assert!(!scene.state()["replies"].to_string().contains("\"cancelled\":true"));
    }

    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn typed_form_fields_are_kept_until_the_native_form_is_complete() {
        let scene=Scene::new("opencode-shaped-forms");
        let (live,mut events)=scene.adapter.open(None,scene.path(),crate::types::OpenChat::default());
        live.prompt("question".into(),None);
        let request=loop {
            match events.recv().await {
                Some(HarnessEvent::Request(request)) if request.id.contains(':') => break request,
                Some(_) => {},
                None => panic!("no form event"),
            }
        };
        // The unit test's form mirrors the fields accepted by opencode-messages.ts.
        let form=json!({"id":"frm_extra","fields":[
            {"key":"pick","title":"Pick","type":"multiselect","options":[{"value":"a","label":"Alpha"}]},
            {"key":"n","title":"How many","type":"integer"}
        ]});
        assert_eq!(updates::form_value(&form["fields"][0],&json!({"kind":"select","value":"Alpha"})),Some(json!(["a"])));
        assert_eq!(updates::form_value(&form["fields"][1],&json!({"kind":"input","value":"3"})),Some(json!(3.0)));
        live.respond(&request.id,json!({"kind":"select","value":"Spaces"}));
        until(|| scene.state()["replies"].as_array().is_some_and(|replies|replies.len()==1)).await;
        assert_eq!(scene.state()["replies"][0]["answer"],json!({"q0":"Spaces"}));
    }
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn an_answered_form_reaches_the_harness_and_the_run_settles() {
        let scene=Scene::new("opencode-form-response");
        let chat=scene.chat(None);
        chat.send("question");
        until(|| !chat.pending_requests().is_empty()).await;
        let request=chat.pending_requests().first().cloned().expect("form question");
        let id=request["id"].as_str().expect("request id");
        chat.answer(id,json!({"kind":"select","value":"Spaces"}),None).expect("answer accepted");
        until(|| scene.state()["replies"].as_array().is_some_and(|answers|answers.iter().any(|answer|answer["kind"]=="form"))).await;
        until(|| chat.status()==crate::chats::Status::Idle && answered(&chat,"You chose Spaces")).await;
        assert_eq!(scene.state()["replies"].as_array().map_or(0,|answers|answers.iter().filter(|answer|answer["kind"]=="form").count()),1,"one user answer produces one native reply");
        assert_eq!(chat.items().into_iter().find(|item|item["kind"]=="request"&&item["request"]["id"]==id).and_then(|item|item["outcome"].as_str().map(str::to_string)).as_deref(),Some("Chose “Spaces”"));
    }

    /// A resumed chat opens on the stored transcript and starts in `starting`; the adapter's
    /// deferred open must settle it to `idle`, or the screen stays "Starting OpenCode" for good
    /// and a shutdown records it as interrupted work it never ran.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_deferred_resume_settles_to_idle() {
        let scene=Scene::new("opencode-deferred");
        let first=scene.chat(None);
        first.send("hello opencode");
        until(|| done_with(&first,"Echo: hello opencode")).await;
        let native=first.session_id().unwrap().split_once(':').unwrap().1.to_string();
        first.dispose("done");
        let history=scene.adapter.history(scene.path(),&native);
        assert!(!history.is_empty(),"the stored transcript seeds the deferred open");
        let resumed=scene.chats.create_with(&scene.adapter,scene.workspace(),Some(&native),history);
        until(|| resumed.status()==crate::chats::Status::Idle).await;
        assert!(answered(&resumed,"hello opencode"),"the file's transcript is still on screen");
        resumed.dispose("done");
    }

    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_linked_chat_gets_its_session_without_a_prompt() {
        let scene=Scene::new("opencode-linked");
        let chat=scene.chat(None);
        assert_eq!(chat.session_id(),None,"OpenCode makes no session for a chat nobody has written in");
        let session=chat.session_ready(std::time::Duration::from_secs(10)).await.expect("a session was asked for");
        assert!(session.starts_with("opencode:ses_"),"{session}");
        assert_eq!(chat.session_ready(std::time::Duration::ZERO).await,Some(session),"asking again makes no second session");
    }
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn the_scripted_server_answers_a_turn_through_the_chat() {
        let scene=Scene::new("opencode-turn");
        let chat=scene.chat(None);
        chat.send("hello opencode");
        until(|| done_with(&chat,"Echo: hello opencode")).await;
        assert_eq!(chat.status(),crate::chats::Status::Idle);
        assert!(chat.session_id().unwrap_or_default().starts_with("opencode:ses_"));
    }


    /// A fast turn must not finish before the event stream that reports its end is attached:
    /// the chat would stay running with no later event to settle it.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_fast_turn_waits_for_the_event_stream() {
        let scene=Scene::new_with_env("opencode-event-delay",&[("FAKE_OPENCODE_EVENT_DELAY_MS","350")]);
        let chat=scene.chat(None);
        chat.send("hello opencode");
        until(|| done_with(&chat,"Echo: hello opencode")).await;
        assert_eq!(chat.status(),crate::chats::Status::Idle);
    }


    /// The end event can be lost with the stream (a drop or restart): the reconnect asks the
    /// server whether the turn still runs and settles it from the stored reply, once.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_turn_whose_end_event_was_missed_settles_after_reconnect() {
        let scene=Scene::new_with_env("opencode-lost-end",&[("FAKE_OPENCODE_DROP_STREAM_AT","session.execution.succeeded")]);
        let chat=scene.chat(None);
        chat.send("hello opencode");
        until(|| done_with(&chat,"Echo: hello opencode")).await;
        assert_eq!(chat.status(),crate::chats::Status::Idle);
        assert_eq!(chat.items().iter().filter(|item|item.get("kind").and_then(Value::as_str)==Some("assistant")&&item.get("text").and_then(Value::as_str)==Some("Echo: hello opencode")).count(),1,"the recovered answer is not stacked twice");
    }

    /// A render call's marker line becomes the page card, live and from the stored messages, and the
    /// words are what the row keeps.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_render_call_publishes_its_page() {
        let scene=Scene::new("opencode-render");
        assert!(crate::opencode_tools::render_available());
        assert!(scene.adapter.capabilities().supports_html_render);
        let chat=scene.chat(Some(tokens(1)));
        chat.send("hello");
        until(|| scene.mcp_adds()==2 && chat.status()==crate::chats::Status::Idle).await;
        chat.send("render one");
        until(|| chat.items().iter().any(|item|item.get("htmlRender").is_some())).await;
        let page=json!({"id":"0123456789abcdef0123456789abcdef","title":"Probe page","height":240});
        let shown=chat.items().into_iter().find(|item|item.get("htmlRender").is_some()).expect("the page");
        assert_eq!(shown["htmlRender"],page);
        assert!(!shown["output"].as_str().unwrap_or("").contains("awui-html-render:"));
        // From the stored messages the page is still there.
        let native=chat.session_id().unwrap().split_once(':').unwrap().1.to_string();
        let stored=scene.adapter.history(scene.path(),&native);
        assert!(stored.iter().any(|item|item.get("htmlRender")==Some(&page)));
    }

    /// A form left pending on the session (`waitform`): a chat reopened on that session
    /// re-asks its cards, and answering the replayed card reaches the harness exactly once
    /// with the typed value kept.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_reopened_chat_replays_a_pending_form_once() {
        let scene=Scene::new("opencode-reopen-form");
        let first=scene.chat(None);
        first.send("waitform");
        until(|| done_with(&first,"Waiting for your form")).await;
        let native=first.session_id().unwrap().split_once(':').unwrap().1.to_string();
        // The chat is dropped without a stop: a dropped chat's session keeps its pending
        // form, and a reopen of the same native id re-asks its cards.
        drop(first);
        until(|| scene.state()["sessions"].as_object().is_some_and(|all|all.contains_key(&native))).await;
        let (live,mut events)=scene.adapter.open(Some(&native),scene.path(),crate::types::OpenChat::default());
        let request=loop {
            match events.recv().await {
                Some(HarnessEvent::Request(request)) if request.id.contains(':') => break request,
                Some(HarnessEvent::Settled) => panic!("the reopen settled with no form card"),
                Some(_) => {},
                None => panic!("no form event on reopen"),
            }
        };
        assert!(request.id.contains(":q0"),"the replayed card names its form: {}",request.id);
        live.respond(&request.id,json!({"kind":"select","value":"Spaces"}));
        until(|| scene.state()["replies"].as_array().is_some_and(|answers|answers.iter().any(|answer|answer["kind"]=="form"))).await;
        let replies=scene.state()["replies"].as_array().cloned().unwrap_or_default();
        assert_eq!(replies.iter().filter(|answer|answer["kind"]=="form").count(),1,"one replayed answer produces one native reply");
        assert_eq!(replies.iter().find(|answer|answer["kind"]=="form").and_then(|answer|answer["answer"].as_object()).map(|answer|answer["q0"].clone()),Some(json!("Spaces")));
    }

    /// A second open of the same session does not stack the pending form's cards twice:
    /// the first open's replay raised them, and the second sees them as raised.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_second_reopen_does_not_stack_the_pending_form_twice() {
        let scene=Scene::new("opencode-reopen-dup");
        let chat=scene.chat(None);
        chat.send("waittwice");
        until(|| done_with(&chat,"Waiting for your form")).await;
        // The form was announced twice on the stream; the duplicate guard replays one card.
        let mut raised=0usize;
        for item in chat.items() {
            if item["kind"]=="request" && item["request"]["id"].as_str().is_some_and(|id|id.contains(':')) { raised+=1; }
        }
        assert_eq!(raised,1,"a re-announced form with the same id is not asked twice");
    }

    /// A form answered in another client (`form.replied` arrives on the stream): this
    /// chat's card closes with the outcome recorded, and a later answer of the same card
    /// is not sent to the harness twice.
    #[tokio::test(flavor="multi_thread",worker_threads=4)]
    async fn a_form_replied_elsewhere_closes_the_card_and_blocks_a_second_answer() {
        let scene=Scene::new("opencode-reopen-withdraw");
        let chat=scene.chat(None);
        chat.send("question");
        until(|| !chat.pending_requests().is_empty()).await;
        let request=chat.pending_requests().first().cloned().expect("form question");
        let id=request["id"].as_str().expect("request id").to_string();
        // The harness's own reply event (its TUI, another client): the pending form is gone.
        let form_id=id.split_once(':').unwrap().0.to_string();
        scene.post(&format!("/api/session/{}/form/{form_id}",chat.session_id().unwrap().split_once(':').unwrap().1),json!({}));
        until(|| chat.pending_requests().iter().all(|pending|pending["id"].as_str()!=Some(id.as_str()))).await;
        let answered=chat.answer(&id,json!({"kind":"select","value":"Spaces"}),None);
        assert!(answered.is_err(),"a withdrawn card is refused, not answered twice");
        assert_eq!(scene.state()["replies"].as_array().map_or(0,|answers|answers.iter().filter(|answer|answer["kind"]=="form" && answer.get("cancelled").is_none()).count()),0,"no second answer went to the harness");
        let item=chat.items().into_iter().find(|item|item["kind"]=="request"&&item["request"]["id"]==id).expect("the card row");
        assert_eq!(item["outcome"],json!("answered elsewhere"));
    }
    fn seed_session(path: &std::path::Path, project: &std::path::Path, id: &str, title: &str) {
        let mut sessions = serde_json::Map::new();
        sessions.insert(id.to_string(), json!({
            "id": id, "title": title, "location": { "directory": project },
            "time": { "created": 1, "updated": 900 }, "messages": [],
        }));
        std::fs::write(path, json!({ "sessions": sessions, "replies": [] }).to_string()).unwrap();
    }

    fn slow_opencode(scratch: &std::path::Path) -> std::path::PathBuf {
        let program = scratch.join("slow-opencode");
        std::fs::write(&program, format!("#!/bin/sh\nsleep 1\nexec node '{}' \"$@\"\n", fixture().display())).unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        program
    }

    /// The cold listing answers without waiting for the server; the rows land behind it.
    #[tokio::test]
    async fn a_cold_listing_answers_at_once_and_lands_behind() {
        let scratch = crate::testing::Scratch::new("opencode-cold-list");
        let project = scratch.path.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let state = scratch.path.join("state.json");
        seed_session(&state, &project, "ses_saved", "Saved");
        let env = [("FAKE_OPENCODE_STATE".to_string(), state.to_string_lossy().into_owned())].into_iter().collect();
        let adapter = OpenCodeAdapter::with_launch(Some(&awui_core::user_config::LaunchSetting {
            command: Some(slow_opencode(&scratch.path).to_string_lossy().into_owned()), args: Vec::new(), env,
        })).with_launch_dir(&scratch.path);
        adapter.bind_state_dir(&scratch.path.join("state-dir"));
        let began = std::time::Instant::now();
        let rows = adapter.sidebar_sessions(std::slice::from_ref(&project), 10);
        assert!(rows.is_empty(), "a cold listing must not wait for the server: {rows:?}");
        assert!(began.elapsed() < std::time::Duration::from_millis(500), "cold listing took {:?}", began.elapsed());
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let rows = adapter.sidebar_sessions(std::slice::from_ref(&project), 10);
            if rows.iter().any(|row| row.native_id == "ses_saved") { break; }
            assert!(std::time::Instant::now() < end, "the background listing never landed");
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        adapter.listing.refreshed().await;
        adapter.shutdown_shared();
    }

    /// A cold listing without a Tokio runtime keeps the old synchronous answer instead of panicking.
    #[test]
    fn a_cold_listing_without_a_runtime_answers_synchronously() {
        let scratch = crate::testing::Scratch::new("opencode-no-runtime");
        let project = scratch.path.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let state = scratch.path.join("state.json");
        seed_session(&state, &project, "ses_saved", "Saved");
        let env = [("FAKE_OPENCODE_STATE".to_string(), state.to_string_lossy().into_owned())].into_iter().collect();
        let adapter = OpenCodeAdapter::with_launch(Some(&awui_core::user_config::LaunchSetting {
            command: Some(fixture().to_string_lossy().into_owned()), args: Vec::new(), env,
        })).with_launch_dir(&scratch.path);
        let rows = adapter.sidebar_sessions(std::slice::from_ref(&project), 10);
        assert!(rows.iter().any(|row| row.native_id == "ses_saved"), "rows were {rows:?}");
        adapter.shutdown_shared();
    }

    /// A restart serves the last listing at once and asks the server again behind it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_saved_listing_is_served_at_once_on_the_next_start() {
        let scratch = crate::testing::Scratch::new("opencode-saved-list");
        let project = scratch.path.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let state = scratch.path.join("state.json");
        let state_dir = scratch.path.join("state-dir");
        seed_session(&state, &project, "ses_saved", "Saved");
        let env: awui_core::user_config::EnvMap = [("FAKE_OPENCODE_STATE".to_string(), state.to_string_lossy().into_owned())].into_iter().collect();
        let program = slow_opencode(&scratch.path);
        let launched = || {
            let adapter = OpenCodeAdapter::with_launch(Some(&awui_core::user_config::LaunchSetting {
                command: Some(program.to_string_lossy().into_owned()), args: Vec::new(), env: env.clone(),
            })).with_launch_dir(&scratch.path);
            adapter.bind_state_dir(&state_dir);
            adapter
        };
        let first = launched();
        let listed = first.recent_sessions(std::slice::from_ref(&project), 10);
        assert!(listed.iter().any(|row| row.native_id == "ses_saved"), "listed {listed:?}");
        assert!(first.listing.saved_file().is_file(), "the listing was not saved");
        first.shutdown_shared();
        drop(first);
        // The same launch, now failing: only the saved rows can answer.
        std::fs::write(&program, "#!/bin/sh\nexit 1\n").unwrap();
        let restarted = launched();
        let served = restarted.sidebar_sessions(std::slice::from_ref(&project), 10);
        let ids: Vec<&str> = served.iter().map(|row| row.native_id.as_str()).collect();
        assert_eq!(ids, ["ses_saved"], "a restart serves the saved rows: {served:?}");
        restarted.listing.refreshed().await;
        assert_eq!(restarted.sidebar_sessions(std::slice::from_ref(&project), 10), served);
    }

    /// A failed refresh keeps the rows a person can still open instead of wiping them.
    #[tokio::test]
    async fn a_failed_refresh_keeps_the_kept_rows() {
        let scratch = crate::testing::Scratch::new("opencode-failed-relist");
        let adapter = OpenCodeAdapter::with_launch(Some(&awui_core::user_config::LaunchSetting {
            command: Some(scratch.path.join("awui-no-such-opencode").to_string_lossy().into_owned()),
            args: Vec::new(), env: Default::default(),
        })).with_launch_dir(&scratch.path);
        let old = SessionRow { native_id: "old".into(), title: "Old".into(), cwd: Some(scratch.path.to_string_lossy().into()), updated_at: None };
        let long_ago = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(300)).unwrap();
        adapter.listing.keep(vec![old.clone()], Some(long_ago));
        assert_eq!(adapter.recent_sessions(std::slice::from_ref(&scratch.path), 10), vec![old]);
        assert!(adapter.listing.asked().unwrap().elapsed() < std::time::Duration::from_secs(1), "a failed ask must back the next one off");
    }

    /// A saved listing past the byte bound is ignored whole, never read into memory.
    #[tokio::test]
    async fn an_oversized_saved_listing_is_ignored_whole() {
        let scratch = crate::testing::Scratch::new("opencode-big-cache");
        let state_dir = scratch.path.join("state-dir");
        let adapter = OpenCodeAdapter::with_launch(Some(&awui_core::user_config::LaunchSetting {
            command: Some(scratch.path.join("awui-no-such-opencode").to_string_lossy().into_owned()),
            args: Vec::new(), env: Default::default(),
        })).with_launch_dir(&scratch.path);
        adapter.bind_state_dir(&state_dir);
        let file = adapter.listing.saved_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::File::create(&file).unwrap().set_len(crate::listing_cache::LISTING_BYTES + 1).unwrap();
        assert!(crate::listing_cache::restore_listing(Some(&file)).is_none());
        assert!(adapter.sidebar_sessions(std::slice::from_ref(&scratch.path), 10).is_empty());
        adapter.listing.refreshed().await;
        assert!(adapter.sidebar_sessions(std::slice::from_ref(&scratch.path), 10).is_empty());
    }
}
