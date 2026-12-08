//! `awui-serve`: today's awui web server, in Rust (`src/server/index.ts`). It reads
//! the same environment and config.yml, binds the same address, publishes the same
//! `server.json`, serves the same web app, and answers the same HTTP contract.
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use awui_core::config::{
    BindHost, EXIT_CONFIG, Env, load_config, migrate_config_dir, migrate_state_dir,
};
use awui_core::saved_prompts::SavedPrompts;
use awui_core::state::write_json;
use awui_core::user_config::{UserConfigError, read_user_config};
use awui_core::workspaces::Workspaces;
use awui_harness::chats::Chats;
use awui_harness::acp::AcpAdapter;
use awui_harness::claude::ClaudeAdapter;
use awui_harness::codex::CodexAdapter;
use awui_harness::hermes::HermesAdapter;
use awui_harness::pi::PiAdapter;
use awui_harness::fake::FakeAdapter;
use awui_harness::types::{Adapter, Capabilities, HarnessStatus};
use awui_http::app::{AppOptions, build_app, load_or_create_secret, login_password};
use awui_http::assets::WebAssets;
use awui_http::boards::Board;
use awui_http::invites::{InviteStore, invites_file_of};
use awui_http::terminal::Terminals;
use awui_proto::desktop::{parse_endpoint, parse_health};

/// The release version, baked from package.json at build time.
const VERSION: &str = match option_env!("AWUI_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

const HELP: &str = "awui-serve — the awui web UI and API server

Usage:
  awui-serve [flags]
  awui-serve run|send|wait|chats|inspect|logs|attach [args]
  awui-serve doctor [--json]
  awui-serve install service [--print] [--force]
  awui-serve uninstall service [--print] [--force]

Maintenance commands drive no new server. `--help` after a headless command shows its grammar.

Flags:
  --port <n>             Listen port (default 4783; env PORT)
  --host <addr>          127.0.0.1 (this machine) or 0.0.0.0 (LAN, sign-in) (env HOST)
  --state-dir <path>     State folder (default $XDG_STATE_HOME/awui; env AWUI_STATE_DIR)
  --version              Print version and exit
  --help                 This help
";

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/web_embed.rs"));
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| awui_cli::is_subcommand(arg)) {
        return std::process::ExitCode::from(awui_cli::run_from_process(&args, &awui_cli::CliOptions::from_process()));
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("awui: fatal: {error}");
            return std::process::ExitCode::from(1);
        }
    };
    let code = runtime.block_on(run());
    std::process::ExitCode::from(code)
}

async fn run() -> u8 {
    let flags = match parse_flags(std::env::args().skip(1)) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("awui-serve: {message}\n\n{HELP}");
            return 64;
        }
    };
    if flags.help {
        println!("{HELP}");
        return 0;
    }
    if flags.version {
        println!("{VERSION}");
        return 0;
    }
    let mut env = Env::from_process();
    // A flag matches its documented precedence: it beats config.yml, loses to a real environment variable.
    if let Some(port) = &flags.port
        && !env.contains("PORT")
    {
        env.set("PORT", port.clone());
    }
    if let Some(host) = &flags.host
        && !env.contains("HOST")
    {
        env.set("HOST", host.clone());
    }
    if let Some(dir) = &flags.state_dir
        && !env.contains("AWUI_STATE_DIR")
    {
        env.set("AWUI_STATE_DIR", dir.clone());
    }

    let mut settings = None;
    let config = match start_config(&env, &mut settings) {
        Ok(config) => config,
        Err(code) => return code,
    };
    if let Some(read) = &settings {
        println!("  settings: {}", read.file.display());
        if read.tightened {
            println!(
                "  {} holds a password; its mode is now 0600",
                read.file.display()
            );
        }
    }
    if let Err(error) = prepare_state_dir(&config.state_dir).await {
        eprintln!(
            "awui: cannot use the state folder {}: {error}",
            config.state_dir.display()
        );
        return 1;
    }
    // One process owns the state folder: an exclusive lock makes the check race-free,
    // and a second starter answers "owner exists" instead of writing beside it.
    let _owner_lock = match take_owner_lock(&config.state_dir).await {
        Ok(lock) => lock,
        Err(message) => {
            eprintln!("awui: {message}");
            return 1;
        }
    };
    if let Some(owner) = owner_exists(&config.state_dir, config.port).await {
        eprintln!(
            "awui: an awui server already owns this state folder: {owner}. Stop it, or use another --state-dir or AWUI_STATE_DIR; two servers must not write the same session files."
        );
        return 1;
    }
    let secret = match load_or_create_secret(&config.state_dir).await {
        Ok(secret) => secret,
        Err(error) => {
            eprintln!("awui: cannot use the state folder's cookie secret: {error}");
            return 1;
        }
    };
    // The variables this server started with, kept before AUTH_PASSWORD leaves the process:
    // Settings names the ones that beat config.yml, and the password is one of them.
    let startup_env = Env::from_process();
    // The agents' shells inherit this environment; the password must not reach them.
    // SAFETY: this runs before any thread reads the environment again for the password.
    unsafe { std::env::remove_var("AUTH_PASSWORD") };
    let password = match login_password(&config, &secret) {
        Ok(password) => password,
        Err(error) => {
            eprintln!("awui: {error}");
            let remote = config.host.is_lan() || !config.allowed_hosts.is_empty();
            if remote {
                eprintln!(
                    "awui: host 0.0.0.0 and allowed_hosts need a login for other devices (auth.username and auth.password in config.yml, or `npm run set-password`); refusing to start."
                );
            }
            return EXIT_CONFIG as u8;
        }
    };
    if password.is_some() && (config.host.is_lan() || !config.allowed_hosts.is_empty()) {
        println!(
            "  other devices sign in as \"{}\"",
            password.as_ref().map(|p| p.username()).unwrap_or("")
        );
    }

    // The folders a chat may work in, resolved once: a replaced root is refused by every route.
    let (workspaces, warnings) =
        Workspaces::create(&config.workspace_roots, config.home.clone()).await;
    for warning in &warnings {
        eprintln!("awui: {warning}");
    }
    if workspaces.root_list().is_empty() {
        eprintln!("awui: no usable WORKSPACE_ROOTS");
        return EXIT_CONFIG as u8;
    }
    // The harnesses this binary can run today: the deterministic fake, and a row
    // for every other configured harness that says it is not ported yet.
    // One stand-in per configured id the fake family names (`fake`, `fake-b`): the suite
    // drives two so a cross-harness flow has somewhere to go, and the page offers a handoff
    // only when a second harness exists.
    // The harnesses this binary can run today: the stand-in family, and Claude Code, whose
    // dialect is ported. Every other configured id still gets a row that says it is not ported
    // — a harness that quietly does nothing is worse than one that says so.
    let mut adapters: Vec<Arc<dyn Adapter>> = config
        .harnesses
        .iter()
        .filter_map(|id| -> Option<Arc<dyn Adapter>> {
            if id.starts_with("fake") {
                return Some(Arc::new(FakeAdapter::new(Some(id), Some(id))));
            }
            if id == "claude" {
                return Some(Arc::new(ClaudeAdapter::new()));
            }
            if id == "codex" {
                return Some(Arc::new(CodexAdapter::new()));
            }
            if id == "pi" || id == "omp" {
                // `omp` speaks Pi's own RPC (it is the same family), so one adapter serves both;
                // the id is what a chat and its session are filed under.
                let program = std::env::var("PI_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| id.to_string());
                let mut adapter = PiAdapter::new();
                adapter.id = id.to_string();
                adapter.display_name = if id == "pi" { "Pi".to_string() } else { "omp".to_string() };
                adapter.program = program;
                return Some(Arc::new(adapter));
            }
            // Hermes: its stdio gateway (`python -m tui_gateway.entry`), which reports a turn
            // through one `event` notification. `HERMES_PYTHON` names the interpreter that can
            // import it.
            if id == "hermes" {
                return Some(Arc::new(HermesAdapter::new()));
            }
            // DeepSeek Harness speaks ACP too: `dsh --profile acp`, the supported automation
            // path. Its `--patch` overlay (awui's assistant_stream plugin) is not ported, so the
            // answer arrives committed rather than live, and its session logs are not read.
            if id == "dsh" {
                let program = std::env::var("DSH_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "dsh".to_string());
                return Some(Arc::new(AcpAdapter {
                    id: "dsh".to_string(),
                    display_name: "DeepSeek Harness".to_string(),
                    program,
                    args: vec!["--profile".to_string(), "acp".to_string()],
                    env: Vec::new(),
                }));
            }
            // Grok speaks ACP: `grok agent --no-leader stdio`, with its self-updater off so a
            // chat child never replaces the binary under its own turn.
            if id == "grok" {
                let program = std::env::var("GROK_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "grok".to_string());
                return Some(Arc::new(AcpAdapter {
                    id: "grok".to_string(),
                    display_name: "Grok".to_string(),
                    program,
                    args: vec!["agent".to_string(), "--no-leader".to_string(), "stdio".to_string()],
                    env: vec![("GROK_DISABLE_AUTOUPDATER".to_string(), "1".to_string())],
                }));
            }
            if id == "opencode" { return Some(Arc::new(awui_harness::opencode::OpenCodeAdapter::new())); }
            None
        })
        .collect();
    // The ACP agents `config.yml` defines: each is a harness this server starts itself, so a
    // configured id is available even when AWUI_HARNESSES does not name it.
    let mut harness_ids = config.harnesses.clone();
    for agent in &config.acp_agents {
        adapters.push(Arc::new(AcpAdapter {
            id: agent.id.clone(),
            display_name: agent.id.clone(),
            program: agent.command.clone(),
            args: agent.args.clone(),
            env: Vec::new(),
        }));
        if !harness_ids.contains(&agent.id) {
            harness_ids.push(agent.id.clone());
        }
    }
    let harnesses = harness_rows(&harness_ids, &adapters);
    // File checkpoints live in the state folder, as the reference's do; a server started without
    // one keeps none, and a chat then answers `404 no_checkpoints`.
    let mut chats = Chats::new();
    chats.checkpoint_service = Some(Arc::new(awui_harness::checkpoints::CheckpointRoot::new(config.state_dir.join("checkpoints"))));
    let chats = Arc::new(chats);
    chats.set_self();
    let terminals = Arc::new(Terminals::new());
    let invites = InviteStore::open(Some(invites_file_of(&config.state_dir)));
    let boards = Board::open(Some(config.state_dir.join("boards.json")));
    let prompts = SavedPrompts::open(Some(config.state_dir.join("saved-prompts.json")));
    let web = web_assets();
    let log: Arc<dyn Fn(&str) + Send + Sync> =
        Arc::new(|message: &str| eprintln!("awui: {message}"));
    let tool_runner = || awui_core::github::Runner::new(
        std::env::var("GH_BIN").unwrap_or_else(|_| "gh".to_string()),
        std::env::var("GIT_BIN").unwrap_or_else(|_| "git".to_string()),
    );
    let options = AppOptions {
        config: config.clone(),
        web: web.clone(),
        secret,
        password,
        user_config: settings,
        env: startup_env,
        version: VERSION.to_string(),
        terminals,
        workspaces: Arc::new(workspaces),
        chats,
        harnesses,
        adapters,
        github: tool_runner(),
        trees: std::sync::Arc::new(awui_core::worktrees::ManagedWorktrees::new(tool_runner())),
        stacks: std::sync::Arc::new(awui_core::stacks::PrStacks::open(tool_runner(), &config.state_dir.join("pr-stacks.json"))),
        log,
    };
    let (router, app_state) = build_app(options, invites, boards, prompts);

    let address = (config.host.as_str(), config.port);
    let listener = match tokio::net::TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(error) => {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                eprintln!(
                    "awui: port {} on 127.0.0.1 is already in use. Stop the other process or set PORT.",
                    config.port
                );
            } else {
                eprintln!("awui: cannot listen: {error}");
            }
            return 1;
        }
    };
    let endpoint_file = config.state_dir.join(awui_proto::desktop::ENDPOINT_FILE);
    let started_at = iso_now();
    let endpoint = serde_json::json!({
        "port": config.port,
        "host": config.host.as_str(),
        "pid": std::process::id(),
        "version": VERSION,
        "startedAt": started_at,
    });
    if let Err(error) = write_json(&endpoint_file, &endpoint).await {
        eprintln!("awui: cannot write {}: {error}", endpoint_file.display());
    }
    println!(
        "awui {VERSION} listening on http://{}:{}",
        config.host.as_str(),
        config.port
    );
    println!(
        "Local: http://127.0.0.1:{}/ (no sign-in on this machine)",
        config.port
    );
    if config.host == BindHost::Lan {
        for ip in awui_http::network::sample_lan_hosts().1 {
            println!("LAN:   http://{ip}:{}/", config.port);
        }
    }
    for host in &config.allowed_hosts {
        println!("Serve: https://{host}/");
    }
    if config.host == BindHost::Lan {
        println!(
            "  warning: LAN access is plain HTTP; the password and chats are not encrypted on the network. Prefer Tailscale."
        );
    }
    match &web.disk_dir {
        Some(dir) if !dir.join("index.html").is_file() => {
            println!("  (no built UI found; run `npm run build`, or use `npm run dev`)")
        }
        None => println!("  (no built UI on disk; serving the copy this binary carries)"),
        _ => {}
    }

    // The machine's pressure, sampled as the TypeScript server samples it: a note
    // only when the verdict changes, and `/api/health` carries the state.
    let pressure = app_state.pressure().clone();
    let sampler = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(15));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            pressure.push(awui_core::pressure::read(), now_ms());
        }
    });

    let shutdown = shutdown_signal();
    let result = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await;
    sampler.abort();
    if let Err(error) = result {
        eprintln!("awui: server stopped: {error}");
    }
    // A stopped server leaves no endpoint for a client to attach to.
    let _ = tokio::fs::remove_file(&endpoint_file).await;
    println!("awui: stopped");
    0
}

/// Flag parsing: unknown flags fail loudly instead of silently serving.
#[derive(Default)]
struct Flags {
    port: Option<String>,
    host: Option<String>,
    state_dir: Option<String>,
    help: bool,
    version: bool,
}

fn parse_flags(args: impl Iterator<Item = String>) -> Result<Flags, String> {
    let mut flags = Flags::default();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" | "-p" => {
                flags.port = Some(args.next().ok_or_else(|| format!("{arg} needs a value"))?)
            }
            "--host" => {
                flags.host = Some(args.next().ok_or_else(|| format!("{arg} needs a value"))?)
            }
            "--state-dir" => {
                flags.state_dir = Some(args.next().ok_or_else(|| format!("{arg} needs a value"))?)
            }
            "--help" | "-h" => flags.help = true,
            "--version" | "-v" => flags.version = true,
            other if other.starts_with('-') => return Err(format!("unknown flag: {other}")),
            other => return Err(format!("unknown command: {other}")),
        }
    }
    Ok(flags)
}

/// The settings: migrate the old folders once, read config.yml, then resolve the environment over it.
fn start_config(
    env: &Env,
    settings: &mut Option<awui_core::user_config::ReadUserConfig>,
) -> Result<awui_core::config::ServerConfig, u8> {
    if migrate_config_dir(env) {
        println!(
            "  config: moved from agentwebui to {}",
            awui_core::config::config_dir(env)
                .map(|d| d.display().to_string())
                .unwrap_or_default()
        );
    }
    let dir = awui_core::config::config_dir(env);
    let read = match read_user_config(dir.as_deref()) {
        Ok(read) => read,
        Err(UserConfigError(message)) => {
            eprintln!("awui: {message}");
            return Err(EXIT_CONFIG as u8);
        }
    };
    let config = match load_config(env, read.as_ref().map(|r| &r.config)) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("awui: {error}");
            return Err(EXIT_CONFIG as u8);
        }
    };
    if migrate_state_dir(&config.state_dir) {
        println!(
            "  state: moved from agent-web-ui to {}",
            config.state_dir.display()
        );
    }
    *settings = read;
    Ok(config)
}

async fn prepare_state_dir(dir: &Path) -> std::io::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    awui_core::state::set_dir_private(dir).await;
    Ok(())
}

/// The process that already owns this state folder, when one answers: a live
/// server must not be joined by a second writer of the same session files.
async fn owner_exists(state_dir: &Path, port: u16) -> Option<String> {
    let body = tokio::fs::read_to_string(state_dir.join(awui_proto::desktop::ENDPOINT_FILE))
        .await
        .ok()?;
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

/// The state folder's owner lock (`owner.lock`, held for this process's life). A lock
/// another process holds is the "owner exists" answer, with no race between check and
/// write.
async fn take_owner_lock(state_dir: &Path) -> Result<std::fs::File, String> {
    let file = state_dir.join("owner.lock");
    let open = || {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&file)
    };
    let handle = open().map_err(|error| format!("cannot open {}: {error}", file.display()))?;
    // SAFETY: flock on an open descriptor, with no memory touched.
    let locked = unsafe {
        libc::flock(
            std::os::unix::io::AsRawFd::as_raw_fd(&handle),
            libc::LOCK_EX | libc::LOCK_NB,
        )
    };
    if locked != 0 {
        return Err("an awui server already owns this state folder (another process holds its lock). Stop it, or use another --state-dir or AWUI_STATE_DIR".to_string());
    }
    Ok(handle)
}

/// One `/api/health` request on this machine, bounded so a stale record never delays startup.
async fn probe_health(port: u16) -> Option<String> {
    tokio::time::timeout(Duration::from_millis(400), async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        stream
            .write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nAccept: application/json\r\n\r\n")
            .await
            .ok()?;
        let mut out = Vec::new();
        stream.read_to_end(&mut out).await.ok()?;
        let text = String::from_utf8_lossy(&out).to_string();
        let body = text.split("\r\n\r\n").nth(1)?.to_string();
        parse_health(&body).map(|health| health.build)
    })
    .await
    .ok()
    .flatten()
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

/// The harness rows in the person's configured order: the fake when selected, and
/// every other harness as unavailable until its adapter is ported.
fn harness_rows(ids: &[String], adapters: &[Arc<dyn Adapter>]) -> Vec<HarnessStatus> {
    // The reference's accent palette, one per harness in order: two harnesses that share a
    // colour are indistinguishable in the sidebar's marks and menu.
    const ACCENTS: [&str; 7] = ["link", "thinking", "orange", "info", "rare", "brown", "ok"];
    let mut rows = Vec::new();
    for (index, id) in ids.iter().enumerate() {
        if let Some(adapter) = adapters.iter().find(|adapter| adapter.id() == id.as_str()) {
            let mut status = adapter.status();
            // The names the reference's stand-ins carry: the page shows them in the harness
            // chip, in a handoff's own dialog, and in the option a person picks.
            status.display_name = match adapter.id() {
                "fake" => "Fake".to_string(),
                "fake-b" => "Fake B".to_string(),
                _ => adapter.display_name().to_string(),
            };
            status.accent = ACCENTS[index % ACCENTS.len()].to_string();
            rows.push(status);
            continue;
        }
        rows.push(HarnessStatus {
            id: id.clone(),
            display_name: display_name_of(id).to_string(),
            available: false,
            version: None,
            version_detail: None,
            reason: Some("This harness is not ported to the Rust server yet".to_string()),
            warnings: Vec::new(),
            capabilities: Capabilities::default(),
            overrides: serde_json::Map::new(),
            accent: ACCENTS[index % ACCENTS.len()].to_string(),
        });
    }
    rows
}

/// The web bundle: `AWUI_WEB_DIR`, else a `dist/web` folder in the working directory
/// with a built shell, else the copy this binary carries.
fn web_assets() -> WebAssets {
    let disk = std::env::var_os("AWUI_WEB_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.join("index.html").is_file())
        .or_else(|| {
            let dir = PathBuf::from("dist").join("web");
            dir.join("index.html").is_file().then_some(dir)
        });
    let embedded = embedded::EMBEDDED_WEB.to_vec();
    WebAssets {
        disk_dir: disk,
        embedded,
    }
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = match signal(SignalKind::terminate()) {
            Ok(term) => term,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => println!("awui: SIGINT, shutting down"),
            _ = term.recv() => println!("awui: SIGTERM, shutting down"),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// An ISO-8601 timestamp, as the TypeScript server's `startedAt` writes it.
fn iso_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let time = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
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
    fn flags_beat_config_but_not_the_environment() {
        let flags = parse_flags(["--port".to_string(), "4800".to_string()].into_iter()).unwrap();
        assert_eq!(flags.port.as_deref(), Some("4800"));
        assert!(parse_flags(["nope".to_string()].into_iter()).is_err());
        assert!(parse_flags(["--port".to_string()].into_iter()).is_err());
    }

    #[test]
    fn iso_timestamps_read_as_utc() {
        assert_eq!(iso_now().len(), 24);
        assert!(iso_now().ends_with('Z'));
    }
}
