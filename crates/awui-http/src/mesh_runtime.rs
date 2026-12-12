//! The running server's real awui-mesh/1 same-UID attach service.
//! Only the short forced-command prologue precedes the ordinary signed handshake.
//! The runtime follows config.yml and owns its listener and link tasks. TLS and the CLI stay outside;
//! the prologue, the socket path and the client halves live in awui-mesh's attach module, which
//! `awui peer serve-stdio` shares, and are re-exported here so this module's API is unchanged.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use awui_mesh::attach::read_prologue;
use awui_mesh::identity::Identity;
use awui_mesh::serve::{Hook, MeshService, Settings, serve_link_forced};
use awui_mesh::store::PinBook;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;

use tokio::task::JoinSet;

use crate::app::AppState;

pub use awui_mesh::attach::{ATTACH_PREFIX, MAX_PROLOGUE_BYTES, StdioAttachment, serve_stdio, serve_stdio_timeout, socket_path};

#[derive(Default)]
struct ListenerState {
    /// A failed start remains in this slot until an off/on edge, so logs do not repeat every poll.
    close: Option<watch::Sender<bool>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

struct RuntimeShared {
    state: AppState,
    path: PathBuf,
    identity: tokio::sync::OnceCell<Arc<Identity>>,
    listener: tokio::sync::Mutex<Option<ListenerState>>,
    links: tokio::sync::Mutex<JoinSet<String>>,
    reconciling: tokio::sync::Mutex<()>,
    stopped: AtomicBool,
}

/// An attach transport follows the effective mesh switch for the real app's lifetime.
/// The shared side is refresh-only; the owner in awui-serve is the only stopper.

pub struct MeshRuntime {
    shared: Arc<RuntimeShared>,
    stopping: watch::Sender<bool>,
    task: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

fn effective_mesh(state: &AppState) -> Result<Option<awui_mesh::config::MeshFileConfig>, String> {
    let read = crate::mesh_config::read_user_config(state.config().config_dir.as_deref()).map_err(|error| error.to_string())?;
    let Some(read) = read else { return Ok(None) };
    crate::mesh_config::resolve_mesh(&read).map_err(|error| error.to_string())
}

fn settings_hook(state_dir: PathBuf, config_dir: Option<PathBuf>) -> Hook {
    // AppState::user_config falls back to startup settings on malformed YAML. Never serve
    // the previous mesh authorization then: this direct read keeps a broken file mesh-off.
    Arc::new(move || {
        let read = crate::mesh_config::read_user_config(config_dir.as_deref()).map_err(|error| error.to_string())?;
        let mesh = read.as_ref().map(crate::mesh_config::resolve_mesh).transpose().map_err(|error| error.to_string())?.flatten();
        let settings = mesh.filter(|mesh| mesh.enabled == Some(true)).map_or_else(|| awui_mesh::config::MeshFileConfig::default().effective(), |mesh| mesh.effective());
        Ok(Settings { settings, pins: PinBook::new(state_dir.join("mesh").join("pins.json")), peers_file: state_dir.join("mesh").join("peers.json") })
    })
}

impl MeshRuntime {
    /// Construct the actual runtime after the router's real AppState and Chats are ready.
    pub async fn start(state: AppState) -> Self {
        let (socket, runtime_dir) = state.mesh_socket_environment();
        let path = socket_path(socket.as_deref(), runtime_dir.as_deref(), &state.config().state_dir);
        let shared = Arc::new(RuntimeShared {
            state, path, identity: tokio::sync::OnceCell::new(),
            listener: tokio::sync::Mutex::new(None), links: tokio::sync::Mutex::new(JoinSet::new()),
            reconciling: tokio::sync::Mutex::new(()), stopped: AtomicBool::new(false),
        });
        shared.clone().reconcile().await;
        let (stopping, stopped) = watch::channel(false);
        let running = shared.clone();
        let task = tokio::spawn(async move { running.run(stopped).await; });
        Self { shared, stopping, task: tokio::sync::Mutex::new(Some(task)) }
    }

    pub fn socket_path(&self) -> &Path { &self.shared.path }

    /// Apply config.yml now; the background loop invokes this exact operation every 2 seconds.
    pub async fn refresh(&self) { self.shared.clone().reconcile().await; }

    /// Full shutdown is owned by the one worker future. It permanently refuses opens.
    /// Hold reconcile's same operation gate through transport and task disposal.
    /// A late config poll must not reopen admission between those two phases.
    pub async fn stop(&self) {
        let _serial = self.shared.reconciling.lock().await;
        if self.shared.stopped.swap(true, Ordering::AcqRel) { return; }
        let _ = self.stopping.send(true);
        self.shared.stop_listener().await;
        self.shared.close_links().await;
        self.shared.state.mesh_task_host().refuse_opens("the mesh service stopped").await;
        if let Some(task) = self.task.lock().await.take() {
            let abort = task.abort_handle();
            if tokio::time::timeout(Duration::from_secs(2), task).await.is_err() { abort.abort(); }
        }
    }
}

impl RuntimeShared {
    async fn run(self: &Arc<Self>, mut stopped: watch::Receiver<bool>) {
        let mut ticks = tokio::time::interval(Duration::from_secs(2));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticks.tick().await;
        loop { tokio::select! { _ = ticks.tick() => self.clone().reconcile().await, _ = stopped.changed() => break } }
    }


    async fn reconcile(self: &Arc<Self>) {
        if self.stopped.load(Ordering::Acquire) { return; }
        let _serial = self.reconciling.lock().await;
        if self.stopped.load(Ordering::Acquire) { return; }
        let enabled = match effective_mesh(&self.state) {
            Ok(mesh) => mesh.is_some_and(|mesh| mesh.enabled == Some(true)),
            Err(error) => { self.state.log(&format!("mesh attach: {error}; refusing to serve")); false }
        };
        if enabled {
            self.state.mesh_task_host().resume_opens();
            if self.listener.lock().await.is_none() {
                let (close, stopped) = watch::channel(false);
                match self.bind().await {
                    Ok(listener) => {
                        let this = self.clone();
                        let task = tokio::spawn(async move { this.accept(listener, stopped).await; });
                        *self.listener.lock().await = Some(ListenerState { close: Some(close), task: Some(task) });
                        self.state.log(&format!("mesh attach listening on {}", self.path.display()));
                    }
                    Err(error) => {
                        *self.listener.lock().await = Some(ListenerState { close: Some(close), task: None });
                        self.state.log(&format!("mesh attach could not start: {error}"));
                    }
                }
            }
        } else {
            self.stop_listener().await;
            self.close_links().await;
            self.state.mesh_task_host().dispose_all("the mesh was turned off").await;
        }
    }

    async fn bind(&self) -> std::io::Result<UnixListener> {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        let parent = self.path.parent().ok_or_else(|| std::io::Error::other("mesh attach socket needs a parent directory"))?;
        tokio::fs::create_dir_all(parent).await?;
        tokio::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700)).await?;
        match std::fs::symlink_metadata(&self.path) {
            Ok(meta) if !meta.file_type().is_socket() => return Err(std::io::Error::other("a non-socket already occupies the attach path")),
            Ok(_) => {
                // Only an unanswered stale file is ours to replace. A successful live probe is not.
                if UnixStream::connect(&self.path).await.is_ok() { return Err(std::io::Error::other("another live service owns the attach socket")); }
                tokio::fs::remove_file(&self.path).await?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(&self.path)?;
        tokio::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600)).await?;
        Ok(listener)
    }

    async fn stop_listener(&self) {
        if let Some(state) = self.listener.lock().await.take() {
            if let Some(close) = state.close { let _ = close.send(true); }
            if let Some(task) = state.task {
                let abort = task.abort_handle();
                if tokio::time::timeout(Duration::from_secs(2), task).await.is_err() { abort.abort(); }
            }
        }
    }

    async fn close_links(&self) {
        // Accept reaps completed links through this same lock. Move the join set out while draining:
        // holding its mutex across an await could otherwise wait on a listener that waits on this mutex.
        let mut links = std::mem::take(&mut *self.links.lock().await);
        links.abort_all();
        // Dropping a serving future drops the StreamPeer and its attached socket. No turn remains owned here.
        while links.join_next().await.is_some() {}
    }

    async fn identity(&self) -> Option<Arc<Identity>> {
        self.identity.get_or_try_init(|| async {
            let dir = self.state.config().state_dir.clone();
            let identity = tokio::task::spawn_blocking(move || Identity::load_or_create(&dir)).await.map_err(|error| error.to_string())??;
            Ok::<Arc<Identity>, String>(Arc::new(identity))
        }).await.map_err(|error: String| { self.state.log(&format!("mesh identity: {error}")); }).ok().cloned()
    }

    fn service(&self, identity: Arc<Identity>) -> Result<MeshService, String> {
        let mesh = effective_mesh(&self.state)?.filter(|mesh| mesh.enabled == Some(true)).ok_or_else(|| "the mesh is off".to_string())?.effective();
        let host = self.state.mesh_task_host();
        Ok(MeshService::new(identity, mesh.name, self.state.config().home.clone(), settings_hook(self.state.config().state_dir.clone(), self.state.config().config_dir.clone()))
            .with_discovery(host.clone())
            .with_task_host(host)
            .with_audit(awui_mesh::audit::AuditLog::new(Some(self.state.config().state_dir.join("mesh").join("audit.jsonl")))))
    }

    async fn accept(self: Arc<Self>, listener: UnixListener, mut stopping: watch::Receiver<bool>) {
        loop {
            let accepted = tokio::select! { accepted = listener.accept() => accepted, _ = stopping.changed() => break };
            let Ok((socket, _)) = accepted else { break };
            let this = self.clone();
            self.links.lock().await.spawn(async move {
                let mut socket = socket;
                match tokio::time::timeout(Duration::from_secs(15), read_prologue(&mut socket)).await {
                    Ok(Ok((forced, remainder))) => {
                        let Some(identity) = this.identity().await else { return "mesh identity unavailable".into() };
                        match this.service(identity) {
                            Ok(service) => serve_link_forced(Arc::new(service), joined_stream(socket, remainder), forced).await,
                            Err(reason) => { let _ = socket.shutdown().await; reason }
                        }
                    }
                    Ok(Err(_)) | Err(_) => { let _ = socket.shutdown().await; "invalid attach prologue".into() }
                }
            });
            // Completed links release their records without awaiting an active peer's input.
            while self.links.lock().await.try_join_next().is_some() {}
        }
        remove_owned_socket(&self.path).await;
    }
}

/// Pipelined signed bytes behind the prologue arrive before the socket's later reads.
fn joined_stream(socket: UnixStream, remainder: Vec<u8>) -> impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static {
    let (read, write) = socket.into_split();
    tokio::io::join(std::io::Cursor::new(remainder).chain(read), write)
}

async fn remove_owned_socket(path: &Path) {
    use std::os::unix::fs::FileTypeExt;
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if !meta.file_type().is_socket() { return; }
    // Do not unlink an unrelated listener's replacement of our former path while stopping.
    let live = match UnixStream::connect(path).await { Ok(stream) => stream, Err(_) => { let _ = tokio::fs::remove_file(path).await; return; } };
    if live.peer_cred().ok().is_some_and(|cred| cred.pid().is_some_and(|pid| pid == std::process::id() as i32)) {
        drop(live);
        let _ = tokio::fs::remove_file(path).await;
    }
}
