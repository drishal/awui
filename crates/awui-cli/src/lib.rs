//! The Rust binary's machine-maintenance and headless commands.
//! Each family has its own parsing and IO boundary; `awui-serve` dispatches to
//! this library before constructing a server, so a client command never starts
//! a harness, and ordinary server startup pays no CLI-specific work.
mod clients;
mod commands;
mod computer;
mod desktop;
mod doctor;
mod headless;
mod jobwatch;
mod mcp;
pub mod mcp_inventory;
mod mcp_setup;
mod service;
mod setup;
mod system;
mod update;

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use awui_core::config::Env;
pub use commands::{RunOptions, is_subcommand, run_command};
pub use computer::retired_peer;
pub use doctor::{Check, CheckStatus, DoctorContext, DoctorInput, evaluate as evaluate_doctor, gather as gather_doctor, render as render_doctor, run as run_doctor};
pub use headless::{Command, DEFAULT_WAIT_SECONDS, EXIT_FAILED, EXIT_OK, EXIT_TIMEOUT, EXIT_USAGE, Outcome, is_health, live_chats, outcome_of, parse_command};
pub use service::{InstallOptions, Systemctl, UninstallOptions, default_unit_dir, install_service, uninstall_service, unit_for};

/// A separate unit directory keeps a test or a staging install away from the person's services.
#[derive(Debug, Clone, Default)]
pub struct CliOptions {
    pub systemctl: Option<PathBuf>,
    pub unit_dir: Option<PathBuf>,
}

impl CliOptions {
    pub fn from_process() -> Self {
        let get = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| !path.as_os_str().is_empty());
        Self {
            systemctl: get("AWUI_SYSTEMCTL_BIN"),
            unit_dir: get("AWUI_SERVICE_UNIT_DIR"),
        }
    }
}

/// Constructor-injected environment and path options, with process streams at the outer edge.
#[derive(Clone, Copy)]
pub struct CliContext<'a> {
    pub options: &'a CliOptions,
    pub current_exe: &'a Path,
    pub working_dir: &'a Path,
}

/// Stream IO returns I/O failures instead of silently losing a command's report.
fn with_streams(exit: impl FnOnce(&mut dyn Write, &mut dyn Write) -> u8) -> u8 {
    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut err = BufWriter::new(std::io::stderr().lock());
    let code = exit(&mut out, &mut err);
    let result = out.flush().and_then(|()| err.flush());
    if let Err(error) = result {
        let _ = writeln!(std::io::stderr(), "awui: cannot write command output: {error}");
        return EXIT_FAILED;
    }
    code
}

/// Whether this process was asked for a client, by a word, by `--tern`, or by the name it was started under.
pub fn names_client(args: &[String]) -> bool {
    clients::client_command(args, std::env::args().next().as_deref().unwrap_or("awui")).is_some()
}

/// Only the dispatcher calls this: its argument is already known to be a CLI command.
pub fn run_from_process(args: &[String], options: &CliOptions) -> u8 {
    let env = Env::from_process();

    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("awui-serve"));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Some(request) = clients::client_command(args, std::env::args().next().as_deref().unwrap_or("awui")) {
        return clients::run(&request, &exe, &env, &mut clients::ProcessSpawner, &mut std::io::stderr());
    }
    let context = CliContext { options, current_exe: &exe, working_dir: &cwd };
    with_streams(|out, err| match run_command(args, &env, context, out, err) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "awui: {error}");
            EXIT_FAILED
        }
    })
}

/// A small process-environment-independent entry for unit tests and future native clients.
pub fn run_with_io(
    args: &[String],
    env: &Env,
    context: CliContext<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match run_command(args, env, context, out, err) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "awui: {error}");
            EXIT_FAILED
        }
    }
}

/// The ordinary executable's error text is never a service operation's hidden request.
pub(crate) fn write_error(err: &mut dyn Write, error: impl std::fmt::Display) {
    let _ = writeln!(err, "awui: {error}");
}

/// A program for a test to run, written by a process of its own: were it open for writing here, a child another test
/// starts at that moment would inherit the open file, and Linux would refuse to run it ("Text file busy").
#[cfg(test)]
fn write_program(path: &Path, text: impl AsRef<[u8]>) {
    if cfg!(not(unix)) {
        std::fs::write(path, text).unwrap();
        return;
    }
    let source = path.with_extension("source");
    std::fs::write(&source, text).unwrap();
    assert!(std::process::Command::new("install").args(["-m", "755"]).arg(&source).arg(path).status().unwrap().success());
    std::fs::remove_file(source).unwrap();
}
