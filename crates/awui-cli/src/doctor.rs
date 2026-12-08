//! `doctor [--json]`: local readiness checks for replacing the TypeScript service.
//! It reuses awui-core's configuration and workspace resolution, starts no chat,
//! and probes only each harness's `--version`. Secrets are reported as configured
//! or absent, never printed. Node/Bun checks do not apply to this native binary.
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use awui_client::Client;
use awui_core::config::{BindHost, Env, ServerConfig, config_dir, load_config};
use awui_core::user_config::{ReadUserConfig, read_user_config};
use awui_core::workspaces::Workspaces;
use serde::Serialize;

/// A check's User-visible verdict. Unavailable harnesses warn only while another one works.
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

/// Harness probing is pure at its edge: a command, version arguments, and an optional home directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessProbe {
    pub id: String,
    pub display_name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub directory: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub enum PortProbe {
    Free,
    Awui { build: Option<String> },
    Other(String),
}

/// Inputs are separate from machine reads to test verdicts without real home directories or services.
#[derive(Clone)]
pub struct DoctorInput {
    pub config_error: Option<String>,
    pub config_file: Option<PathBuf>,
    pub config: ServerConfig,

    pub harnesses: Vec<(HarnessProbe, Result<String, String>)>,
    pub workspace_warnings: Vec<String>,
    pub workspace_roots: usize,
    pub state_error: Option<String>,
    pub state_mode: Option<u32>,
    pub port: PortProbe,
}

/// Environment-selected harness executables match the Rust adapters' launch paths.
fn harness_probes(config: &ServerConfig, env: &Env) -> Vec<HarnessProbe> {
    let variable = |name: &str| env.get(name).map(str::to_string).filter(|value| !value.is_empty());

    let mut probes = Vec::new();
    for id in &config.harnesses {
        let (display_name, program, args, directory) = match id.as_str() {
            "pi" | "omp" => {
                let program = variable("PI_BIN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(id));
                (if id == "pi" { "Pi" } else { "omp" }, program, vec!["--version".to_string()], None)
            }
            "hermes" => {
                let program = variable("HERMES_BIN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("hermes"));
                if program.file_name().is_some_and(|name| name == "hermes") {
                    ("Hermes", program, vec!["--version".to_string()], None)
                } else {
                    // Probe an interpreter only in a new temporary directory, never a project.
                    let directory = std::env::temp_dir().join(format!("awui-doctor-{}", std::process::id()));
                    ("Hermes", program, vec!["-c".to_string(), "import importlib.metadata; print(importlib.metadata.version('hermes-agent'))".to_string()], Some(directory))
                }
            }
            "claude" => {
                let program = env.get("CLAUDE_BIN").map(str::to_string).filter(|value| !value.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("claude"));
                ("Claude Code", program, vec!["--version".to_string()], None)
            }
            "codex" => {
                let program = variable("CODEX_BIN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("codex"));
                ("Codex", program, vec!["--version".to_string()], None)
            }
            "opencode" => {
                let program = variable("OPENCODE_BIN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("opencode"));
                ("OpenCode", program, vec!["--version".to_string()], None)
            }
            "grok" => {
                let program = variable("GROK_BIN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("grok"));
                ("Grok Build", program, vec!["--version".to_string()], None)
            }
            "dsh" => {
                let program = variable("DSH_BIN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("dsh"));
                ("DeepSeek Harness", program, vec!["--version".to_string()], None)
            }
            "awui" => ("Awui (read-only chat harness)", PathBuf::from("pi"), vec!["--version".to_string()], None),
            // Selected stand-ins need no executable, model, or subprocess.
            _ if id.starts_with("fake") => ("Fake harness", PathBuf::new(), Vec::new(), None),
            other => {
                // Keep custom configured ACP agents checkable without guessing their runtime.
                let program = config.acp_agents.iter().find(|agent| agent.id == other).map(|agent| agent.command.clone()).unwrap_or_else(|| other.to_string());
                (other, PathBuf::from(program), vec!["--version".to_string()], None)
            }
        };

        probes.push(HarnessProbe { id: id.clone(), display_name: display_name.to_string(), program, args, directory });
    }
    // Custom agents are available even when AWUI_HARNESSES omits them.
    for agent in &config.acp_agents {
        if !config.harnesses.contains(&agent.id) {
            probes.push(HarnessProbe { id: agent.id.clone(), display_name: agent.id.clone(), program: agent.command.clone().into(), args: vec!["--version".into()], directory: None });
        }
    }

    probes
}

/// A harness's version probe runs no agent, never logs in, and cannot hang doctor indefinitely.
fn probe_harness(probe: &HarnessProbe) -> Result<String, String> {
    if probe.id.starts_with("fake") {
        return Ok("fake-1 (in-process test harness)".into());
    }
    let mut command = Command::new(&probe.program);
    command.args(&probe.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(directory) = &probe.directory {
        std::fs::create_dir_all(directory).map_err(|error| format!("cannot create an isolated probe folder: {error}"))?;
        command.current_dir(directory);
    }
    let child = command.spawn().map_err(|error| format!("{} not found or not executable: {error}", probe.program.display()))?;
    let output = wait_with_timeout(child, Duration::from_secs(3))?;
    if !output.status.success() {
        return Err(format!("{} --version exited {}", probe.program.display(), output.status));
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().lines().next().unwrap_or("").to_string();
    if text.is_empty() {
        Err(format!("{} --version returned no version", probe.program.display()))
    } else {
        Ok(text)
    }
}

#[cfg(unix)]
fn wait_with_timeout(mut child: std::process::Child, timeout: Duration) -> Result<std::process::Output, String> {

    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            let output = child.wait_with_output().map_err(|error| error.to_string())?;
            return Ok(std::process::Output { status, ..output });
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("version probe timed out after 3 seconds".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(windows)]
fn wait_with_timeout(mut child: std::process::Child, _timeout: Duration) -> Result<std::process::Output, String> {
    // Native Windows support is outside this crate's systemd service surface; the ordinary bounded
    // CLI timeouts still apply to HTTP, while the external tool owns its version operation here.
    child.wait_with_output().map_err(|error| error.to_string())
}

fn probe_port(config: &ServerConfig) -> PortProbe {
    let host = match config.host {
        BindHost::Lan => "127.0.0.1",
        BindHost::Loopback => config.host.as_str(),
    };
    let base = format!("http://{host}:{}", config.port);
    let client = match Client::builder(base).with_timeout(Duration::from_millis(1500)).build() {
        Ok(client) => client,
        Err(error) => return PortProbe::Other(error.to_string()),
    };
    match client.health() {
        Ok(health) if health.ok => PortProbe::Awui { build: health.build },
        Ok(_) => PortProbe::Other("HTTP 200, not awui".into()),
        Err(awui_client::ClientError::Http { status, .. }) => PortProbe::Other(format!("HTTP {status}, not awui")),
        Err(awui_client::ClientError::Transport(message)) if ["connection refused", "tcp connect error", "os error 111"].iter().any(|needle| message.to_lowercase().contains(needle)) => PortProbe::Free,
        Err(error) => PortProbe::Other(error.to_string()),
    }
}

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

    let probes = harness_probes(&config, env);
    let harnesses = probes.iter().map(|probe| (probe.clone(), probe_harness(probe))).collect();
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
    DoctorInput { config_error, config_file, config, harnesses, workspace_warnings: warnings, workspace_roots, state_error, state_mode, port }
}

/// Keep report order stable between plain text and JSON.
pub fn evaluate(input: &DoctorInput) -> Vec<Check> {
    let mut checks = Vec::new();
    checks.push(match &input.config_error {
        Some(error) => Check::new("Config", CheckStatus::Fail, error),
        None => Check::new("Config", CheckStatus::Ok, input.config_file.as_ref().map(|file| format!("{} is valid", file.display())).unwrap_or_else(|| "no config.yml (defaults and environment)".into())),
    });
    let available = input.harnesses.iter().filter(|(_, result)| result.is_ok()).count();
    for (probe, result) in &input.harnesses {
        match result {
            Ok(version) => checks.push(Check::new(format!("Harness {}", probe.id), CheckStatus::Ok, version)),
            Err(error) => checks.push(Check::new(format!("Harness {}", probe.id), if available > 0 { CheckStatus::Warn } else { CheckStatus::Fail }, error)),
        }
    }
    checks.push(if input.workspace_warnings.is_empty() {
        Check::new("Workspace roots", CheckStatus::Ok, format!("{} usable", input.workspace_roots))
    } else {
        Check::new("Workspace roots", CheckStatus::Warn, input.workspace_warnings.join("; "))
    });
    checks.push(if let Some(error) = &input.state_error {
        Check::new("State folder", CheckStatus::Fail, format!("{}: {error}", input.config.state_dir.display()))
    } else if let Some(mode) = input.state_mode {
        if mode & 0o077 != 0 {
            Check::new("State folder", CheckStatus::Fail, format!("{} has mode {mode:o}; group/other can read it (chmod 700)", input.config.state_dir.display()))
        } else {
            Check::new("State folder", CheckStatus::Ok, format!("{} (mode {mode:o})", input.config.state_dir.display()))
        }
    } else {
        Check::new("State folder", CheckStatus::Fail, format!("{}: cannot be read", input.config.state_dir.display()))
    });
    let where_ = format!("{}:{}", input.config.host.as_str(), input.config.port);
    checks.push(match &input.port {
        PortProbe::Free => Check::new("Port", CheckStatus::Ok, format!("{where_} is free")),
        PortProbe::Awui { build } => Check::new("Port", CheckStatus::Ok, format!("awui is running on {where_}{}", build.as_ref().map(|build| format!(" (build {build})")).unwrap_or_default())),
        PortProbe::Other(detail) => Check::new("Port", CheckStatus::Fail, format!("{where_} is held by something else ({detail})")),
    });
    let exposed = input.config.host.is_lan() || !input.config.allowed_hosts.is_empty();
    if exposed {
        let credentials = input.config.login.is_some() || input.config.credentials_file.is_file();
        checks.push(if credentials {
            Check::new("Remote access", CheckStatus::Ok, "reachable beyond this machine; a password is configured")
        } else {
            Check::new("Remote access", CheckStatus::Warn, "reachable beyond this machine but no password is configured (`awui set-password`)")
        });
    }
    checks
}

/// Exactly the reference's marks and one final failure/warning count.
pub fn render(checks: &[Check]) -> String {
    let mut lines = checks.iter().map(|check| format!("{} {}: {}", match check.ok { CheckStatus::Ok => "✓", CheckStatus::Warn => "!", CheckStatus::Fail => "✗" }, check.name, check.detail)).collect::<Vec<_>>();
    let bad = checks.iter().filter(|check| check.ok == CheckStatus::Fail).count();
    let warnings = checks.iter().filter(|check| check.ok == CheckStatus::Warn).count();
    let problems = if bad > 0 { format!("{bad} problem{}", if bad == 1 { "" } else { "s" }) } else { "No problems".into() };
    lines.push(format!("{problems}, {warnings} warning{}", if warnings == 1 { "" } else { "s" }));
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
            harnesses: vec!["fake".into()], launch: Vec::new(), acp_agents: Vec::new(), config_dir: None, theme_file: PathBuf::from("/tmp/theme.yml"), theme_file_explicit: false,
            state_dir: PathBuf::from("/tmp"), home: PathBuf::from("/tmp"),
        }
    }

    #[test]
    fn marks_summary_and_remote_authentication_do_not_leak_credentials() {
        let mut input = DoctorInput { config_error: None, config_file: None, config: config(), harnesses: Vec::new(), workspace_warnings: Vec::new(), workspace_roots: 1, state_error: None, state_mode: Some(0o700), port: PortProbe::Free };
        assert!(render(&evaluate(&input)).ends_with("No problems, 0 warnings"));
        input.state_mode = Some(0o755);
        assert!(render(&evaluate(&input)).contains("✗ State folder"));
        assert_eq!(evaluate(&input).iter().filter(|check| check.ok == CheckStatus::Fail).count(), 1);
        input.state_mode = Some(0o700);
        input.config.host = BindHost::Lan;
        assert!(render(&evaluate(&input)).contains("no password is configured"));
        assert!(!render(&evaluate(&input)).contains("password="));
    }

    #[test]
    fn an_unavailable_harness_alone_fails_but_not_beside_a_working_one() {
        let make = |id: &str| HarnessProbe { id: id.into(), display_name: id.into(), program: PathBuf::from("missing"), args: vec![], directory: None };
        let mut input = DoctorInput { config_error: None, config_file: None, config: config(), harnesses: vec![(make("fake"), Ok("fake-1".into())), (make("pi"), Err("not found".into()))], workspace_warnings: Vec::new(), workspace_roots: 1, state_error: None, state_mode: Some(0o700), port: PortProbe::Free };
        assert_eq!(input.harnesses.iter().filter(|(_, result)| result.is_ok()).count(), 1);
        assert_eq!(evaluate(&input).iter().find(|check| check.name == "Harness pi").unwrap().ok, CheckStatus::Warn);
        let _ = input.harnesses.remove(0);
        assert_eq!(evaluate(&input).iter().find(|check| check.name == "Harness pi").unwrap().ok, CheckStatus::Fail);
    }
}
