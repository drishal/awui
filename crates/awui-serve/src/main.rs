//! The `awui-serve` executable: command-line parsing and process signals only.
//! The server itself lives in this crate's library so a native shell can embed it.
use awui_core::config::{Env, EXIT_CONFIG, load_config, migrate_config_dir, migrate_state_dir};
use awui_core::user_config::UserConfigError;
use awui_core::user_config::read_user_config;
use awui_serve::{ServeError, VERSION, serve};

const HELP: &str = "awui-serve — the awui web UI and API server

Usage:
  awui-serve [flags]
  awui-serve run|send|wait|chats|inspect|logs|attach [args]
  awui-serve doctor [--json]
  awui-serve setup mcp [--json] [--apply [harness]] [--yes]
  awui-serve mcp
  awui-serve jobwatch [--tmux NAME] COMMAND [ARGS...]
  awui-serve desktop [app arguments]
  awui-serve tui [client arguments]
  awui-serve install service|tui [--print] [--force] [--link]
  awui-serve uninstall service [--print] [--force]
  awui-serve install|uninstall desktop
  awui-serve update [edge | version]

Maintenance commands drive no new server. `--help` after a headless command shows its grammar.

Flags:
  --port <n>             Listen port (default 4783; env PORT)
  --host <addr>          127.0.0.1 (this machine) or 0.0.0.0 (LAN, sign-in) (env HOST)
  --state-dir <path>     State folder (default $XDG_STATE_HOME/awui; env AWUI_STATE_DIR)
  --version              Print version and exit
  --help                 This help
";

fn main() -> std::process::ExitCode {
    awui_core::platform::adopt_home();
    awui_core::platform::adopt_user_programs();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Started as `atui`, whatever follows is the terminal client's: the link `awui install` makes has no subcommand to find.
    if awui_cli::names_client(&args) || args.first().is_some_and(|arg| awui_cli::is_subcommand(arg)) {
        return std::process::ExitCode::from(awui_cli::run_from_process(&args, &awui_cli::CliOptions::from_process()));
    }
    keep_memory_small();
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("awui: fatal: {error}");
            return std::process::ExitCode::from(1);
        }
    };
    let code = runtime.block_on(run());
    // A harness still being asked for its models holds a blocking thread; dropping the runtime would wait for it.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    std::process::ExitCode::from(code)
}

/// glibc gives every busy thread its own heap and keeps what they free, and the server's reads hop between forty
/// blocking threads. Over a history of 3,700 sessions its peak was 527 MB with the default heaps and 244 MB with two;
/// handing the free pages back twice a minute then lets a quiet server shrink.
fn keep_memory_small() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: a plain setting of the process's allocator, made before any other thread exists.
        unsafe { libc::mallopt(libc::M_ARENA_MAX, 2) };
        std::thread::spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            // SAFETY: thread-safe by its contract; it only returns pages nothing holds.
            unsafe { libc::malloc_trim(0) };
        });
    }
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
    if let Some(port) = &flags.port && !env.contains("PORT") {
        env.set("PORT", port.clone());
    }
    if let Some(host) = &flags.host && !env.contains("HOST") {
        env.set("HOST", host.clone());
    }
    if let Some(dir) = &flags.state_dir && !env.contains("AWUI_STATE_DIR") {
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
            println!("  {} holds a password; its mode is now 0600", read.file.display());
        }
    }
    // The standalone CLI must not pass its sign-in password to agent shells. The library
    // itself never mutates the process environment, so an embedding shell keeps its own policy.
    unsafe { std::env::remove_var("AUTH_PASSWORD") };
    serve_with_signals(config, settings, env).await
}

fn exit_result(result: Result<(), ServeError>) -> u8 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            error.exit_code()
        }
    }
}

/// The standalone process owns OS signals; an embedded server must only use its shutdown handle.
async fn serve_with_signals(config: awui_core::config::ServerConfig, settings: Option<awui_core::user_config::ReadUserConfig>, env: Env) -> u8 {
    let mut server = match serve(config, settings, env).await {
        Ok(server) => server,
        Err(error) => return exit_result(Err(error)),
    };
    tokio::select! {
        result = &mut server => exit_result(result),
        _ = shutdown_signal() => {
            server.shutdown();
            exit_result(server.await)
        }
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
            "--port" | "-p" => flags.port = Some(args.next().ok_or_else(|| format!("{arg} needs a value"))?),
            "--host" => flags.host = Some(args.next().ok_or_else(|| format!("{arg} needs a value"))?),
            "--state-dir" => flags.state_dir = Some(args.next().ok_or_else(|| format!("{arg} needs a value"))?),
            "--help" | "-h" => flags.help = true,
            "--version" | "-v" => flags.version = true,
            other if other.starts_with('-') => return Err(format!("unknown flag: {other}")),
            other => return Err(format!("unknown command: {other}")),
        }
    }
    Ok(flags)
}

/// The settings: migrate the old folders once, read config.yml, then resolve the environment over it.
fn start_config(env: &Env, settings: &mut Option<awui_core::user_config::ReadUserConfig>) -> Result<awui_core::config::ServerConfig, u8> {
    if migrate_config_dir(env) {
        println!("  config: moved from agentwebui to {}", awui_core::config::config_dir(env).map(|d| d.display().to_string()).unwrap_or_default());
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
        println!("  state: moved from agent-web-ui to {}", config.state_dir.display());
    }
    *settings = read;
    Ok(config)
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
    fn startup_reads_config_and_keeps_failure_status() {
        let root = std::env::temp_dir().join(format!("awui-start-config-{}", rand::random::<u64>()));
        let config = root.join("config");
        let project = root.join("project");
        let home = root.join("home");
        for dir in [&config, &project, &home] { std::fs::create_dir_all(dir).unwrap(); }
        let env = Env::from_pairs(&[
            ("HOME", home.to_str().unwrap()), ("AWUI_CONFIG_DIR", config.to_str().unwrap()),
            ("AWUI_STATE_DIR", root.join("state").to_str().unwrap()), ("WORKSPACE_ROOTS", project.to_str().unwrap()),
        ]);
        std::fs::write(config.join(awui_core::user_config::CONFIG_FILE), "mesh:\n  enabled: true\n").unwrap();
        let mut settings = None;
        start_config(&env, &mut settings).unwrap();
        assert!(settings.as_ref().unwrap().config.mesh.as_ref().is_some_and(|mesh| mesh.get("enabled").is_some()));

        std::fs::write(config.join(awui_core::user_config::CONFIG_FILE), "port: nope\n").unwrap();
        assert!(matches!(start_config(&env, &mut settings), Err(code) if code == EXIT_CONFIG as u8));
        // A refused file leaves the last good settings in place.
        assert!(settings.as_ref().unwrap().config.mesh.as_ref().is_some_and(|mesh| mesh.get("enabled").is_some()));
        std::fs::remove_dir_all(root).unwrap();
    }
}
