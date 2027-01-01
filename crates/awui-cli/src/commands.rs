//! Top-level command routing, independent of the web server's listener lifecycle.
//! Server flags remain awui-serve's own; these commands never inherit --port or
//! --state-dir implicitly because that would make a client invocation ambiguous.
use std::io::Write;

use awui_core::config::Env;

use crate::{CliContext, CliOptions};

/// Extra options reserved for embedding callers; process dispatch uses CliOptions.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub cli: CliOptions,
}

/// The server's no-argument startup remains untouched and no unknown word falls through to it.
pub fn is_subcommand(command: &str) -> bool {
    matches!(command, "run" | "send" | "wait" | "chats" | "mcp" | "render" | "inspect" | "logs" | "attach" | "computer" | "doctor" | "install" | "uninstall" | "update" | "setup" | "desktop" | "jobwatch" | "tui" | "tern" | "--tern")
}

/// Run a recognized command. Its exit code stays small and portable for std::process::ExitCode.
pub fn run_command(
    args: &[String],
    env: &Env,
    context: CliContext<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, String> {
    let Some(name) = args.first() else {
        return Err("expected a CLI command".into());
    };
    let code = match name.as_str() {
        "run" | "send" | "wait" | "chats" | "inspect" | "logs" | "attach" => crate::headless::run(args, env, context, out, err)?,
        "computer" => crate::computer::run(&args[1..], env, out, err)?,
        "peer" => crate::computer::retired_peer(out)?,
        "doctor" => crate::doctor::run(&args[1..], env, out, err),
        "setup" if args.get(1).is_some_and(|word| word == "mcp") => crate::mcp_setup::run(&args[1..], env, context.current_exe, out, err),
        "setup" => crate::setup::run(&args[1..], env, context.options, context.current_exe, out, err),
        "desktop" => crate::desktop::run(&args[1..], env, context.current_exe, out, err),
        "jobwatch" => crate::jobwatch::run(&args[1..], env, context.working_dir, out, err),
        "tui" | "tern" | "--tern" => {
            let Some(request) = crate::clients::client_command(args, "awui") else { return Err("cannot select the native client".into()) };
            crate::clients::run(&request, context.current_exe, env, &mut crate::clients::ProcessSpawner, err)
        }
        "mcp" => crate::mcp::run_stdio(),
        // The render server: awui-harness's MCP stdio bridge for the chat's own page tools.
        "render" => awui_harness::render_transport::run_stdio(),
        "update" => crate::update::run(&args[1..], env, context.options, out, err),
        "install" | "uninstall" => crate::service::run(args, env, context.options, context.current_exe, out, err),
        _ => return Err(format!("unknown command {name}")),
    };
    Ok(code)
}
