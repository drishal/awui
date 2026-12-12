//! `awui computer`: owner-only management of linked computers through the running server.
//! The CLI never edits pins or identity files: a code goes to the target's owner, and
//! the home server's routes remain the single source of truth. Sharing the table parsers
//! with the tests catches a flag that parses but is never sent to the server.
use std::io::Write;

use awui_client::{Client, ClientError, Computer, ComputerLevel, ComputerPatch, ComputerState, ComputersResponse, PairingRequest};
use awui_core::config::Env;
use serde::Serialize;
use serde_json::Value;

use crate::headless::{EXIT_FAILED, EXIT_OK, EXIT_USAGE};

const USAGE: &str = "awui computer: manage the running server's linked computers

Usage:
  awui computer status [--json]
  awui computer list [--json]
  awui computer code [--level run --folder ~/code --ttl 10m] [--json]
  awui computer link <code>
  awui computer unlink <name>
  awui computer pause <name>
  awui computer resume <name>
  awui computer log [<name>] [--tail N] [--json]

status reports this computer and its linked computers. list reports just the linked rows.
code mints one single-use linking code on this computer; link redeems one on the joining
computer. pause and resume change this side's links without losing its pins.
log reads the local bounded audit events, optionally narrowed to one computer; it never prints prompts or credentials.

A computer may be named by its name, nickname, short id, or unambiguous fingerprint prefix.
The server is found at $AWUI_URL or its state folder's endpoint file; no server is started.

Levels: none, see, run, full (default run). Durations use s, m, h, or d, e.g. 10m or 1h.
Exit codes: 0 success, 1 server or request failure, 2 usage error.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat { Text, Json }

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help,
    Status(OutputFormat),
    List(OutputFormat),
    Code { level: ComputerLevel, folders: Vec<String>, ttl: Option<String>, format: OutputFormat },
    Link(String),
    Unlink(String),
    Pause(String),
    Resume(String),
    Log { name: Option<String>, tail: Option<usize>, format: OutputFormat },
}

fn value(args: &[String], at: usize) -> Result<String, String> {
    args.get(at).filter(|value| !value.is_empty()).cloned().ok_or_else(|| format!("{} needs a value", args[at - 1]))
}

fn parse_level(value: &str) -> Result<ComputerLevel, String> {
    match value.to_ascii_lowercase().as_str() {
        "none" | "not-allowed" | "not_allowed" => Ok(ComputerLevel::NotAllowed),
        "see" | "see-sessions" | "see_sessions" => Ok(ComputerLevel::SeeSessions),
        "run" | "run-agents" | "run_agents" => Ok(ComputerLevel::RunAgents),
        "full" | "full-control" | "full_control" => Ok(ComputerLevel::FullControl),
        _ => Err(format!("unknown level {value} (none, see, run, or full)")),
    }
}

fn simple(args: &[String], command: &str) -> Result<OutputFormat, String> {
    let mut format = OutputFormat::Text;
    for argument in args {
        match argument.as_str() {
            "--json" => format = OutputFormat::Json,
            value => return Err(format!("{command} takes only --json (unknown option {value})")),
        }
    }
    Ok(format)
}

fn take_one(args: &[String], command: &str) -> Result<String, String> {
    match args {
        [name] if !name.is_empty() && !name.starts_with('-') => Ok(name.clone()),
        [name, ..] if name.starts_with('-') => Err(format!("unknown option {name}")),
        [] => Err(format!("{command} needs a computer name")),
        _ => Err(format!("{command} takes one computer name")),
    }
}

/// Parse every flag a command owns, without treating a bare number as a computer name.
pub fn parse_command(args: &[String]) -> Result<Command, String> {
    let Some((name, args)) = args.split_first() else { return Ok(Command::Help) };
    if name == "--help" || name == "-h" || args.iter().any(|argument| matches!(argument.as_str(), "--help" | "-h")) { return Ok(Command::Help); }
    match name.as_str() {
        "status" => simple(args, "status").map(Command::Status),
        "list" => simple(args, "list").map(Command::List),
        "code" => {
            let mut level = ComputerLevel::RunAgents;
            let mut folders = Vec::new();
            let mut ttl = None;
            let mut format = OutputFormat::Text;
            let mut at = 0;
            while at < args.len() {
                let argument = &args[at];
                match argument.as_str() {
                    "--level" => { at += 1; level = parse_level(&value(args, at)?)?; }
                    "--folder" => { at += 1; folders.push(value(args, at)?); }
                    "--ttl" => { at += 1; ttl = Some(value(args, at)?); }
                    "--json" => format = OutputFormat::Json,
                    _ if argument.starts_with('-') => return Err(format!("unknown option {argument}")),
                    _ => return Err(format!("unexpected word {argument}")),
                }
                at += 1;
            }
            // Validate with a bounded check; the server is the authority for the requested window.
            if let Some(ttl) = ttl.as_deref() { parse_ttl(ttl)?; }
            if folders.len() > 64 { return Err("at most 64 folders may be granted".into()); }
            Ok(Command::Code { level, folders, ttl, format })
        }
        "link" => take_one(args, "link").map(Command::Link),
        "unlink" => take_one(args, "unlink").map(Command::Unlink),
        "pause" => take_one(args, "pause").map(Command::Pause),
        "resume" => take_one(args, "resume").map(Command::Resume),
        "log" => {
            let mut name = None;
            let mut tail = None;
            let mut format = OutputFormat::Text;
            let mut at = 0;
            while at < args.len() {
                let argument = &args[at];
                match argument.as_str() {
                    "--tail" => {
                        at += 1;
                        let text = value(args, at)?;
                        let count = text.parse::<usize>().ok().filter(|count| *count > 0 && *count <= 100).ok_or_else(|| "--tail takes a whole number from 1 to 100".to_string())?;
                        tail = Some(count);
                    }
                    "--json" => format = OutputFormat::Json,
                    _ if argument.starts_with('-') => return Err(format!("unknown option {argument}")),
                    _ if name.is_some() => return Err(format!("unexpected word {argument}")),
                    _ => name = Some(argument.clone()),
                }
                at += 1;
            }
            Ok(Command::Log { name, tail, format })
        }
        _ => Err(format!("unknown computer command {name}")),
    }
}

/// A duration must be finite and positive before it leaves this process.
fn parse_ttl(value: &str) -> Result<u64, String> {
    let split = value.find(|character: char| !character.is_ascii_digit()).unwrap_or(value.len());
    let number = value[..split].parse::<u64>().ok().filter(|number| *number > 0).ok_or_else(|| "--ttl takes a positive whole duration, such as 10m".to_string())?;
    let multiplier = match &value[split..] { "s" => 1, "m" => 60, "h" => 60 * 60, "d" => 60 * 60 * 24, _ => return Err("--ttl takes s, m, h, or d (for example 10m)".into()) };
    number.checked_mul(multiplier).filter(|seconds| (30..=24 * 60 * 60).contains(seconds)).ok_or_else(|| "--ttl must be between 30s and 24h".into())
}

fn error(error: ClientError) -> String {
    match error {
        ClientError::Transport(message) => format!("cannot reach the awui server: {message}"),
        ClientError::Decode(message) => format!("the server's answer could not be read: {message}"),
        ClientError::Http { message, .. } => message,
    }
}

fn server_client(environment: &Env) -> Result<Client, String> {
    // AWUI_URL is explicit and authoritative: never silently operate on another server.
    if let Some(url) = environment.get("AWUI_URL").map(str::trim).filter(|url| !url.is_empty()) { return Client::builder(url.trim_end_matches('/')).build().map_err(error); }
    // Reuse the ordinary headless resolver's health check and recorded-port lookup.
    // The health check belongs to that resolver, not to this command's management call.
    crate::headless::find_server(environment).map(|(_, client)| client)
}

fn exact_or_unique<'a>(response: &'a ComputersResponse, name: &str) -> Result<&'a Computer, String> {
    let lowered = name.to_ascii_lowercase();
    let exact = response.computers.iter().filter(|computer| computer.id == name || computer.name.eq_ignore_ascii_case(name) || computer.nickname.as_deref().is_some_and(|nickname| nickname.eq_ignore_ascii_case(name))).collect::<Vec<_>>();
    if let [one] = exact.as_slice() { return Ok(one); }
    if !exact.is_empty() { return Err(format!("computer name {name:?} is ambiguous; use its short id")); }
    let prefix = response.computers.iter().filter(|computer| computer.id.starts_with(&lowered) || computer.extra.get("fingerprint").and_then(Value::as_str).is_some_and(|fingerprint| fingerprint.to_ascii_lowercase().starts_with(&lowered))).collect::<Vec<_>>();
    match prefix.as_slice() { [one] => Ok(one), [] => Err(format!("no linked computer called {name:?}; use `awui computer list`")), _ => Err(format!("computer name {name:?} is ambiguous; use more of its id")) }
}

fn state(computer: &Computer) -> &'static str {
    match computer.state { ComputerState::Online => "online", ComputerState::Offline => "offline", ComputerState::Paused => "paused", ComputerState::IdentityChanged => "identity changed" }
}

fn level_text(level: ComputerLevel) -> &'static str {
    match level { ComputerLevel::NotAllowed => "not allowed", ComputerLevel::SeeSessions => "see sessions", ComputerLevel::RunAgents => "run agents", ComputerLevel::FullControl => "full control" }
}

fn write_json(out: &mut dyn Write, value: &impl Serialize) -> Result<(), String> {
    writeln!(out, "{}", serde_json::to_string_pretty(value).map_err(|error| error.to_string())?).map_err(|error| error.to_string())
}

fn list(response: &ComputersResponse, format: OutputFormat, out: &mut dyn Write) -> Result<(), String> {
    if format == OutputFormat::Json { return write_json(out, &response.computers); }
    if response.computers.is_empty() { writeln!(out, "No linked computers.").map_err(|error| error.to_string())?; return Ok(()); }
    for computer in &response.computers {
        let name = computer.nickname.as_deref().unwrap_or(&computer.name);
        let nickname = computer.nickname.as_ref().map(|_| format!(" ({})", computer.name)).unwrap_or_default();
        writeln!(out, "{name}{nickname}\t{}\t{}\t{}", state(computer), level_text(computer.grant.level), computer.id).map_err(|error| error.to_string())?;
        if !computer.grant.folders.is_empty() { writeln!(out, "  folders: {}", computer.grant.folders.join(", ")).map_err(|error| error.to_string())?; }
    }
    Ok(())
}

fn status(response: &ComputersResponse, format: OutputFormat, out: &mut dyn Write) -> Result<(), String> {
    if format == OutputFormat::Json { return write_json(out, response); }
    let this = &response.this_computer;
    writeln!(out, "This computer: {} ({})", this.name, if this.enabled { "linked computers on" } else { "linked computers off" }).map_err(|error| error.to_string())?;
    writeln!(out, "Fingerprint: {}", this.fingerprint).map_err(|error| error.to_string())?;
    writeln!(out, "Reachable on: {}", this.reachable_on.as_deref().unwrap_or("automatic")).map_err(|error| error.to_string())?;
    writeln!(out, "Link listener: {}", this.address.as_deref().unwrap_or("not bound (open a code window or link a computer)")).map_err(|error| error.to_string())?;
    list(response, OutputFormat::Text, out)
}

fn show_link(computer: &Computer, verb: &str, out: &mut dyn Write) -> Result<(), String> {
    writeln!(out, "{verb} {} ({}) — {}", computer.name, computer.id, state(computer)).map_err(|error| error.to_string())
}

fn execute(command: &Command, env: &Env, out: &mut dyn Write) -> Result<u8, String> {
    match command {
        Command::Help => { writeln!(out, "{USAGE}").map_err(|error| error.to_string())?; Ok(EXIT_OK) }
        Command::Status(format) => { let response = server_client(env)?.computers().map_err(error)?; status(&response, *format, out)?; Ok(EXIT_OK) }
        Command::List(format) => { let response = server_client(env)?.computers().map_err(error)?; list(&response, *format, out)?; Ok(EXIT_OK) }
        Command::Code { level, folders, ttl, format } => {
            let response = server_client(env)?.open_pairing(&PairingRequest { level: *level, folders: expand_folders(folders, env), ttl: ttl.as_deref().map(parse_ttl).transpose()? }).map_err(error)?;
            if *format == OutputFormat::Json { write_json(out, &response)?; } else { writeln!(out, "{}", response.code).map_err(|error| error.to_string())?; }
            Ok(EXIT_OK)
        }
        Command::Link(code) => { let computer = server_client(env)?.link_computer(code).map_err(error)?; show_link(&computer, "Linked with", out)?; Ok(EXIT_OK) }
        Command::Unlink(name) => { let client = server_client(env)?; let computers = client.computers().map_err(error)?; let computer = exact_or_unique(&computers, name)?; client.unlink_computer(&computer.id).map_err(error)?; writeln!(out, "Unlinked {} ({}).", computer.name, computer.id).map_err(|error| error.to_string())?; Ok(EXIT_OK) }
        Command::Pause(name) | Command::Resume(name) => {
            let client = server_client(env)?;
            let paused = matches!(command, Command::Pause(_));
            let computers = client.computers().map_err(error)?;
            let computer = exact_or_unique(&computers, name)?;
            let patched = client.patch_computer(&computer.id, &ComputerPatch { paused: Some(paused), ..Default::default() }).map_err(error)?;
            show_link(&patched, if paused { "Paused" } else { "Resumed" }, out)?; Ok(EXIT_OK)
        }
        Command::Log { name, tail, format } => {
            let client = server_client(env)?;
            let computers = client.computers().map_err(error)?;
            let computer = name.as_deref().map(|name| exact_or_unique(&computers, name)).transpose()?;
            let mut all = Vec::new();
            // L4's activity route resolves one stored computer; without a filter the sole linked row is the useful log.
            let selected = match computer { Some(computer) => computer, None if computers.computers.len() == 1 => &computers.computers[0], None => return Err("log needs a computer name until one computer is linked".into()) };
            let id = &selected.id;
            let activity = client.computer_activity(id).map_err(error)?;
            all.extend(activity.get("events").and_then(Value::as_array).cloned().unwrap_or_default());
            // L4 returns newest-first and caps its read at 100 events before this client-side tail.
            let mut events = all.into_iter().rev().take(tail.unwrap_or(20)).collect::<Vec<_>>();
            events.reverse();
            if *format == OutputFormat::Json { write_json(out, &events)?; } else if events.is_empty() { writeln!(out, "No audit events{}.", format!(" for {}", selected.name)).map_err(|error| error.to_string())?; } else { for event in events { writeln!(out, "{}", serde_json::to_string(&event).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?; } }
            Ok(EXIT_OK)
        }
    }
}

fn expand_folders(folders: &[String], env: &Env) -> Vec<String> {
    let home = env.get("HOME").map(str::trim).filter(|home| !home.is_empty()).map(str::to_string);
    folders.iter().map(|folder| if folder == "~" { home.clone().unwrap_or_else(|| folder.clone()) } else if let Some(rest) = folder.strip_prefix("~/") { home.as_ref().map(|home| format!("{home}/{rest}")).unwrap_or_else(|| folder.clone()) } else { folder.clone() }).collect()
}

/// The old `awui peer` surface is retired in favour of `awui computer`: it prints the one
/// hand-off line and exits 2 without reaching a server.
pub fn retired_peer(out: &mut dyn Write) -> Result<u8, String> {
    writeln!(out, "awui peer is retired: use awui computer").map_err(|error| error.to_string())?;
    Ok(EXIT_USAGE)
}

pub(crate) fn run(args: &[String], env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, String> {
    let command = match parse_command(args) {
        Ok(command) => command,
        Err(error) => { crate::write_error(err, error); crate::write_error(err, USAGE); return Ok(EXIT_USAGE); }
    };
    match execute(&command, env, out) {
        Ok(code) => Ok(code),
        Err(message) => { crate::write_error(err, message); Ok(EXIT_FAILED) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> { words.iter().map(|word| (*word).into()).collect() }

    #[test]
    fn parses_owner_commands_and_rejects_silent_wrong_flags() {
        assert_eq!(parse_command(&args(&["code", "--level", "run", "--folder", "~/code", "--ttl", "10m"])).unwrap(), Command::Code { level: ComputerLevel::RunAgents, folders: vec!["~/code".into()], ttl: Some("10m".into()), format: OutputFormat::Text });
        assert_eq!(parse_command(&args(&["log", "Desk", "--tail", "3"])).unwrap(), Command::Log { name: Some("Desk".into()), tail: Some(3), format: OutputFormat::Text });
        assert_eq!(parse_command(&args(&["pause", "Desk"])).unwrap(), Command::Pause("Desk".into()));
        assert_eq!(parse_command(&args(&["log", "--tail", "2"])).unwrap(), Command::Log { name: None, tail: Some(2), format: OutputFormat::Text });
        for bad in [vec!["code", "--ttl", "10minutes"], vec!["log", "Desk", "--tail", "0"], vec!["unlink"], vec!["status", "Desk"], vec!["link", "--json", "code"]] { assert!(parse_command(&args(&bad)).is_err(), "accepted {bad:?}"); }
    }

    #[test]
    fn ttl_is_bounded_and_does_not_tolerate_a_partial_number() {
        assert_eq!(parse_ttl("10m"), Ok(600));
        assert_eq!(parse_ttl("30s"), Ok(30));
        assert_eq!(parse_ttl("24h"), Ok(86_400));
        assert_eq!(expand_folders(&["~/code".into()], &Env::from_pairs(&[("HOME", "/home/test")])), vec!["/home/test/code"]);
        assert_eq!(parse_ttl("1d"), Ok(86_400));
        for bad in ["10", "0s", "10minutes", "600.5s", "2d", "-1m", "NaN"] { assert!(parse_ttl(bad).is_err(), "{bad}"); }
    }
}
