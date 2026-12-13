//! Find the state folder's live awui server, or own one embedded in this process.
//! An adopted server is never stopped when the desktop window closes.
use std::path::Path;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use awui_core::config::{Env, config_dir, load_config};
use awui_core::user_config::read_user_config;

/// The server a native window should open, with optional ownership of its runtime.
pub struct ServerHandle {
    base_url: String,
    thread: Option<JoinHandle<()>>,
    shutdown: Option<mpsc::SyncSender<()>>,
}

impl ServerHandle {
    /// The loopback HTTP root without a trailing slash.
    pub fn base_url(&self) -> &str { &self.base_url }

    /// True only for the in-process server that this handle owns.
    pub fn owned(&self) -> bool { self.thread.is_some() }

}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The state folder the server would use: config.yml and the environment read the way startup reads them, so the
/// window locks and looks for server.json exactly where `awui` writes it.
pub fn state_dir() -> Result<std::path::PathBuf, String> {
    let env = Env::from_process();
    let settings = read_user_config(config_dir(&env).as_deref()).map_err(|error| format!("awui: {error}"))?;
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).map_err(|error| format!("awui: {error}"))?;
    Ok(config.state_dir)
}

/// config.yml's `desktop_background` (on unless set off): whether closing the window leaves the app in the tray.
pub fn keeps_running() -> bool {
    let env = Env::from_process();
    read_user_config(config_dir(&env).as_deref()).ok().flatten().and_then(|read| read.config.desktop_background).unwrap_or(true)
}

/// Reuse a healthy endpoint recorded in server.json. Otherwise start awui-serve
/// on a dedicated runtime at 127.0.0.1 with an OS-assigned port. This never sends
/// a signal or stops an adopted server. server.json records the real bound port before startup returns.
pub fn ensure(state_dir: &Path) -> Result<ServerHandle, String> {
    ensure_with(state_dir, || environment(state_dir))
}

fn ensure_with(state_dir: &Path, environment: impl FnOnce() -> Env) -> Result<ServerHandle, String> {
    if let Some((base, _health)) = existing(state_dir) {
        return Ok(ServerHandle { base_url: base, thread: None, shutdown: None });
    }
    start(state_dir, environment())
}

/// The desktop forces its private bind address without mutating process-wide variables.
#[cfg(not(test))]
fn environment(state_dir: &Path) -> Env {
    let mut env = Env::from_process();
    env.set("AWUI_STATE_DIR", state_dir.to_string_lossy().to_string());
    env.set("PORT", "0");
    env.set("HOST", "127.0.0.1");
    env
}


/// Test runs never read the developer's environment; every value is local to a temporary directory.
#[cfg(test)]
fn environment(state_dir: &Path) -> Env {
    let root = state_dir.parent().unwrap_or(state_dir);
    let home = root.join("home");
    let project = root.join("project");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    Env::from_pairs(&[
        ("HOME", home.to_str().unwrap()),
        ("AWUI_CONFIG_DIR", ""),
        ("AWUI_HARNESSES", "fake"),
        ("AWUI_HERDR", "0"),
        ("WORKSPACE_ROOTS", project.to_str().unwrap()),
    ])
}

fn start(state_dir: &Path, mut env: Env) -> Result<ServerHandle, String> {
    env.set("AWUI_STATE_DIR", state_dir.to_string_lossy().to_string());
    env.set("PORT", "0");
    env.set("HOST", "127.0.0.1");
    let settings = read_user_config(config_dir(&env).as_deref()).map_err(|error| format!("awui: {error}"))?;
    let config = load_config(&env, settings.as_ref().map(|read| &read.config)).map_err(|error| format!("awui: {error}"))?;
    let (started, start_result) = mpsc::sync_channel(1);
    let thread = std::thread::Builder::new().name("awui-desktop-server".to_string()).spawn(move || {
        match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
            Ok(runtime) => runtime.block_on(async move {
                match awui_serve::serve(config, settings, env).await {
                    Ok(mut server) => {
                        let address = server.local_addr();
                        let (shutdown, stopping) = mpsc::sync_channel(1);
                        let _ = started.send(Ok((address, shutdown)));
                        // The server future owns endpoint cleanup. The desktop's shutdown
                        // request never touches process signals or an adopted server.
                        if let Err(error) = tokio::select! {
                            result = &mut server => result,
                            _ = tokio::task::spawn_blocking(move || stopping.recv()) => {
                                server.shutdown();
                                server.await
                            }
                        } {
                            eprintln!("{error}");
                        }
                    }
                    Err(error) => {
                        let _ = started.send(Err(error.to_string()));
                    }
                }
            }),
            Err(error) => {
                let _ = started.send(Err(format!("awui: cannot create the embedded runtime: {error}")));
            }
        }
    }).map_err(|error| format!("cannot start the desktop server thread: {error}"))?;
    let (address, shutdown) = start_result.recv().map_err(|_| "embedded server startup ended without an address".to_string())??;
    Ok(ServerHandle { base_url: format!("http://{address}"), thread: Some(thread), shutdown: Some(shutdown) })
}

/// The health answer proves both a live listener and awui's protocol, not merely
/// an open port or a plausible pid in a stale endpoint file.
fn existing(state_dir: &Path) -> Option<(String, awui_client::Health)> {
    let body = std::fs::read_to_string(state_dir.join(awui_proto::desktop::ENDPOINT_FILE)).ok()?;
    let endpoint = awui_proto::desktop::parse_endpoint(&body)?;
    // server.json records the address the server bound. A wildcard bind answers on
    // loopback too, so attach there rather than start a second server that would fail
    // on the state folder's lock.
    let host = match endpoint.host.as_str() {
        "127.0.0.1" | "0.0.0.0" => "127.0.0.1".to_string(),
        "::1" | "::" => "[::1]".to_string(),
        _ => return None,
    };
    let base = format!("http://{host}:{}", endpoint.port);
    let client = awui_client::Client::builder(&base).with_timeout(Duration::from_secs(3)).build().ok()?;
    let health = client.health().ok()?;
    health.ok.then_some((base, health))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Temporary(PathBuf);
    impl Temporary {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("awui-desktop-server-{}", rand::random::<u64>()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temporary {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn adopts_a_server_bound_to_a_wildcard_address_on_loopback() {
        let temporary = Temporary::new();
        let state = temporary.0.join("state");
        let first = ensure_with(&state, || environment(&state)).unwrap();
        let endpoint = state.join(awui_proto::desktop::ENDPOINT_FILE);
        let body = std::fs::read_to_string(&endpoint).unwrap();
        std::fs::write(&endpoint, body.replace("\"127.0.0.1\"", "\"0.0.0.0\"")).unwrap();
        let (base, health) = existing(&state).expect("a wildcard-bound server is reachable on loopback");
        assert_eq!(base, first.base_url());
        assert!(health.ok);
    }

    #[test]
    fn ensure_starts_a_healthy_embedded_server_and_adopts_it_next_time() {
        let temporary = Temporary::new();
        let state = temporary.0.join("state");
        let first = ensure_with(&state, || environment(&state)).unwrap();
        assert!(first.owned());
        assert_ne!(first.base_url(), "http://127.0.0.1:4783");
        let health = awui_client::Client::new(first.base_url()).unwrap().health().unwrap();
        assert!(health.ok);
        let second = ensure_with(&state, || environment(&state)).unwrap();
        assert_eq!(second.base_url(), first.base_url());
        let address = first.base_url().to_string();
        drop(second);
        assert!(awui_client::Client::new(&address).unwrap().health().is_ok(), "adopting must not stop the owner");
        drop(first);
        assert!(!state.join(awui_proto::desktop::ENDPOINT_FILE).exists());
        assert!(awui_client::Client::new(&address).unwrap().health().is_err());
    }
}
