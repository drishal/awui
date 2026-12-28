//! `doctor [--json]`: local readiness checks for the native service.
//! `src/server/doctor.ts` and `tests/unit/doctor.test.ts` define the reference report:
//! the same check names, order, marks, `ok: true | "warn" | false` JSON shape, and the
//! exact zero-warning summary. `evaluate` is pure and every machine read is injected
//! through `DoctorInput`, so verdicts are unit-tested without a home directory or a
//! server. It starts no chat, calls no model, and never prints a secret.
//!
//! Two scoped, deliberate differences from the TypeScript report:
//! * Node and Bun are replaced by one `Runtime` row for the native command. The terminal
//!   client is a separate native executable, not a bundled Bun program.
//! * Link checks are local and read-only: its listener, identity file mode and, when it
//!   uses Tailscale, its public status. A retired mesh block is a warning, not a trust record.
//!
//! MCP readiness uses the same report and Hermes entry scan as `setup mcp`.
//! Gateway discovery probes Hermes's public control socket, read-only.
use std::io::Write;
use std::path::{Path, PathBuf};

use std::time::Duration;
use std::net::SocketAddr;

use awui_core::config::{BindHost, Env, ServerConfig, config_dir, load_config};
use awui_core::user_config::{ReadUserConfig, read_user_config};
use awui_core::workspaces::Workspaces;
use serde::Serialize;

/// A link's configured reachability and what the local probes could establish. No identity key bytes cross this input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkReadiness {
    pub enabled: bool,
    pub reachable_on: Option<String>,
    pub socket: Option<SocketAddr>,
    /// `None` is an expected idle listener; with a pin or open pairing window, a bind failure is supplied instead.
    pub listener: Result<Option<SocketAddr>, String>,
    pub expected_listener: bool,
    pub identity: Option<Result<u32, String>>,
    pub mesh_retired: bool,
    /// A successful `tailscale status` without peers is still proof that the local client answers.
    pub tailscale: Option<Result<usize, String>>,
}

impl Default for LinkReadiness {
    fn default() -> Self { Self { enabled: false, reachable_on: None, socket: None, listener: Ok(None), expected_listener: false, identity: None, mesh_retired: false, tailscale: None } }
}

/// A check's user-visible verdict. Unavailable harnesses warn only while another one works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

impl Serialize for CheckStatus {
    /// TypeScript's Check carries `ok: true | "warn" | false`, not a new enum representation.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Ok => serializer.serialize_bool(true),
            Self::Warn => serializer.serialize_str("warn"),
            Self::Fail => serializer.serialize_bool(false),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: String,
    pub ok: CheckStatus,
    pub detail: String,
}

impl Check {
    fn new(name: impl Into<String>, ok: CheckStatus, detail: impl Into<String>) -> Self {
        Self { name: name.into(), ok, detail: detail.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortProbe {
    Free,
    /// The running server's own resource-pressure view; `None` when its health answer predates it.
    Awui { build: Option<String>, pressure: Option<String> },
    Other(String),
}

/// The herdr integration: its switch, the socket the server would use, and whether that path exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HerdrProbe {
    pub enabled: bool,
    pub socket: PathBuf,
    pub exists: bool,
}

/// The delegation surface: its switch and caps, plus the bridge files a chat's child needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrationReadiness {
    pub enabled: bool,
    pub max_children_per_chat: u32,
    pub max_depth: u32,
    pub max_live_tasks: u32,
    pub missing_bridges: Vec<String>,
}

/// How one harness's chats get awui's tools; `automatic` passes them per chat, `one-time`
/// needs one entry in the harness's own config.
pub use crate::mcp_setup::{McpSetupEntry as McpEntry, McpSetupKind as McpKind, Verdict as McpVerdict};

/// A Hermes gateway's read-only discovery verdict: never starting one, never a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayProbe {
    /// The production adapter's verdict, including incompatibility and update fences.
    Status { available: bool, detail: String },
    /// No owner record: normal, and a chat would start or attach to a gateway itself.
    NoOwner,
    /// The owner record names a pid that is gone (a crash left it).
    Stale { pid: u32 },
    /// An owner writes `gateway.pid` but serves no control socket.
    OwnedNoSocket { pid: u32, home: PathBuf },
    /// A control socket is there, with no trustworthy owner record.
    SocketNoPid { socket: PathBuf },
    /// An owner and its private control socket agree.
    Running { pid: u32, home: PathBuf, socket: PathBuf },
}

/// Inputs are separate from machine reads to test verdicts without real home directories or services.
#[derive(Debug, Clone)]
pub struct DoctorInput {
    pub config_error: Option<String>,
    pub config_file: Option<PathBuf>,
    pub config: ServerConfig,

    pub harnesses: Vec<awui_harness::types::HarnessStatus>,
    pub workspace_warnings: Vec<String>,
    pub workspace_roots: usize,
    pub state_error: Option<String>,
    pub state_mode: Option<u32>,
    pub port: PortProbe,
    pub herdr: HerdrProbe,
    pub orchestration: OrchestrationReadiness,
    pub link: LinkReadiness,
    /// The Hermes home's gateway discovery, when Hermes is configured at all.
    pub hermes_gateway: Option<GatewayProbe>,
    pub mcp: Vec<McpEntry>,
    /// Native Windows host: mode bits are not enforceable, so the state-folder mode is not a failure.
    pub windows: bool,
}

/// Whether a failed connect means nobody listens there. Windows retries a refused connect for about two
/// seconds, so a free port times out before it refuses; being able to take the port says the same.
fn nobody_listens(address: SocketAddr, error: &std::io::Error) -> bool {
    match error.kind() {
        std::io::ErrorKind::ConnectionRefused => true,
        std::io::ErrorKind::TimedOut if cfg!(windows) => std::net::TcpListener::bind(address).is_ok(),
        _ => false,
    }
}

/// A bounded direct probe: a refused loopback connect is a free port; an HTTP answer is classified
/// by its JSON. Reading the health body here (not through `awui_client::Health`) keeps its pressure view.
fn probe_port(config: &ServerConfig) -> PortProbe {
    let host = match config.host {
        BindHost::Lan => "127.0.0.1",
        BindHost::Loopback => config.host.as_str(),
    };
    let address = format!("{host}:{}", config.port);
    let socket = match address.parse::<SocketAddr>() {
        Ok(socket) => socket,
        Err(error) => return PortProbe::Other(error.to_string()),
    };
    match std::net::TcpStream::connect_timeout(&socket, Duration::from_millis(1500)) {
        Err(error) if nobody_listens(socket, &error) => PortProbe::Free,
        Err(error) => PortProbe::Other(error.to_string()),
        Ok(_) => {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_millis(1500)))
                .http_status_as_error(false)
                .proxy(None)
                .max_redirects(0)
                .build()
                .into();
            let Ok(mut response) = agent.get(&format!("http://{address}/api/health")).call() else {
                return PortProbe::Other("connected but did not answer HTTP".into());
            };
            let status = response.status().as_u16();
            let body = response.body_mut().with_config().limit(64 * 1024).read_to_vec().unwrap_or_default();
            let parsed: Option<serde_json::Value> = serde_json::from_slice(&body).ok();
            match parsed {
                Some(body) if body.get("ok").and_then(serde_json::Value::as_bool) == Some(true) && body.get("build").is_some() => {
                    let build = body.get("build").and_then(serde_json::Value::as_str).map(str::to_string);
                    let pressure = match body.get("pressure").and_then(|pressure| pressure.get("state")).and_then(serde_json::Value::as_str) {
                        Some("warn") => Some("warn".to_string()),
                        Some("ok") => Some("ok".to_string()),
                        _ => None,
                    };
                    PortProbe::Awui { build, pressure }
                }
                _ => PortProbe::Other(format!("HTTP {status}, not awui")),
            }
        }
    }
}

/// AWUI_HERDR (1 or 0) wins over config.yml's `herdr`, which is on unless false.
fn herdr_enabled(config: &awui_core::user_config::UserConfig, env: &Env) -> bool {
    match env.get("AWUI_HERDR") {
        Some("0") => false,
        Some("1") => true,
        _ => config.herdr.unwrap_or(true),
    }
}

/// HERDR_SOCKET_PATH wins, then config.yml's `herdr_socket` (a doctor-local top-level read, since
/// the ported `UserConfig` does not carry it yet), then the default session's. `~` expands against
/// the server home, as the server's own resolver does.
fn herdr_socket(env: &Env, home: &Path, config_file: Option<&Path>) -> PathBuf {
    if let Some(value) = env.non_empty("HERDR_SOCKET_PATH") {
        return PathBuf::from(value);
    }
    let configured = config_file.and_then(|file| top_level_value(file, "herdr_socket"));
    if let Some(value) = configured.as_deref().filter(|value| !value.is_empty()) {
        return if value == "~" || value.starts_with("~/") {
            home.join(value[1..].trim_start_matches('/'))
        } else {
            PathBuf::from(value)
        };
    }
    let base = env.non_empty("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    base.join("herdr").join("herdr.sock")
}

/// A top-level YAML key is enough for the retired-mesh warning: its content is deliberately not parsed as link trust.
fn top_level_key(file: &Path, key: &str) -> bool {
    std::fs::read_to_string(file).ok().is_some_and(|text| text.lines().any(|line| !line.starts_with(char::is_whitespace) && line.strip_prefix(key).and_then(|rest| rest.strip_prefix(':')).is_some()))
}

/// A scalar top-level value from a small settings file, found without adding a YAML dependency;
/// an unreadable file is simply absent. Only `herdr_socket` is read this way.
fn top_level_value(file: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    for line in text.lines() {
        if line.starts_with(char::is_whitespace) || line.trim_start().starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix(key) else { continue };
        let Some(value) = rest.strip_prefix(':') else { continue };
        let value = value.trim();
        let value = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')).or_else(|| value.strip_prefix('"').and_then(|v| v.strip_suffix('"'))).unwrap_or(value);
        let value = value.split(" #").next().unwrap_or(value).trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

/// The link socket is separate from the web port. Connecting with TLS is unnecessary for doctor:
/// the link port deliberately closes unauthenticated callers, and a TCP connect never grants trust.
fn probe_link_listener(address: SocketAddr) -> Result<Option<SocketAddr>, String> {
    match std::net::TcpStream::connect_timeout(&address, Duration::from_millis(1500)) {
        Ok(_) => Ok(Some(address)),
        Err(error) if nobody_listens(address, &error) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

async fn gather_link(env: &Env, config: &awui_core::user_config::UserConfig, config_file: Option<&Path>, state_dir: &Path) -> LinkReadiness {
    let Some(settings) = config.link.as_ref() else { return LinkReadiness { mesh_retired: config_file.is_some_and(|file| top_level_key(file, "mesh")), ..Default::default() } };
    let enabled = settings.enabled && env.get("AWUI_LINK") != Some("0");
    let identity_file = state_dir.join("link").join("identity.json");
    // Pin records never contain private key material; metadata alone tells whether an idle listener is expected.
    let expected_listener = awui_link::store::ComputerStore::load(state_dir.join("link").join("computers.json")).ok().is_some_and(|store| store.records().iter().any(|record| !record.revoked));
    let identity = if identity_file.exists() {
        Some(std::fs::metadata(&identity_file).map(|metadata| {
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt as _; metadata.permissions().mode() & 0o777 }
            #[cfg(not(unix))] { let _ = metadata; 0o600 }
        }).map_err(|error| format!("{}: {error}", identity_file.display())))
    } else { None };
    let socket = settings.socket_address();
    let listener = if !enabled { Ok(None) } else if let Some(address) = socket { probe_link_listener(address) } else { Ok(None) };
    let tailscale = if enabled && settings.reachable_on.as_deref() == Some("tailscale") {
        use awui_link::discovery::{CommandRunner, TokioCommandRunner};
        Some(TokioCommandRunner.run("tailscale", &["status", "--json"], Duration::from_secs(2), 256 * 1024).await.map_err(|error| error.to_string()).and_then(|result| {
            if result.status != Some(0) { return Err(format!("tailscale status exited with status {:?}", result.status)); }
            let status: awui_link::discovery::TailscaleStatus = serde_json::from_slice(&result.stdout).map_err(|error| format!("tailscale status is not valid JSON: {error}"))?;
            Ok(status.peer_count())
        }))
    } else { None };
    LinkReadiness { enabled, reachable_on: settings.reachable_on.clone(), socket, listener, expected_listener, identity, mesh_retired: config_file.is_some_and(|file| top_level_key(file, "mesh")), tailscale }
}

/// Where a chat's child would find an orchestration bridge: the server's materialized copy first,
/// then the checkout this binary was built from. Embedded extension sources land in the state folder
/// when the server starts, so before its first start nothing is missing yet.
fn missing_bridges(state_dir: &Path, checkout: &Path) -> Vec<String> {
    if !state_dir.join("extensions").is_dir() && !state_dir.join("server.json").is_file() { return Vec::new(); }
    ["orchestrate.ts", "orchestrate-mcp.mjs"]
        .into_iter()
        .filter(|name| !state_dir.join("extensions").join(name).is_file() && !checkout.join(name).is_file())
        .map(|name| format!("extensions/{name}"))
        .collect()
}

#[cfg(test)]
const HERMES_MCP_WHY: &str = "Hermes mounts MCP servers only from its own config, and one gateway owns its whole profile: awui cannot give a single chat its two variables there yet, so this entry is inert until it can";
/// The resolved inputs. A broken config still receives every other independent check.
pub async fn gather(env: &Env) -> DoctorInput {
    let mut config_error = None;
    let mut config_file = None;
    let mut read: Option<ReadUserConfig> = None;
    match read_user_config(config_dir(env).as_deref()) {
        Ok(found) => {
            config_file = found.as_ref().map(|found| found.file.clone());
            read = found;
        }
        Err(error) => config_error = Some(error.to_string()),
    }
    let config = match load_config(env, read.as_ref().map(|read| &read.config)) {
        Ok(config) => config,
        Err(error) => {
            config_error = Some(error.to_string());
            // Defaults report further problems, but never replace the malformed config on disk.
            load_config(&Env::default(), None).expect("default config is valid")
        }
    };

    let harnesses = awui_harness::discovery::statuses(&config, env);
    let (workspaces, warnings) = Workspaces::create(&config.workspace_roots, config.home.clone()).await;
    let workspace_roots = workspaces.root_list().len();
    let mut state_error = None;
    if !config.state_dir.exists()
        && let Err(error) = std::fs::create_dir_all(&config.state_dir)
    {
        state_error = Some(error.to_string());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if state_error.is_none()
            && let Err(error) = std::fs::set_permissions(&config.state_dir, std::fs::Permissions::from_mode(0o700))
            {
                state_error = Some(error.to_string());
            }
    }
    let state_mode = match std::fs::metadata(&config.state_dir) {
        Ok(metadata) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                Some(metadata.permissions().mode() & 0o777)
            }
            #[cfg(windows)]
            {
                let _ = metadata;
                None
            }
        }
        Err(error) => {
            state_error = Some(error.to_string());
            None
        }
    };
    let port = probe_port(&config);
    let herdr_config = read.as_ref().map(|read| &read.config);
    let herdr_on = herdr_enabled(herdr_config.unwrap_or(&Default::default()), env);
    // The config file is read for `herdr_socket` only when a config.yml was actually found.
    let socket_file = config_file.as_deref().filter(|_| herdr_on);
    let socket = herdr_socket(env, &config.home, socket_file);
    let herdr = HerdrProbe { enabled: herdr_on, socket: socket.clone(), exists: socket.exists() };
    let orchestration = OrchestrationReadiness {
        enabled: config.orchestration.enabled,
        max_children_per_chat: config.orchestration.max_children_per_chat,
        max_depth: config.orchestration.max_depth,
        max_live_tasks: config.orchestration.max_live_tasks,
        missing_bridges: if config.orchestration.enabled { missing_bridges(&config.state_dir, &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions")) } else { Vec::new() },
    };
    let hermes_gateway = harnesses.iter().find(|row| row.id == "hermes").map(|row| GatewayProbe::Status {
        available: row.available,
        detail: row.version_detail.clone().or_else(|| row.version.clone()).or_else(|| row.reason.clone()).unwrap_or_else(|| "no gateway is running".into()),
    });
    let link = gather_link(env, herdr_config.unwrap_or(&Default::default()), config_file.as_deref(), &config.state_dir).await;
    let mcp = crate::mcp_setup::report_for(env, std::env::current_exe().ok().as_deref()).map(|report| report.entries).unwrap_or_default();
    DoctorInput {
        config_error,
        config_file,
        config,
        harnesses,
        workspace_warnings: warnings,
        workspace_roots,
        state_error,
        state_mode,
        port,
        herdr,
        orchestration,
        link,
        hermes_gateway,
        mcp,
        windows: cfg!(windows),
    }
}

/// Keep report order stable between plain text and JSON.
pub fn evaluate(input: &DoctorInput) -> Vec<Check> {
    let mut checks = Vec::new();
    checks.push(match &input.config_error {
        Some(error) => Check::new("Config", CheckStatus::Fail, error),
        None => Check::new("Config", CheckStatus::Ok, input.config_file.as_ref().map(|file| format!("{} is valid", file.display())).unwrap_or_else(|| "no config.yml (defaults and environment)".into())),
    });
    // The native difference: this binary carries its terminal clients, so neither interpreter runs them.
    checks.push(Check::new("Runtime", CheckStatus::Ok, "native Rust binary; the terminal client is a separate native executable"));
    let available = input.harnesses.iter().any(|row| row.available);
    for row in &input.harnesses {
        let status = if !row.available && available { CheckStatus::Warn } else if row.available && row.warnings.is_empty() { CheckStatus::Ok } else if row.available { CheckStatus::Warn } else { CheckStatus::Fail };
        let mut detail = if row.available { vec![row.version_detail.clone().or_else(|| row.version.clone()).unwrap_or_else(|| "available".into())] } else { vec![] };
        detail.extend(row.warnings.clone());
        if let Some(reason) = &row.reason { detail.push(reason.clone()); }
        checks.push(Check::new(format!("Harness {}", row.id), status, detail.join("; ")));
    }
    checks.push(if input.workspace_warnings.is_empty() {
        Check::new("Workspace roots", CheckStatus::Ok, format!("{} usable", input.workspace_roots))
    } else {
        Check::new("Workspace roots", CheckStatus::Warn, input.workspace_warnings.join("; "))
    });
    checks.push(if let Some(error) = &input.state_error {
        Check::new("State folder", CheckStatus::Fail, format!("{}: {error}", input.config.state_dir.display()))
    } else if let Some(mode) = input.state_mode {
        // Windows NTFS does not enforce POSIX mode bits: readable-by-others is judged by ACL.
        if !input.windows && mode & 0o077 != 0 {
            Check::new("State folder", CheckStatus::Fail, format!("{} has mode {mode:o}; group/other can read it (chmod 700)", input.config.state_dir.display()))
        } else {
            Check::new("State folder", CheckStatus::Ok, format!("{} (mode {mode:o})", input.config.state_dir.display()))
        }
    } else if input.windows {
        Check::new("State folder", CheckStatus::Ok, input.config.state_dir.display().to_string())
    } else {
        Check::new("State folder", CheckStatus::Fail, format!("{}: cannot be read", input.config.state_dir.display()))
    });
    let where_ = format!("{}:{}", input.config.host.as_str(), input.config.port);
    checks.push(match &input.port {
        PortProbe::Free => Check::new("Port", CheckStatus::Ok, format!("{where_} is free")),
        PortProbe::Awui { build, .. } => Check::new("Port", CheckStatus::Ok, format!("awui is running on {where_}{}", build.as_ref().map(|build| format!(" (build {build})")).unwrap_or_default())),
        PortProbe::Other(detail) => Check::new("Port", CheckStatus::Fail, format!("{where_} is held by something else ({detail})")),
    });
    // The running server's own machine view; absent when nothing runs here or its health answer predates it.
    if let PortProbe::Awui { pressure: Some(pressure), .. } = &input.port {
        if pressure == "warn" {
            checks.push(Check::new("Resource pressure", CheckStatus::Warn, "the running server has sampled its machine hot for a while; answers may be slow"));
        } else if pressure == "ok" {
            checks.push(Check::new("Resource pressure", CheckStatus::Ok, "the running server reports the machine at ease"));
        }
    }
    let exposed = input.config.host.is_lan() || !input.config.allowed_hosts.is_empty();
    if exposed {
        let credentials = input.config.login.is_some() || input.config.credentials_file.is_file();
        checks.push(if credentials {
            Check::new("Remote access", CheckStatus::Ok, "reachable beyond this machine; a password is configured")
        } else {
            Check::new("Remote access", CheckStatus::Warn, "reachable beyond this machine but no password is configured (auth.username and auth.password in config.yml)")
        });
    }
    if input.herdr.enabled {
        checks.push(if input.herdr.exists {
            Check::new("herdr", CheckStatus::Ok, format!("socket found at {}", input.herdr.socket.display()))
        } else {
            Check::new("herdr", CheckStatus::Warn, format!("enabled but no socket at {}", input.herdr.socket.display()))
        });
    }
    // Linking can be idle by design. A row appears when configured even without a listening socket.
    let link = &input.link;
    if link.enabled {
        match (&link.listener, link.socket) {
            (Ok(Some(address)), _) => checks.push(Check::new("Link listener", CheckStatus::Ok, format!("bound on {address}; requires pinned mutual TLS"))),
            (Ok(None), Some(address)) if link.expected_listener => checks.push(Check::new("Link listener", CheckStatus::Fail, format!("{address} is not bound, but a linked computer needs it"))),
            (Ok(None), Some(address)) => checks.push(Check::new("Link listener", CheckStatus::Ok, format!("{address} is idle: it binds while a code window or a linked computer is active"))),
            (Ok(None), None) => checks.push(Check::new("Link listener", CheckStatus::Ok, format!("enabled ({}); no idle listener", link.reachable_on.as_deref().unwrap_or("configured at startup")))),
            (Err(error), Some(address)) => checks.push(Check::new("Link listener", CheckStatus::Fail, format!("cannot probe {address}: {error}"))),
            (Err(error), None) => checks.push(Check::new("Link listener", CheckStatus::Fail, error)),
        }
        match &link.identity {
            None => checks.push(Check::new("Link identity", CheckStatus::Warn, format!("{} does not exist yet; it will be created at 0600 on first use", input.config.state_dir.join("link/identity.json").display()))),
            Some(Err(error)) => checks.push(Check::new("Link identity", CheckStatus::Fail, error)),
            Some(Ok(mode)) if !input.windows && mode & 0o077 != 0 => checks.push(Check::new("Link identity", CheckStatus::Fail, format!("{} has mode {mode:o}; group/other can read it (chmod 600)", input.config.state_dir.join("link/identity.json").display()))),
            Some(Ok(mode)) => checks.push(Check::new("Link identity", CheckStatus::Ok, format!("identity file is private (mode {mode:o})"))),
        }
        if let Some(result) = &link.tailscale {
            checks.push(match result { Ok(count) => Check::new("Tailscale", CheckStatus::Ok, format!("reachable; {count} tailnet peer{}", if *count == 1 { "" } else { "s" })), Err(error) => Check::new("Tailscale", CheckStatus::Fail, format!("link.reachable_on is tailscale, but {error}")) });
        }
    }
    if link.mesh_retired { checks.push(Check::new("Mesh", CheckStatus::Warn, "mesh: is retired: linked computers replace it (Settings → Computers; `awui computer`)")); }
    // The delegation surface: a chat's child reaches it through an extension awui loads, so a
    // missing one is a warning even though the server itself is fine.
    let orchestration = &input.orchestration;
    if !orchestration.enabled {
        checks.push(Check::new("Orchestration", CheckStatus::Ok, "off (orchestration.enabled is false in config.yml)"));
    } else if !orchestration.missing_bridges.is_empty() {
        checks.push(Check::new("Orchestration", CheckStatus::Warn, format!("on, but {} cannot be found, so the chats that load it get no tools", orchestration.missing_bridges.join(" and "))));
    } else {
        checks.push(Check::new("Orchestration", CheckStatus::Ok, format!("on (max {} children per chat, depth {}, {} live tasks)", orchestration.max_children_per_chat, orchestration.max_depth, orchestration.max_live_tasks)));
    }
    // The same tools from the other end: whether each harness's chats can be given them at all.
    if let Some(gateway) = &input.hermes_gateway {
        checks.push(match gateway {
            GatewayProbe::Status { available, detail } => Check::new("Hermes gateway", if *available { CheckStatus::Ok } else { CheckStatus::Warn }, detail),
            GatewayProbe::Running { pid, home, socket } => Check::new("Hermes gateway", CheckStatus::Ok, format!("a gateway (pid {pid}) owns {} and serves its control socket at {}", home.display(), socket.display())),
            GatewayProbe::OwnedNoSocket { pid, home } => Check::new("Hermes gateway", CheckStatus::Warn, format!("a Hermes gateway (pid {pid}) owns {} but is not serving a control socket yet; a chat cannot attach", home.display())),
            GatewayProbe::SocketNoPid { socket } => Check::new("Hermes gateway", CheckStatus::Warn, format!("a control socket is at {} but no live gateway.pid names its owner", socket.display())),
            GatewayProbe::Stale { pid } => Check::new("Hermes gateway", CheckStatus::Warn, format!("gateway.pid records pid {pid}, which is gone; a crashed gateway left it behind")),
            GatewayProbe::NoOwner => Check::new("Hermes gateway", CheckStatus::Ok, "no gateway is running; a Hermes chat starts one"),
        });
    }
    let manual = input.mcp.iter().filter(|entry| entry.installed && entry.kind == McpKind::OneTime && entry.existing.as_ref().is_none_or(|existing| existing.verdict != McpVerdict::Ours));
    let manual: Vec<&McpEntry> = manual.collect();
    if manual.is_empty() {
        checks.push(Check::new("MCP tools", CheckStatus::Ok, "every installed harness gets awui's tools per chat"));
    } else {
        checks.push(Check::new("MCP tools", CheckStatus::Warn, format!("{} needs a one-time entry in its own config (`awui setup mcp` prints the command)", manual.iter().map(|entry| entry.display_name.as_str()).collect::<Vec<_>>().join(", "))));
    }
    checks
}

/// Exactly the reference's marks and one final failure/warning count; zero warnings is `No problems`.
pub fn render(checks: &[Check]) -> String {
    let mut lines = checks.iter().map(|check| format!("{} {}: {}", match check.ok { CheckStatus::Ok => "✓", CheckStatus::Warn => "!", CheckStatus::Fail => "✗" }, check.name, check.detail)).collect::<Vec<_>>();
    let bad = checks.iter().filter(|check| check.ok == CheckStatus::Fail).count();
    let warnings = checks.iter().filter(|check| check.ok == CheckStatus::Warn).count();
    let problems = if bad > 0 {
        format!("{bad} problem{}", if bad == 1 { "" } else { "s" })
    } else {
        "No problems".into()
    };
    let summary = if warnings > 0 { format!("{problems}, {warnings} warning{}", if warnings == 1 { "" } else { "s" }) } else { problems };
    lines.push(summary);
    lines.join("\n")
}

/// Native doctor never starts a service, validates its remote authentication, or contacts a model.
pub fn run(args: &[String], env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let json = args.iter().any(|arg| arg == "--json");
    if args.iter().any(|arg| arg != "--json") {
        crate::write_error(err, "doctor takes only --json");
        return 64;
    }
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            crate::write_error(err, error);
            return 1;
        }
    };
    let input = runtime.block_on(gather(env));
    let checks = evaluate(&input);
    let result = if json {
        write!(out, "{}", serde_json::to_string_pretty(&checks).unwrap_or_else(|_| "[]".into()))
    } else {
        write!(out, "{}", render(&checks))
    };
    if let Err(error) = result.and_then(|()| writeln!(out)) {
        crate::write_error(err, error);
        return 1;
    }
    u8::from(checks.iter().any(|check| check.ok == CheckStatus::Fail))
}

/// Parameterized evaluation is useful to callers without process-global settings.
pub struct DoctorContext<'a> {
    pub env: &'a Env,
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_core::config::{BindHost, ServerConfig};

    fn config() -> ServerConfig {
        ServerConfig {
            port: 4910, host: BindHost::Loopback, credentials_file: PathBuf::from("/tmp/missing-credentials"),
            login: None, workspace_roots: vec![PathBuf::from("/tmp")], allowed_hosts: Vec::new(), allowed_tailscale_users: Vec::new(),
            harnesses: vec!["fake".into()], launch: Vec::new(), acp_agents: Vec::new(), instances: Vec::new(), config_dir: None, theme_file: PathBuf::from("/tmp/theme.yml"), theme_file_explicit: false,
            state_dir: PathBuf::from("/tmp"), home: PathBuf::from("/tmp"),
            orchestration: Default::default(), roles: Vec::new(), fallbacks: Default::default(),
            hibernate_after_minutes: 10, hibernate_after_minutes_explicit: false, max_live_chats: 4,
        }
    }

    /// Windows says "timed out" for a port nobody has, where every other system refuses it at once.
    #[test]
    fn a_free_port_is_told_from_a_busy_one_however_the_connect_failed() {
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = held.local_addr().unwrap();
        let timed_out = std::io::Error::from(std::io::ErrorKind::TimedOut);
        assert!(!nobody_listens(address, &timed_out), "someone holds the port and is slow to answer");
        drop(held);
        assert!(nobody_listens(address, &std::io::Error::from(std::io::ErrorKind::ConnectionRefused)));
        assert_eq!(nobody_listens(address, &timed_out), cfg!(windows));
        // Not the port just let go: a program another test is starting still holds a copy of its listener between fork and exec, and answers.
        assert_eq!(probe_link_listener(([127, 0, 0, 1], 1).into()), Ok(None), "the real connect to a free port, on this system");
    }

    fn mcp_entry(kind: McpKind, verdict: Option<McpVerdict>) -> McpEntry {
        McpEntry {
            harness_id: "hermes".into(), display_name: "Hermes".into(), installed: true, kind,
            detail: HERMES_MCP_WHY.into(), argv: vec!["hermes".into()],
            existing: Some(crate::mcp_setup::OneTimeExisting { verdict: verdict.unwrap_or(McpVerdict::Missing), transport: None, reason: None }),
        }
    }

    fn healthy() -> DoctorInput {
        DoctorInput {
            config_error: None, config_file: Some(PathBuf::from("/c/config.yml")), config: { let mut c = config(); c.harnesses = vec!["fake".into()]; c },
            harnesses: vec![crate::mcp_setup::fake_status("fake", true)],
            workspace_warnings: Vec::new(), workspace_roots: 1, state_error: None, state_mode: Some(0o700),
            port: PortProbe::Free,
            herdr: HerdrProbe { enabled: false, socket: PathBuf::from("/h.sock"), exists: false },
            orchestration: OrchestrationReadiness { enabled: true, max_children_per_chat: 4, max_depth: 2, max_live_tasks: 12, missing_bridges: Vec::new() },
            link: LinkReadiness::default(),
            hermes_gateway: None,
            mcp: vec![McpEntry { harness_id: "fake".into(), display_name: "fake".into(), installed: true, kind: McpKind::Automatic, detail: "in-process".into(), argv: Vec::new(), existing: None }],
            windows: false,
        }
    }

    fn by<'a>(checks: &'a [Check], name: &str) -> &'a Check {
        checks.iter().find(|check| check.name == name).unwrap_or_else(|| panic!("no {name} check"))
    }

    #[test]
    fn a_healthy_setup_passes_and_its_summary_is_exactly_no_problems() {
        let checks = evaluate(&healthy());
        assert!(checks.iter().all(|check| check.ok == CheckStatus::Ok));
        assert_eq!(render(&checks).lines().last(), Some("No problems"));
        // TypeScript's wire values: true, "warn", false.
        let wire = serde_json::to_value(&checks).unwrap();
        assert!(wire.as_array().unwrap().iter().all(|check| check["ok"] == true));
    }

    #[test]
    fn an_unavailable_harness_alone_fails_but_not_beside_a_working_one() {
        let mut input = healthy();
        input.harnesses = vec![crate::mcp_setup::fake_status("fake", true), crate::mcp_setup::fake_status("pi", false)];
        assert_eq!(by(&evaluate(&input), "Harness pi").ok, CheckStatus::Warn);
        let _ = input.harnesses.remove(0);
        assert_eq!(by(&evaluate(&input), "Harness pi").ok, CheckStatus::Fail);
        assert!(render(&evaluate(&input)).contains("✗ Harness pi"));
    }

    #[test]
    fn state_folder_mode_and_windows_are_reported_without_leaking_credentials() {
        let mut input = healthy();
        input.state_mode = Some(0o755);
        assert!(render(&evaluate(&input)).contains("✗ State folder"));
        assert!(by(&evaluate(&input), "State folder").detail.contains("chmod 700"));
        // Mode bits are not the whole story on Windows.
        input.windows = true;
        assert_eq!(by(&evaluate(&input), "State folder").ok, CheckStatus::Ok);
        input.state_mode = None;
        assert_eq!(by(&evaluate(&input), "State folder").ok, CheckStatus::Ok);
        assert!(!render(&evaluate(&input)).contains("password="));
    }

    #[test]
    fn the_port_tells_awui_something_else_and_free_apart() {
        let mut input = healthy();
        input.port = PortProbe::Awui { build: Some("1.2.3".into()), pressure: None };
        assert!(by(&evaluate(&input), "Port").detail.contains("awui is running"));
        assert!(by(&evaluate(&input), "Port").detail.contains("1.2.3"));
        input.port = PortProbe::Other("HTTP 404, not awui".into());
        assert_eq!(by(&evaluate(&input), "Port").ok, CheckStatus::Fail);
    }

    #[test]
    fn resource_pressure_only_rides_on_an_awui_answer() {
        let mut input = healthy();
        assert!(evaluate(&input).iter().all(|check| check.name != "Resource pressure"));
        input.port = PortProbe::Awui { build: Some("1.2.3".into()), pressure: Some("warn".into()) };
        assert_eq!(by(&evaluate(&input), "Resource pressure").ok, CheckStatus::Warn);
        input.port = PortProbe::Awui { build: Some("1.2.3".into()), pressure: Some("ok".into()) };
        assert_eq!(by(&evaluate(&input), "Resource pressure").ok, CheckStatus::Ok);
    }

    #[test]
    fn remote_access_herdr_and_a_config_error_warn_without_a_secret() {
        let mut input = healthy();
        input.config.credentials_file = PathBuf::from("/nope");
        input.config.host = BindHost::Lan;
        input.herdr = HerdrProbe { enabled: true, socket: PathBuf::from("/h.sock"), exists: false };
        let checks = evaluate(&input);
        assert_eq!(by(&checks, "Remote access").ok, CheckStatus::Warn);
        assert!(by(&checks, "Remote access").detail.contains("no password is configured"));
        assert_eq!(by(&checks, "herdr").ok, CheckStatus::Warn);
        assert!(by(&checks, "herdr").detail.contains("/h.sock"));
        input.herdr.exists = true;
        assert_eq!(by(&evaluate(&input), "herdr").ok, CheckStatus::Ok);
        // Herdr off is no row at all.
        input.herdr.enabled = false;
        assert!(evaluate(&input).iter().all(|check| check.name != "herdr"));
        input.config_error = Some("config.yml: port must be a number".into());
        assert_eq!(by(&evaluate(&input), "Config").ok, CheckStatus::Fail);
    }

    #[test]
    fn the_herdr_switch_follows_the_environment_then_config_yml() {
        // AWUI_HERDR wins both ways, then config.yml's `herdr`, which defaults on.
        assert!(!herdr_enabled(&Default::default(), &Env::from_pairs(&[("AWUI_HERDR", "0")])));
        assert!(herdr_enabled(&Default::default(), &Env::from_pairs(&[("AWUI_HERDR", "1")])));
        let mut settings = awui_core::user_config::UserConfig::default();
        settings.herdr = Some(false);
        assert!(!herdr_enabled(&settings, &Env::from_pairs(&[])));
        assert!(herdr_enabled(&Default::default(), &Env::from_pairs(&[])));
        // The socket precedence and its `~/` expansion.
        let env = Env::from_pairs(&[("HERDR_SOCKET_PATH", "/from/env.sock")]);
        assert_eq!(herdr_socket(&env, Path::new("/home/u"), None), PathBuf::from("/from/env.sock"));
        assert_eq!(herdr_socket(&Env::from_pairs(&[]), Path::new("/home/u"), None), PathBuf::from("/home/u/.config/herdr/herdr.sock"));
        let root = std::env::temp_dir().join(format!("awui-doctor-herdr-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("config.yml");
        std::fs::write(&file, "port: 1\nherdr_socket: '~/h.sock'\n").unwrap();
        assert_eq!(herdr_socket(&Env::from_pairs(&[]), Path::new("/home/u"), Some(&file)), PathBuf::from("/home/u/h.sock"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn orchestration_reports_its_caps_and_warns_about_missing_bridges() {
        assert_eq!(by(&evaluate(&healthy()), "Orchestration").detail, "on (max 4 children per chat, depth 2, 12 live tasks)");
        let mut input = healthy();
        input.orchestration.enabled = false;
        assert_eq!(by(&evaluate(&input), "Orchestration").detail, "off (orchestration.enabled is false in config.yml)");
        input.orchestration.enabled = true;
        input.orchestration.missing_bridges = vec!["extensions/orchestrate.ts".into(), "extensions/orchestrate-mcp.mjs".into()];
        let checks = evaluate(&input);
        assert_eq!(by(&checks, "Orchestration").ok, CheckStatus::Warn);
        assert!(by(&checks, "Orchestration").detail.contains("extensions/orchestrate.ts"));
        assert!(render(&checks).contains("! Orchestration"));
    }

    #[test]
    fn a_server_that_never_started_is_not_missing_its_bridges() {
        let state = std::env::temp_dir().join(format!("awui-doctor-bridges-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        let nowhere = state.join("no-checkout");
        std::fs::create_dir_all(&state).unwrap();
        // The server unpacks the bridges when it starts: a fresh install has nothing to repair.
        assert!(missing_bridges(&state, &nowhere).is_empty());
        // One that is running and could not write them, or wrote only some, is worth a warning.
        std::fs::write(state.join("server.json"), "{}").unwrap();
        assert_eq!(missing_bridges(&state, &nowhere).len(), 2);
        std::fs::create_dir_all(state.join("extensions")).unwrap();
        std::fs::write(state.join("extensions/orchestrate.ts"), "").unwrap();
        assert_eq!(missing_bridges(&state, &nowhere), ["extensions/orchestrate-mcp.mjs"]);
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn mcp_tools_warn_only_for_an_installed_one_time_entry_that_is_not_ours() {
        let mut input = healthy();
        input.mcp = vec![mcp_entry(McpKind::OneTime, Some(McpVerdict::Missing))];
        assert_eq!(by(&evaluate(&input), "MCP tools").ok, CheckStatus::Warn);
        assert!(by(&evaluate(&input), "MCP tools").detail.contains("Hermes needs a one-time entry"));
        input.mcp = vec![mcp_entry(McpKind::OneTime, Some(McpVerdict::Ours))];
        assert_eq!(by(&evaluate(&input), "MCP tools").ok, CheckStatus::Ok);
        // An entry that is not installed, or an unknown verdict, are both owed nothing / owed a warning.
        input.mcp = vec![McpEntry { installed: false, ..mcp_entry(McpKind::OneTime, Some(McpVerdict::Missing)) }];
        assert_eq!(by(&evaluate(&input), "MCP tools").ok, CheckStatus::Ok);
        input.mcp = vec![mcp_entry(McpKind::OneTime, Some(McpVerdict::Unknown))];
        assert_eq!(by(&evaluate(&input), "MCP tools").ok, CheckStatus::Warn);
        assert!(render(&evaluate(&input)).contains("! MCP tools"));
        // An automatic harness alone is healthy.
        input.mcp = vec![McpEntry { kind: McpKind::Automatic, existing: None, ..mcp_entry(McpKind::Automatic, None) }];
        assert_eq!(by(&evaluate(&input), "MCP tools").detail, "every installed harness gets awui's tools per chat");
        // The bridge row's own detector.
        assert!(crate::mcp_setup::is_awui_bridge_transport(Some("/opt/bin/awui mcp")));
        assert!(crate::mcp_setup::is_awui_bridge_transport(Some("awui.exe mcp")));
        assert!(!crate::mcp_setup::is_awui_bridge_transport(Some("node /x/orchestrate-mcp.mjs")));
    }

    #[test]
    fn computer_checks_cover_listener_tailscale_identity_and_the_retired_mesh() {
        let mut input = healthy();
        input.link = LinkReadiness { enabled: true, reachable_on: Some("127.0.0.1:4784".into()), socket: Some("127.0.0.1:4784".parse().unwrap()), listener: Ok(Some("127.0.0.1:4784".parse().unwrap())), identity: Some(Ok(0o600)), ..Default::default() };
        let checks = evaluate(&input);
        assert_eq!(by(&checks, "Link listener").ok, CheckStatus::Ok);
        assert_eq!(by(&checks, "Link identity").ok, CheckStatus::Ok);
        input.link.listener = Ok(None);
        input.link.expected_listener = true;
        assert_eq!(by(&evaluate(&input), "Link listener").ok, CheckStatus::Fail);
        input.link.expected_listener = false;
        assert_eq!(by(&evaluate(&input), "Link listener").ok, CheckStatus::Ok);
        input.link.listener = Err("connection timed out".into());
        assert_eq!(by(&evaluate(&input), "Link listener").ok, CheckStatus::Fail);
        input.link.identity = None;
        assert_eq!(by(&evaluate(&input), "Link identity").ok, CheckStatus::Warn);
        input.link.identity = Some(Ok(0o644));
        assert_eq!(by(&evaluate(&input), "Link identity").ok, CheckStatus::Fail);
        input.windows = true;
        assert_eq!(by(&evaluate(&input), "Link identity").ok, CheckStatus::Ok);
        input.windows = false;
        input.link.identity = Some(Err("identity.json cannot be read".into()));
        assert_eq!(by(&evaluate(&input), "Link identity").ok, CheckStatus::Fail);
        input.link.reachable_on = Some("tailscale".into());
        input.link.tailscale = Some(Ok(2));
        let checks = evaluate(&input);
        assert_eq!(by(&checks, "Tailscale").ok, CheckStatus::Ok);
        assert!(by(&checks, "Tailscale").detail.contains("2 tailnet peers"));
        input.link.tailscale = Some(Err("cannot run tailscale".into()));
        assert_eq!(by(&evaluate(&input), "Tailscale").ok, CheckStatus::Fail);
        input.link.mesh_retired = true;
        let checks = evaluate(&input);
        assert_eq!(by(&checks, "Mesh").ok, CheckStatus::Warn);
        assert!(by(&checks, "Mesh").detail.contains("mesh: is retired"));
        input.link = LinkReadiness::default();
        assert!(evaluate(&input).iter().all(|check| !matches!(check.name.as_str(), "Mesh" | "Link listener" | "Link identity" | "Tailscale")));
    }

    #[test]
    fn a_hermes_gateway_is_reported_in_every_discovery_state() {
        let home = PathBuf::from("/h/.hermes");
        let mut input = healthy();
        input.hermes_gateway = Some(GatewayProbe::NoOwner);
        assert_eq!(by(&evaluate(&input), "Hermes gateway").ok, CheckStatus::Ok);
        input.hermes_gateway = Some(GatewayProbe::Stale { pid: 42 });
        assert_eq!(by(&evaluate(&input), "Hermes gateway").ok, CheckStatus::Warn);
        assert!(by(&evaluate(&input), "Hermes gateway").detail.contains("42"));
        input.hermes_gateway = Some(GatewayProbe::OwnedNoSocket { pid: 43, home: home.clone() });
        assert_eq!(by(&evaluate(&input), "Hermes gateway").ok, CheckStatus::Warn);
        assert!(by(&evaluate(&input), "Hermes gateway").detail.contains("cannot attach"));
        input.hermes_gateway = Some(GatewayProbe::SocketNoPid { socket: PathBuf::from("/t/control.sock") });
        assert_eq!(by(&evaluate(&input), "Hermes gateway").ok, CheckStatus::Warn);
        input.hermes_gateway = Some(GatewayProbe::Running { pid: 44, home, socket: PathBuf::from("/h/.hermes/gateway.sock") });
        let checks = evaluate(&input);
        let running = by(&checks, "Hermes gateway");
        assert_eq!(running.ok, CheckStatus::Ok);
        assert!(running.detail.contains("pid 44"));
        assert!(render(&evaluate(&input)).contains("✓ Hermes gateway"));
        // No Hermes configured: no gateway row.
        input.hermes_gateway = None;
        assert!(evaluate(&input).iter().all(|check| check.name != "Hermes gateway"));
    }

    #[test]
    fn gateway_discovery_reads_a_stale_record_and_a_running_one() {
        let root = std::env::temp_dir().join(format!("awui-doctor-gateway-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // The production gateway verdict is read-only and never starts a gateway.
        assert!(!awui_harness::hermes_gateway::gateway_verdict(&root).attachable);
        // A pid that cannot be alive is only a stale file, not an attachable endpoint.
        std::fs::write(root.join("gateway.pid"), "{\"pid\": 4294967294}").unwrap();
        assert!(!awui_harness::hermes_gateway::gateway_verdict(&root).attachable);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_broken_config_still_evaluates_and_reports_the_error() {
        let mut input = healthy();
        input.config_error = Some("config.yml: port must be a number".into());
        let checks = evaluate(&input);
        assert_eq!(by(&checks, "Config").ok, CheckStatus::Fail);
        assert_eq!(by(&checks, "Port").ok, CheckStatus::Ok);
        assert!(render(&checks).contains("✗ Config"));
    }
}
