//! The embeddable awui server: resolved configuration in, a bound loopback or
//! LAN listener out. Signals, environment mutation, and process exit belong to
//! the executable or the native shell that owns this handle.
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use awui_core::config::{BindHost, EXIT_CONFIG, Env, ServerConfig};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::state::write_json;
use awui_core::user_config::ReadUserConfig;
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::types::{Adapter,Capabilities,HarnessStatus};
use awui_http::app::{AppOptions, build_app, load_or_create_secret, login_password};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::terminal::Terminals;
use awui_proto::desktop::{parse_endpoint, parse_health};
use serde::{Deserialize, Serialize};
mod registry;
#[doc(hidden)]
pub use registry::adapters as registry_adapters_for_test;
/// The release version, baked from package.json at build time.
pub const VERSION: &str = match option_env!("AWUI_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// Startup or serving failed. The executable chooses the corresponding exit status.
#[derive(Debug)]
pub struct ServeError {
    message: String,
    code: u8,
}

impl ServeError {
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: 1 }
    }

    fn config(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: EXIT_CONFIG as u8 }
    }

    /// The standalone executable's exit status; embedding shells normally report the error instead.
    pub fn exit_code(&self) -> u8 { self.code }
}

impl std::fmt::Display for ServeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) }
}

impl std::error::Error for ServeError {}

/// How long a stop waits for the requests under way. The reference drops every socket at once; this lets a short
/// answer finish, and a long one (a tool call waiting on another chat) not hold a restart.
const DRAIN: Duration = Duration::from_secs(2);

/// Resolves once the server is told to stop, or its handle is gone.
async fn stopped(mut stop: tokio::sync::watch::Receiver<bool>) {
    while !*stop.borrow() {
        if stop.changed().await.is_err() { return }
    }
}

/// Event streams never end on their own, so one open tab held every stop for its whole deadline: they end with the
/// server instead, and their clients reconnect as they do after any dropped stream.
async fn end_streams_on_stop(axum::extract::State(stop): axum::extract::State<tokio::sync::watch::Receiver<bool>>, response: axum::response::Response) -> axum::response::Response {
    let streams = response.headers().get(axum::http::header::CONTENT_TYPE).and_then(|value| value.to_str().ok()).is_some_and(|value| value.starts_with("text/event-stream"));
    if !streams { return response }
    response.map(|body| axum::body::Body::from_stream(futures::StreamExt::take_until(body.into_data_stream(), Box::pin(stopped(stop)))))
}

/// A running listener. Its future ends after graceful shutdown or a serving error.
/// Dropping it requests shutdown; await it to wait for cleanup and server.json removal.
pub struct Server {
    address: SocketAddr,
    app_state: awui_http::app::AppState,
    stop: tokio::sync::watch::Sender<bool>,
    task: Option<tokio::task::JoinHandle<Result<(), ServeError>>>,
}

impl Server {
    /// The actual socket address, including the OS-assigned port when configured with port zero.
    pub fn local_addr(&self) -> SocketAddr { self.address }

    /// The process's state, for embedders and in-process fixtures; no extra HTTP authority is implied.
    pub fn app_state(&self) -> &awui_http::app::AppState { &self.app_state }

    /// Ask the listener to drain existing requests. This never terminates the process.
    pub fn shutdown(&self) { self.stop.send_replace(true); }
}

impl Future for Server {
    type Output = Result<(), ServeError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let task = self.task.as_mut().expect("a server future cannot finish twice");
        Pin::new(task).poll(cx).map(|result| result.unwrap_or_else(|error| Err(ServeError::new(format!("awui: server task stopped: {error}")))))
    }
}

impl Drop for Server {
    fn drop(&mut self) { self.shutdown(); }
}

/// Build and bind one awui server, then return its owning future. Port zero means
/// an OS-assigned port. Its concrete port is published to the router, server.json,
/// and this handle before this function returns.
pub async fn serve(mut config: ServerConfig, settings: Option<ReadUserConfig>, env: Env) -> Result<Server, ServeError> {
    // Bind first: the port selects the cookie name, so zero must become the actual port
    // before Security is built. An ownership error drops this listener with the error.
    let listener = tokio::net::TcpListener::bind((config.host.as_str(), config.port)).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::AddrInUse {
            ServeError::new(format!("awui: port {} on 127.0.0.1 is already in use. Stop the other process or set PORT.", config.port))
        } else {
            ServeError::new(format!("awui: cannot listen: {error}"))
        }
    })?;
    let address = listener.local_addr().map_err(|error| ServeError::new(format!("awui: cannot read the listening address: {error}")))?;
    config.port = address.port();
    prepare_state_dir(&config.state_dir).await.map_err(|error| ServeError::new(format!("awui: cannot use the state folder {}: {error}", config.state_dir.display())))?;
    // The owner must live inside the spawned future, not just until the listener is returned.
    let owner_lock = take_owner_lock(&config.state_dir).await.map_err(|message| ServeError::new(format!("awui: {message}")))?;
    if let Some(owner) = owner_exists(&config.state_dir, config.port).await {
        return Err(ServeError::new(format!("awui: an awui server already owns this state folder: {owner}. Stop it, or use another --state-dir or AWUI_STATE_DIR; two servers must not write the same session files.")));
    }
    // A deployment that names its agents in the environment has made setup's choice already.
    if env.get("AWUI_HARNESSES").is_none() { awui_core::setup::mark_first_run(&config.state_dir, config.config_dir.as_deref()); }
    // The lock is ours, so no other server is halfway through a write here.
    awui_core::state::remove_stale_temporaries(&config.state_dir).await;
    let secret = load_or_create_secret(&config.state_dir).await.map_err(|error| ServeError::new(format!("awui: cannot use the state folder's cookie secret: {error}")))?;
    // The environment is data for Settings and configuration, not a process-wide operation.
    // In particular, an embedded shell must not lose AUTH_PASSWORD or its signal policy.
    let startup_env = env;
    let password = login_password(&config, &secret).map_err(|error| {
        if config.host.is_lan() || !config.allowed_hosts.is_empty() {
            eprintln!("awui: host 0.0.0.0 and allowed_hosts need a login for other devices (auth.username and auth.password in config.yml, or `npm run set-password`); refusing to start.");
        }
        ServeError::config(format!("awui: {error}"))
    })?;
    if password.is_some() && (config.host.is_lan() || !config.allowed_hosts.is_empty()) {
        println!("  other devices sign in as \"{}\"", password.as_ref().map(|p| p.username()).unwrap_or(""));
    }

    // The folders a chat may work in, resolved once: a replaced root is refused by every route.
    let (workspaces, warnings) = Workspaces::create(&config.workspace_roots, config.home.clone()).await;
    for warning in &warnings {
        eprintln!("awui: {warning}");
    }
    if workspaces.root_list().is_empty() {
        return Err(ServeError::config("awui: no usable WORKSPACE_ROOTS"));
    }

    // One fake per id for the suite; real built-ins and instances share this construction path.
    let (adapters, harness_ids) = registry::adapters(&config, &startup_env);
    materialize_extensions(&config.state_dir);
    for adapter in &adapters { adapter.bind_state_dir(&config.state_dir); }
    let status_identity = harness_status_identity(&config, &harness_ids, &startup_env);
    let saved_harnesses = load_harness_status_cache(&config.state_dir, &harness_ids, &status_identity).await;
    let has_saved_harnesses = saved_harnesses.is_some();
    let harnesses = saved_harnesses.unwrap_or_else(|| provisional_harness_rows(&harness_ids, &adapters));
    let fallback_harnesses = harnesses.clone();
    let mut chats = Chats::new();
    chats.checkpoint_service = Some(Arc::new(awui_harness::checkpoints::CheckpointRoot::new(config.state_dir.join("checkpoints"))));
    let chats = Arc::new(chats);
    chats.set_self();
    let terminals = Arc::new(Terminals::new());
    let invites = InviteStore::open(Some(invites_file_of(&config.state_dir)));
    let boards = Board::open(Some(config.state_dir.join("boards.json")));
    let prompts = SavedPrompts::open(Some(config.state_dir.join("saved-prompts.json")));
    let web = web_assets();
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|message: &str| eprintln!("awui: {message}"));
    let tool_runner = || awui_core::github::Runner::new(std::env::var("GH_BIN").unwrap_or_else(|_| "gh".to_string()), std::env::var("GIT_BIN").unwrap_or_else(|_| "git".to_string()));
    let endpoint_file = config.state_dir.join(awui_proto::desktop::ENDPOINT_FILE);
    let mut options = AppOptions {
        config: config.clone(),
        web: web.clone(),
        secret,
        password,
        user_config: settings,
        env: startup_env,
        version: VERSION.to_string(),
        terminals,
        workspaces: Arc::new(workspaces),
        chats: chats.clone(),
        harnesses,
        adapters: adapters.clone(),
        github: tool_runner(),
        trees: Arc::new(awui_core::worktrees::ManagedWorktrees::new(tool_runner())),
        stacks: Arc::new(awui_core::stacks::PrStacks::open(tool_runner(), &config.state_dir.join("pr-stacks.json"))),
        orchestration: None,
        log,
        normalizer_transport: Arc::new(awui_http::normalizer::UreqTransport),
    };
    let service_settings = options.config.config_dir.clone();
    let service_settings = move || {
        let read = awui_core::user_config::read_user_config(service_settings.as_deref()).ok().flatten();
        let config = read.as_ref().map(|read|&read.config);
        (awui_core::user_config::orchestration_limits(config),
         config.and_then(|config|config.orchestration.as_ref()).map(|orch|orch.delegation_roles()).unwrap_or_default())
    };
    options.orchestration = Some(awui_http::orchestration::OrchestrationService::open(options.chats.clone(), options.adapters.clone(), &config.state_dir, address.port(), std::sync::Arc::new(service_settings), options.log.clone()).await.map_err(|error|ServeError::new(format!("awui: orchestration could not start: {error}")))?);
    let (router, app_state) = build_app(options, invites, boards, prompts);
    // Routes that decide availability wait for the probe's accurate rows unless a saved
    // status row already answers them; the listener never waits for the probe.
    if !has_saved_harnesses { app_state.begin_harness_refresh(); }
    // Warm the saved-session listing off the startup path: the first sidebar request then
    // meets warm folds instead of paying the cold parse of every harness store.
    awui_http::app::warm_session_listings(&app_state);
    // Arm linked computers only after the router owns AppState; absent config keeps the socket closed.
    if let Some(settings)=awui_http::computers::LinkSettings::resolve(app_state.user_config().as_ref().map(|read|&read.config)).await.map_err(ServeError::new)? {
        let computers=awui_http::computers::Computers::open(app_state.clone(),settings).map_err(ServeError::new)?;
        computers.start().await.map_err(ServeError::new)?;
        if let Some(service)=app_state.orchestration(){service.attach_computers(&computers);}
        app_state.set_computers(computers).map_err(ServeError::new)?;
    }
    let endpoint = serde_json::json!({
        "port": address.port(),
        "host": config.host.as_str(),
        "pid": std::process::id(),
        "version": VERSION,
        "startedAt": iso_now(),
    });
    if let Err(error) = write_json(&endpoint_file, &endpoint).await {
        eprintln!("awui: cannot write {}: {error}", endpoint_file.display());
    }
    println!("awui {VERSION} listening on http://{}:{}", config.host.as_str(), address.port());
    println!("Local: http://127.0.0.1:{}/ (no sign-in on this machine)", address.port());
    if config.host == BindHost::Lan {
        for ip in awui_http::network::sample_lan_hosts().1 {
            println!("LAN:   http://{ip}:{}/", address.port());
        }
    }
    for host in &config.allowed_hosts {
        println!("Serve: https://{host}/");
    }
    if config.host == BindHost::Lan {
        println!("  warning: LAN access is plain HTTP; the password and chats are not encrypted on the network. Prefer Tailscale.");
    }
    match &web.disk_dir {
        Some(dir) if !dir.join("index.html").is_file() => println!("  (no built UI found; run `npm run build`, or use `npm run dev`)"),
        None => println!("  (no built UI on disk; serving the copy this binary carries)"),
        _ => {}
    }

    // Probe each harness's own CLI behind the listener, never before it. Routes that
    // decide availability wait for the probe's accurate rows unless a saved status
    // answered them; the listener is already up.
    let probe_state = app_state.clone();
    let probe_ids = harness_ids.clone();
    let probe_adapters = adapters.clone();
    let status_cache_dir = config.state_dir.clone();
    let spawned = std::thread::Builder::new().name("awui-harness-probe".to_string()).spawn(move || {
        let rows = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            harness_rows(&probe_ids, &probe_adapters, PROBE_PATIENCE, |rows| if !has_saved_harnesses { probe_state.set_harnesses(rows) })
        })) {
            Ok(rows) => {
                save_harness_status_cache(&status_cache_dir, &rows, &status_identity);
                rows
            }
            // Keep the rows already shown (saved or provisional) and leave the saved file untouched.
            Err(_) => fallback_harnesses,
        };
        probe_state.set_harnesses(rows);
    });
    if spawned.is_err() { app_state.set_harnesses(app_state.harnesses()); }

    let scheduled_state = app_state.clone();
    let scheduled = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(30));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let now = now_ms();
            awui_http::runtime_runs::start_due(&scheduled_state, now).await;
            awui_http::runtime_runs::start_due_heartbeats(&scheduled_state, now).await;
        }
    });
    let pressure = app_state.pressure().clone();
    let sampler = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(15));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            pressure.push(awui_core::pressure::read(), now_ms());
        }
    });
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let drain_watch = stopping.clone();
    let router = router.layer(axum::middleware::map_response_with_state(stopping.clone(), end_streams_on_stop));
    let task_app_state=app_state.clone();
    let task = tokio::spawn(async move {
        let _owner_lock = owner_lock;
        // The drain is bounded: a request that never answers would otherwise hold
        // the stop until systemd's SIGKILL, with `Restart=always` deactivated
        // until then. On deadline the serve future is dropped, taking its
        // connections with it.
        let mut serve_task = tokio::spawn(async move {
            axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
                .with_graceful_shutdown(stopped(stopping))
                .await
        });
        let joined = tokio::select! {
            r = &mut serve_task => r,
            _ = stopped(drain_watch) => {
                tokio::select! {
                    r = &mut serve_task => r,
                    _ = tokio::time::sleep(DRAIN) => {
                        println!("awui: shutdown hit its deadline; forcing drain");
                        serve_task.abort();
                        Ok(Ok(()))
                    }
                }
            }
        };
        let result = joined.unwrap_or_else(|_| Ok(()));
        sampler.abort();
        scheduled.abort();
        // End remote subscriptions before removing the HTTP endpoint or session state.
        // Every project shell is hung up now, so its armed grace kill runs beside
        // the rest of teardown; drain below waits that grace out (bounded).
        task_app_state.terminals().shutdown();
        task_app_state.capture_queue().dispose();
        task_app_state.web_tools().dispose();
        // Preserve the person's interrupted intent before this process loses its
        // harness children. No harness is opened here; the next explicit open decides.
        awui_http::resume_intents::record_shutdown(&task_app_state,now_ms() as f64);
        // Stop admission, then dispose chats on blocking workers so their owned process groups
        // drain concurrently. The shared OpenCode server and web tools go after.
        let chats: Vec<_> = task_app_state.chats().list();
        let state_for_chats = task_app_state.clone();
        let dispose_chats = async move {
            let handles: Vec<_> = chats.into_iter().map(|chat| {
                let chats = state_for_chats.chats().clone();
                tokio::task::spawn_blocking(move || {
                    chat.dispose("Server shutting down");
                    chats.remove(&chat.chat_id);
                })
            }).collect();
            for handle in handles { let _ = handle.await; }
            shutdown_adapters(&state_for_chats);
        };
        let teardown = async {
            dispose_chats.await;
            if let Some(computers) = task_app_state.computers() { computers.drain().await; }
            // A shell that ignored the hang-up still gets its SIGKILL: wait out the
            // grace, never a hung timer, before the process leaves.
            task_app_state.terminals().drain().await;
        };
        if tokio::time::timeout(std::time::Duration::from_secs(5), teardown).await.is_err() {
            println!("awui: shutdown teardown hit its deadline; forcing exit");
        }
        // A stopped server leaves no endpoint for a client to attach to.
        let _ = tokio::fs::remove_file(&endpoint_file).await;
        println!("awui: stopped");
        result.map_err(|error| ServeError::new(format!("awui: server stopped: {error}")))
    });
    Ok(Server { address, app_state, stop, task: Some(task) })
}

/// Release owned shared harness processes (the OpenCode server's child) before the process exits.
fn shutdown_adapters(state: &awui_http::app::AppState) {
    for adapter in state.adapters() { adapter.shutdown_shared(); }
}

async fn prepare_state_dir(dir: &Path) -> std::io::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    awui_core::state::set_dir_private(dir).await;
    Ok(())
}

/// The process that already owns this state folder, when one answers: a live
/// server must not be joined by a second writer of the same session files.
async fn owner_exists(state_dir: &Path, port: u16) -> Option<String> {
    let body = tokio::fs::read_to_string(state_dir.join(awui_proto::desktop::ENDPOINT_FILE)).await.ok()?;
    let endpoint = parse_endpoint(&body)?;
    let pid = endpoint.pid;
    // Its own record names it: ask the port who it is (a stale file after a crash says nothing).
    let healthy = probe_health(endpoint.port).await.is_some();
    if !healthy {
        return None;
    }
    if endpoint.port == port {
        Some(format!("port {port} (pid {pid})"))
    } else {
        Some(format!("port {} (pid {pid})", endpoint.port))
    }
}

/// The state folder's owner lock (`owner.lock`, held for this server's life).
async fn take_owner_lock(state_dir: &Path) -> Result<std::fs::File, String> {
    let file = state_dir.join("owner.lock");
    let open = || std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&file);
    let handle = open().map_err(|error| format!("cannot open {}: {error}", file.display()))?;
    if handle.try_lock().is_err() {
        return Err("an awui server already owns this state folder (another process holds its lock). Stop it, or use another --state-dir or AWUI_STATE_DIR".to_string());
    }
    Ok(handle)
}

/// One `/api/health` request on this machine, bounded so a stale record never delays startup.
async fn probe_health(port: u16) -> Option<String> {
    tokio::time::timeout(Duration::from_millis(400), async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        stream.write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nAccept: application/json\r\n\r\n").await.ok()?;
        let mut out = Vec::new();
        stream.read_to_end(&mut out).await.ok()?;
        let text = String::from_utf8_lossy(&out).to_string();
        let body = text.split("\r\n\r\n").nth(1)?.to_string();
        parse_health(&body).map(|health| health.build)
    }).await.ok().flatten()
}

/// A display name for a built-in harness this binary does not run yet.
fn display_name_of(id: &str) -> &'static str {
    match id {
        "pi" => "Pi",
        "omp" => "omp",
        "hermes" => "Hermes",
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        "grok" => "Grok Build",
        "dsh" => "DeepSeek Harness",
        "awui" => "Awui",
        _ => "Agent",
    }
}

/// The reference's accent palette, one per harness in order.
const HARNESS_ACCENTS: [&str; 7] = ["link", "thinking", "orange", "info", "rare", "brown", "ok"];

fn styled_harness_row(mut status: HarnessStatus, adapter: &Arc<dyn Adapter>, index: usize) -> HarnessStatus {
    status.display_name = match adapter.id() {
        "fake" => "Fake".to_string(),
        "fake-b" => "Fake B".to_string(),
        _ => adapter.display_name().to_string(),
    };
    status.accent = HARNESS_ACCENTS[index % HARNESS_ACCENTS.len()].to_string();
    status
}

fn unported_harness_row(id: &str, index: usize) -> HarnessStatus {
    HarnessStatus {
        id: id.to_string(),
        display_name: display_name_of(id).to_string(),
        base_id: awui_core::user_config::instance_base_of(id).map(str::to_string),
        available: false,
        version: None,
        version_detail: None,
        reason: Some("This harness is not ported to the Rust server yet".to_string()),
        warnings: Vec::new(),
        capabilities: Capabilities::default(),
        overrides: serde_json::Map::new(),
        accent: HARNESS_ACCENTS[index % HARNESS_ACCENTS.len()].to_string(),
    }
}

/// Cheap rows for startup before any harness CLI has been probed.
fn provisional_harness_rows(ids: &[String], adapters: &[Arc<dyn Adapter>]) -> Vec<HarnessStatus> {
    ids.iter().enumerate().map(|(index, id)| {
        match adapters.iter().find(|adapter| adapter.id() == id.as_str()) {
            Some(adapter) => styled_harness_row(adapter.provisional_status(), adapter, index),
            None => unported_harness_row(id, index),
        }
    }).collect()
}

/// How long a page that has nothing saved to show waits for every harness's own answer.
const PROBE_PATIENCE: Duration = Duration::from_secs(3);

/// The harness rows in the person's configured order, each asked of its own CLI on a thread of its own; the caller runs
/// this behind the listener. A CLI can take a minute over its first `--version` on a new account (Hermes installs itself
/// then), and no page should wait for that: when some are still silent after `patience`, `early` gets the rows so far,
/// with those harnesses as they look before anybody asked. The rows returned are everybody's own answers.
fn harness_rows(ids: &[String], adapters: &[Arc<dyn Adapter>], patience: Duration, early: impl FnOnce(Vec<HarnessStatus>)) -> Vec<HarnessStatus> {
    let probes: Vec<Option<&Arc<dyn Adapter>>> = ids.iter().map(|id| adapters.iter().find(|adapter| adapter.id() == id.as_str())).collect();
    let rows = |answers: &[Option<HarnessStatus>]| -> Vec<HarnessStatus> {
        ids.iter().enumerate().map(|(index, id)| match probes[index] {
            Some(adapter) => styled_harness_row(answers[index].clone().unwrap_or_else(|| adapter.provisional_status()), adapter, index),
            None => unported_harness_row(id, index),
        }).collect()
    };
    let mut answers: Vec<Option<HarnessStatus>> = vec![None; ids.len()];
    let (send, answered) = std::sync::mpsc::channel();
    for (index, adapter) in probes.iter().enumerate().filter_map(|(index, probe)| probe.map(|adapter| (index, adapter))) {
        let (asked, send) = (adapter.clone(), send.clone());
        let spawned = std::thread::Builder::new().spawn(move || { let _ = send.send((index, asked.discover())); });
        if spawned.is_err() { answers[index] = Some(adapter.discover()); }
    }
    // The channel closes when the last probe has answered, or panicked.
    drop(send);
    let deadline = std::time::Instant::now() + patience;
    loop {
        match answered.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok((index, status)) => answers[index] = Some(status),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                early(rows(&answers));
                for (index, status) in answered.iter() { answers[index] = Some(status); }
                break;
            }
        }
    }
    // One whose probe panicked is asked once more here, where a second panic is the caller's to catch.
    for (answer, probe) in answers.iter_mut().zip(&probes) { if answer.is_none() { *answer = probe.map(|adapter| adapter.discover()); } }
    rows(&answers)
}


/// The persisted status rows give a restart its existing harness list at once while
/// the CLI probes refresh them behind the first page. Versioned, bounded and named after
/// the launches it describes, so a malformed, stale-shaped or oversized file, or one from
/// before config.yml named another command or account, falls back to waiting for the probe.
const HARNESS_STATUS_CACHE_FILE: &str = "harness-status.json";
const HARNESS_STATUS_CACHE_VERSION: u32 = 2;
const HARNESS_STATUS_CACHE_MAX_BYTES: u64 = 256 * 1024;
const HARNESS_STATUS_CACHE_MAX_ROWS: usize = 64;

#[derive(Serialize, Deserialize)]
struct HarnessStatusCache { version: u32, identity: String, rows: Vec<HarnessStatus> }

/// What the saved rows were probed from: this awui, and each harness's name and launch (`user_config::launch_identity`,
/// so no credential). A command replaced at the same path is the one change it cannot see; the probe corrects that.
fn harness_status_identity(config: &ServerConfig, ids: &[String], env: &Env) -> String {
    let launches: Vec<_> = ids.iter().map(|id| {
        let instance = config.instances.iter().find(|instance| &instance.id == id);
        let base = instance.map_or(id.as_str(), |instance| instance.of.as_str());
        let launch = config.launch.iter().find(|(name, _)| name == id).map(|(_, launch)| launch);
        let agent = config.acp_agents.iter().find(|agent| &agent.id == id);
        // Where neither names a command, the harness's own variable (CLAUDE_BIN) picks its binary.
        let command = launch.and_then(|launch| launch.command.clone()).or_else(|| agent.map(|agent| agent.command.clone()))
            .or_else(|| env.get(&format!("{}_BIN", base.to_uppercase())).map(str::to_string)).unwrap_or_default();
        let (args, vars) = launch.map(|launch| (launch.args.clone(), launch.env.0.clone())).or_else(|| agent.map(|agent| (agent.args.clone(), agent.env.clone()))).unwrap_or_default();
        let named = instance.map(|instance| instance.name.clone()).or_else(|| agent.and_then(|agent| agent.name.clone()));
        serde_json::json!([id, base, named, awui_core::user_config::launch_identity(&command, &args, &vars, |name| env.get(name).map(str::to_string))])
    }).collect();
    awui_core::user_config::launch_identity(VERSION, &[serde_json::json!(launches).to_string()], &[], |_| None)
}

async fn load_harness_status_cache(state_dir: &Path, ids: &[String], identity: &str) -> Option<Vec<HarnessStatus>> {
    use tokio::io::AsyncReadExt as _;
    let path = state_dir.join(HARNESS_STATUS_CACHE_FILE);
    let metadata = tokio::fs::metadata(&path).await.ok()?;
    if !metadata.is_file() || metadata.len() > HARNESS_STATUS_CACHE_MAX_BYTES { return None; }
    let file = tokio::fs::File::open(&path).await.ok()?;
    let mut bytes = Vec::new();
    file.take(HARNESS_STATUS_CACHE_MAX_BYTES + 1).read_to_end(&mut bytes).await.ok()?;
    if bytes.len() as u64 > HARNESS_STATUS_CACHE_MAX_BYTES { return None; }
    let text = String::from_utf8(bytes).ok()?;
    let cache: HarnessStatusCache = serde_json::from_str(&text).ok()?;
    if cache.version != HARNESS_STATUS_CACHE_VERSION || cache.identity != identity || cache.rows.len() != ids.len() || cache.rows.len() > HARNESS_STATUS_CACHE_MAX_ROWS { return None; }
    if !cache.rows.iter().zip(ids).all(|(row, id)| row.id.as_str() == id.as_str()) { return None; }
    Some(cache.rows)
}

fn save_harness_status_cache(state_dir: &Path, rows: &[HarnessStatus], identity: &str) {
    if rows.len() > HARNESS_STATUS_CACHE_MAX_ROWS { return; }
    let cache = HarnessStatusCache { version: HARNESS_STATUS_CACHE_VERSION, identity: identity.to_string(), rows: rows.to_vec() };
    let Ok(bytes) = serde_json::to_vec(&cache) else { return; };
    if bytes.len() as u64 > HARNESS_STATUS_CACHE_MAX_BYTES {
        eprintln!("awui: harness status cache is too large; keeping the previous file");
        return;
    }
    let file = state_dir.join(HARNESS_STATUS_CACHE_FILE);
    if let Err(error) = awui_core::state::write_json_sync(&file, &cache) {
        eprintln!("awui: could not save harness status: {error}");
    }
}

/// Write this binary's extension sources into the state folder, where Pi and omp load them from. A copy that differs
/// is an older awui's: kept, it would run last month's extension against today's server. (An extension of one's own
/// goes in `AWUI_EXTENSIONS_DIR`, which is never written.)
fn materialize_extensions(state_dir: &Path) {
    let dir = state_dir.join("extensions");
    let _ = std::fs::create_dir_all(&dir);
    for (name,bytes) in embedded_extensions::EMBEDDED_EXTENSIONS {
        let target = dir.join(name);
        if std::fs::read(&target).is_ok_and(|current| current == *bytes) { continue }
        // Renamed into place, so a chat starting now never loads half a file; 0600 keeps it private.
        let partial = dir.join(format!("{name}.{}.tmp",std::process::id()));
        let written = (|| {
            use std::io::Write as _;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)] std::os::unix::fs::OpenOptionsExt::mode(&mut options,0o600);
            options.open(&partial)?.write_all(bytes)?;
            std::fs::rename(&partial,&target)
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_file(&partial);
            eprintln!("awui: could not update {}: {error}",target.display());
        }
    }
}

mod embedded_extensions {
    include!(concat!(env!("OUT_DIR"), "/extensions_embed.rs"));
}

/// The web bundle: `AWUI_WEB_DIR`, else a `dist/web` folder in the working directory
/// with a built shell, else the copy this binary carries.
fn web_assets() -> WebAssets {
    let disk = std::env::var_os("AWUI_WEB_DIR").map(PathBuf::from).filter(|dir| dir.join("index.html").is_file()).or_else(|| {
        let dir = PathBuf::from("dist").join("web");
        dir.join("index.html").is_file().then_some(dir)
    });
    let embedded = embedded::EMBEDDED_WEB.to_vec();
    WebAssets { disk_dir: disk, embedded }
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/web_embed.rs"));
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// An ISO-8601 timestamp, as the TypeScript server's `startedAt` writes it.
fn iso_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let time = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z", time / 3600, (time % 3600) / 60, time % 60)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_extension_in_the_state_folder_is_replaced_at_start() {
        let state = std::env::temp_dir().join(format!("awui-extensions-{}",std::process::id()));
        std::fs::create_dir_all(state.join("extensions")).unwrap();
        std::fs::write(state.join("extensions/render-html.ts"),"// last month's").unwrap();
        materialize_extensions(&state);
        assert!(state.join("extensions/acp-flow.mjs").is_file(),"DSH's live text needs its plugin in a downloaded awui");
        for (name,bytes) in embedded_extensions::EMBEDDED_EXTENSIONS {
            assert_eq!(std::fs::read(state.join("extensions").join(name)).unwrap(),*bytes,"{name}");
        }
        assert_eq!(std::fs::read_dir(state.join("extensions")).unwrap().count(),embedded_extensions::EMBEDDED_EXTENSIONS.len(),"no partial file is left");
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn iso_timestamps_read_as_utc() {
        assert_eq!(iso_now().len(), 24);
        assert!(iso_now().ends_with('Z'));
    }
}
