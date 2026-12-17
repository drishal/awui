//! `setup mcp [--json] [--apply [harness]] [--yes]` (src/server/mcp-setup.ts): what each
//! harness needs before awui's own tools reach its chats, and the one harness (Hermes) whose
//! step is its own command. Most adapters hand a chat its server themselves, so the user
//! configures nothing; Hermes mounts MCP servers only from its own config, so awui prints one
//! command and, with `--apply`, runs it after asking. Nothing here edits a harness's config.
//!
//! The builder and renderer are pure (unit-tested against fake probes), the probing is
//! bounded and calls no model, and the apply decision is a closure rather than terminal code,
//! so only the outer `run` touches stdin.
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use awui_core::config::{Env, ServerConfig, config_dir, load_config};
use awui_core::user_config::read_user_config;
use serde::Serialize;

/// Bounds for a harness's own commands: a list may take this long, and its output is cut here.
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
const APPLY_TIMEOUT: Duration = Duration::from_secs(120);
const EXIT_USAGE: u8 = 64;
const EXIT_CONFIG: u8 = 78;

const MCP_SETUP_HELP: &str = "awui setup mcp [--json] [--apply [harness]] [--yes]

Prints how awui's own tools (render_html, delegate_task, …) reach each harness's
chats: automatic, per chat, or one entry in the harness's own config.

  --json             the same data, for scripts
  --apply [harness]  run the one-time step with the harness's own command (today:
                     Hermes), after asking; --yes answers the question for scripts
  --yes, -y          do not ask, only with --apply
  --help, -h         this help

Nothing here edits a harness's config: --apply runs the command that harness itself
provides, and an entry already there is never overwritten.";

/// How one harness's chats get awui's tools: `automatic` (its adapter passes them, per chat)
/// or `one-time` (one entry in the harness's own config).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpSetupKind {
    Automatic,
    OneTime,
}

/// What a harness's own config already holds for awui, as its own list command showed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Missing,
    Ours,
    Other,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OneTimeExisting {
    pub verdict: Verdict,
    /// The entry's own line from that list (`awui mcp`, a truncated cell, another command).
    pub transport: Option<String>,
    /// Why the list could not be read, for `unknown`.
    pub reason: Option<String>,
}

impl OneTimeExisting {
    fn missing() -> Self {
        Self { verdict: Verdict::Missing, transport: None, reason: None }
    }
    fn unknown(reason: impl Into<String>) -> Self {
        Self { verdict: Verdict::Unknown, transport: None, reason: Some(reason.into()) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSetupEntry {
    pub harness_id: String,
    pub display_name: String,
    /// False when the harness is not installed here: the report says so and prints no instruction.
    pub installed: bool,
    pub kind: McpSetupKind,
    /// One sentence: how the tools arrive, or what the one-time step does.
    pub detail: String,
    /// The one-time step as a runnable command, its own executable first; empty for an automatic harness.
    pub argv: Vec<String>,
    /// What its own config already holds; None for an automatic harness.
    pub existing: Option<OneTimeExisting>,
}

/// What `hermes mcp list` said about an entry named `awui`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HermesMcpList {
    Unknown(String),
    Known(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeCommand {
    pub command: String,
    /// "this binary", "the awui on your PATH", …
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct McpSetupReport {
    pub bridge: Option<BridgeCommand>,
    pub entries: Vec<McpSetupEntry>,
    /// A footer about this machine (no Node for the stdio bridges), or None.
    pub note: Option<String>,
}

/// A harness the report describes: id, name, and whether it is installed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessFacts {
    pub id: String,
    pub display_name: String,
    pub installed: bool,
}

/// Every machine fact the report needs, so the builder stays pure.
#[derive(Debug, Clone)]
pub struct McpSetupInput {
    pub harnesses: Vec<HarnessFacts>,
    pub bridge: Option<BridgeCommand>,
    /// The Hermes CLI to run (config.yml's `harnesses.hermes.command`, else `hermes`).
    pub hermes_bin: String,
    pub hermes: HermesMcpList,
    /// A Node on the PATH for the harnesses that run a bridge program; None when there is none.
    pub node: Option<PathBuf>,
}

impl Serialize for BridgeCommand {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut map = serializer.serialize_struct("BridgeCommand", 2)?;
        map.serialize_field("command", &self.command)?;
        map.serialize_field("source", &self.source)?;
        map.end()
    }
}

impl McpSetupInput {
    fn node_missing(&self) -> bool {
        self.node.is_none()
    }
}

/// How each harness gets awui's tools, in its adapter's own terms. A harness not in this
/// table is reported as having nothing known.
fn how(id: &str) -> Option<&'static str> {
    Some(match id {
        "pi" => "an `-e` extension loaded on the chat's command line",
        "omp" => "an `-e` extension loaded on the chat's command line",
        "claude" => "`--mcp-config` on the chat's command line: awui's HTTP MCP endpoint, or the stdio bridge",
        "codex" => "`-c mcp_servers.*` flags on the chat's command line: awui's HTTP MCP endpoint, or the stdio bridge",
        "dsh" => "the session's `mcpServers` entry: awui's HTTP MCP endpoint, or the stdio bridge",
        "grok" => "the session's `mcpServers` entry, on `session/new` and `session/load`",
        "opencode" => "registered on its own shared server per chat, scoped by that session's permission rules",
        "awui" => "its own read-only chat loads `render_html` and `eval_python`; the orchestration tools are withheld by design",
        _ => return None,
    })
}

/// Why Hermes is the one manual step, said the same way everywhere.
const HERMES_WHY: &str = "Hermes mounts MCP servers only from its own config, and one gateway owns its whole profile: awui cannot give a single chat its two variables there yet, so this entry is inert until it can";

/// The Hermes entry awui asks for: awui's bridge, with the chat's variables interpolated by Hermes itself.
pub fn hermes_setup_argv(hermes_bin: &str, bridge: &str) -> Vec<String> {
    // Hermes expands ${VAR} from the environment of the process that starts the server, so
    // awui passes these placeholders literally: no token is written. `--args` takes every
    // argument after it, so it comes last.
    ["hermes_bin", "mcp", "add", "awui", "--command", bridge, "--env", "AWUI_ORCH_URL=${AWUI_ORCH_URL}", "AWUI_ORCH_TOKEN=${AWUI_ORCH_TOKEN}", "--args", "mcp"]
        .into_iter()
        .map(|word| if word == "hermes_bin" { hermes_bin.to_string() } else { word.to_string() })
        .collect()
}

/// `hermes mcp list`, parsed: the transport cell of the row named `awui`. The table truncates
/// a long command, so a transport is only compared when it is whole.
pub fn parse_hermes_mcp_list(text: &str) -> (bool, Option<String>) {
    for line in text.split('\n') {
        let cells: Vec<&str> = split_columns(line.trim());
        if cells.first().copied() == Some("awui") {
            return (true, cells.get(1).map(|cell| cell.to_string()));
        }
    }
    (false, None)
}

/// Split on runs of two or more spaces, as the table's own columns are laid out.
fn split_columns(line: &str) -> Vec<&str> {
    let mut cells = Vec::new();
    let mut start = 0;
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b' ' && bytes.get(index + 1) == Some(&b' ') {
            if index > start {
                cells.push(&line[start..index]);
            }
            while bytes.get(index) == Some(&b' ') {
                index += 1;
            }
            start = index;
            continue;
        }
        index += 1;
    }
    if start < line.len() {
        cells.push(&line[start..]);
    }
    cells.into_iter().filter(|cell| !cell.is_empty()).collect()
}

/// Whether a listed transport runs awui's bridge: `awui mcp`, or a path ending in `/awui mcp`.
/// The path is matched whole rather than by splitting on spaces, since a program can live in a
/// folder whose name has one ("/home/u/My Apps/awui").
pub fn is_awui_bridge_transport(transport: Option<&str>) -> bool {
    let Some(transport) = transport else { return false };
    let Some(rest) = transport.trim().to_ascii_lowercase().strip_suffix(" mcp").map(str::to_string) else { return false };
    let rest = match rest.strip_suffix(".exe") {
        Some(rest) => rest.to_string(),
        None => rest,
    };
    rest == "awui" || rest.ends_with("/awui") || rest.ends_with("\\awui")
}

/// The entries, from what the probes found. Pure: every machine fact arrives in the input.
pub fn build(input: &McpSetupInput) -> McpSetupReport {
    let mut entries = Vec::new();
    for harness in &input.harnesses {
        if !harness.installed {
            entries.push(McpSetupEntry {
                harness_id: harness.id.clone(),
                display_name: harness.display_name.clone(),
                installed: false,
                kind: McpSetupKind::Automatic,
                detail: "not installed".into(),
                argv: Vec::new(),
                existing: None,
            });
            continue;
        }
        if harness.id == "hermes" {
            entries.push(McpSetupEntry {
                harness_id: harness.id.clone(),
                display_name: harness.display_name.clone(),
                installed: true,
                kind: McpSetupKind::OneTime,
                detail: HERMES_WHY.into(),
                argv: input.bridge.as_ref().map(|bridge| hermes_setup_argv(&input.hermes_bin, &bridge.command)).unwrap_or_default(),
                existing: Some(hermes_existing(&input.hermes)),
            });
            continue;
        }
        entries.push(McpSetupEntry {
            harness_id: harness.id.clone(),
            display_name: harness.display_name.clone(),
            installed: true,
            kind: McpSetupKind::Automatic,
            detail: how(&harness.id).unwrap_or("nothing known: awui's tools are not wired into this harness").into(),
            argv: Vec::new(),
            existing: None,
        });
    }
    McpSetupReport { bridge: input.bridge.clone(), entries, note: machine_note(input) }
}

fn hermes_existing(list: &HermesMcpList) -> OneTimeExisting {
    let HermesMcpList::Known(transport) = list else {
        let HermesMcpList::Unknown(reason) = list else { unreachable!() };
        return OneTimeExisting::unknown(reason.clone());
    };
    let Some(transport) = transport else { return OneTimeExisting::missing() };
    // A truncated cell cannot be compared: count it as awui's own entry rather than offer to
    // add a second one over a command nobody can read.
    if transport.ends_with('…') || transport.ends_with("...") || is_awui_bridge_transport(Some(transport)) {
        return OneTimeExisting { verdict: Verdict::Ours, transport: Some(transport.clone()), reason: None };
    }
    OneTimeExisting { verdict: Verdict::Other, transport: Some(transport.clone()), reason: None }
}

/// One footer line about something on this machine that changes the answer, or None.
fn machine_note(input: &McpSetupInput) -> Option<String> {
    if input.bridge.is_none() {
        return Some("awui itself cannot be found, so no command can be printed for a harness config: run `awui setup mcp` from the installed `awui`.".into());
    }
    // The native bridge is this Rust executable and needs no Node interpreter.
    let _ = input.node_missing();
    None
}

/// A word a shell can run as-is, quoted only when it must be.
pub fn shell_quote(word: &str) -> String {
    let plain = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '-'));
    if plain { word.to_string() } else { format!("'{}'", word.replace('\'', "'\\''")) }
}

/// The whole command for a one-time step, as a shell would read it.
pub fn command_text(argv: &[String]) -> String {
    argv.iter().map(|word| shell_quote(word)).collect::<Vec<_>>().join(" ")
}

/// One line naming what a one-time entry's own config already holds.
fn existing_words(existing: &OneTimeExisting) -> String {
    match existing.verdict {
        Verdict::Ours => "already set up".into(),
        Verdict::Other => format!("a different entry already exists ({})", existing.transport.as_deref().unwrap_or("unknown command")),
        Verdict::Unknown => format!("could not check ({})", existing.reason.as_deref().unwrap_or("its own list command failed")),
        Verdict::Missing => "not set up yet".into(),
    }
}

/// The report as plain text, for a terminal.
pub fn render(report: &McpSetupReport) -> String {
    let width = report.entries.iter().map(|entry| entry.display_name.chars().count()).max().unwrap_or(0);
    let mut lines = vec![
        "awui's own tools reach a chat through its harness: per chat where the adapter can pass them, else by one entry in the harness's own config.".to_string(),
    ];
    // Which awui a harness config should name, and how it was found: a stale copy on the PATH is a common surprise.
    if let Some(bridge) = &report.bridge {
        lines.push(format!("awui's command for a harness config: {} ({})", bridge.command, bridge.source));
    }
    lines.push(String::new());
    for entry in &report.entries {
        let name = format!("{:<width$}", entry.display_name, width = width);
        if !entry.installed {
            lines.push(format!("  - {name}  not installed"));
            continue;
        }
        if entry.kind == McpSetupKind::Automatic {
            lines.push(format!("  ✓ {name}  automatic: {}", entry.detail));
            continue;
        }
        let existing = entry.existing.clone().unwrap_or(OneTimeExisting { verdict: Verdict::Unknown, transport: None, reason: None });
        lines.push(format!("  {} {name}  one-time setup: {}", if existing.verdict == Verdict::Ours { "✓" } else { "!" }, existing_words(&existing)));
        lines.push(format!("      {}", entry.detail));
        if !entry.argv.is_empty() && existing.verdict != Verdict::Ours {
            lines.push(format!("      {}", command_text(&entry.argv)));
        }
        if !entry.argv.is_empty() && existing.verdict != Verdict::Ours {
            lines.push("      (`awui setup mcp --apply` runs that command after asking)".into());
        }
        if existing.verdict == Verdict::Other {
            lines.push("      (`hermes mcp remove awui` takes the other entry away)".into());
        }
    }
    if let Some(note) = &report.note {
        lines.push(String::new());
        lines.push(format!("  ! {note}"));
    }
    lines.push(String::new());
    lines.push("Nothing here edits a harness's config: a one-time step is the harness's own command.".into());
    lines.join("\n")
}

/// The report as JSON, for scripts: the same data the text names.
pub fn setup_json(report: &McpSetupReport) -> String {
    #[derive(Serialize)]
    struct WithVersion<'a> {
        version: &'static str,
        #[serde(flatten)]
        report: &'a McpSetupReport,
    }
    serde_json::to_string_pretty(&WithVersion { version: env!("CARGO_PKG_VERSION"), report }).unwrap_or_else(|_| "{}".into())
}

/// One child's captured output; both streams are cut at the same cap.
pub struct ExecOutput {
    pub stdout: String,
    /// Tests also assert that a successful child's bounded stderr was drained, not discarded.
    #[cfg(test)]
    pub stderr: String,
}

/// A child's own failure: its stderr is where it says why, and its exit status when it says nothing.
/// Run one bounded command with stdin closed: two reader threads drain both pipes into capped
/// buffers (so a child writing more than a pipe holds cannot deadlock), and the poll loop kills
/// it at the deadline. A non-zero status is an error carrying the child's own stderr words.
pub fn exec_bounded(program: &Path, args: &[String], timeout: Duration) -> Result<ExecOutput, String> {
    match awui_core::process::bounded(program, args, timeout) {
        Ok(output) if output.status.success() => Ok(ExecOutput { stdout: String::from_utf8_lossy(&output.stdout).into_owned(), #[cfg(test)] stderr: String::from_utf8_lossy(&output.stderr).into_owned() }),
        Ok(output) => Err(match String::from_utf8_lossy(&output.stderr).trim().to_string().as_str() {
            "" => format!("{} exited {}", program.display(), output.status),
            words => words.to_string(),
        }),
        Err(error) => Err(error),
    }
}

/// `hermes mcp list` as this report reads it: bounded, no shell, stdin closed so its own prompts cannot wait.
pub fn read_hermes_mcp_list(bin: &Path, timeout: Duration) -> HermesMcpList {
    match exec_bounded(bin, &["mcp".to_string(), "list".to_string()], timeout) {
        Ok(output) => HermesMcpList::Known(parse_hermes_mcp_list(&output.stdout).1),
        Err(error) => HermesMcpList::Unknown(error),
    }
}

/// An exec failure's own words: the harness's stderr, which is where it says why.
fn failure_text(error: &str) -> String {
    let trimmed = error.trim();
    if trimmed.is_empty() { "the command failed".into() } else { trimmed.to_string() }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApplyResult {
    pub ok: bool,
    /// What the one-time step left behind, as its own list now shows it.
    pub existing: OneTimeExisting,
    /// The harness's own words when it failed, or None.
    pub error: Option<String>,
}

/// Run a one-time step through the harness's own CLI: never by editing a config file. An entry
/// that is already there is left alone; one with another command is never overwritten; a step
/// that cannot be checked first is not run at all. `ask` is None when there is nothing to ask
/// on (`--yes` answers it for scripts).
pub fn apply_one_time(
    entry: &McpSetupEntry,
    log: &mut dyn FnMut(&str),
    ask: Option<&mut dyn FnMut(&str) -> bool>,
    timeout: Duration,
) -> ApplyResult {
    let existing = entry.existing.clone().unwrap_or(OneTimeExisting { verdict: Verdict::Unknown, transport: None, reason: None });
    if entry.kind != McpSetupKind::OneTime || entry.argv.is_empty() {
        log(&format!("{}: nothing to set up.", entry.display_name));
        return ApplyResult { ok: true, existing, error: None };
    }
    let command = command_text(&entry.argv);
    match existing.verdict {
        Verdict::Ours => {
            log(&format!("{}: already set up, leaving its own entry alone.", entry.display_name));
            return ApplyResult { ok: true, existing, error: None };
        }
        Verdict::Other => {
            log(&format!("{}: its config already has an entry named awui ({}), and awui will not overwrite it.", entry.display_name, existing.transport.as_deref().unwrap_or("unknown command")));
            log(&format!("Remove it with `{} mcp remove awui` and run this again.", entry.argv.first().map(String::as_str).unwrap_or("hermes")));
            return ApplyResult { ok: false, existing, error: None };
        }
        Verdict::Unknown => {
            log(&format!("{}: could not read its own MCP list ({}), so nothing was run.", entry.display_name, existing.reason.as_deref().unwrap_or("the list command failed")));
            let reason = existing.reason.clone();
            return ApplyResult { ok: false, existing, error: reason };
        }
        Verdict::Missing => {}
    }
    log(&format!("  {command}"));
    let Some(ask) = ask else {
        log("Not run: no terminal to ask on. Use --yes in a script.");
        return ApplyResult { ok: false, existing, error: None };
    };
    if !ask(&command) {
        log("Not run.");
        return ApplyResult { ok: false, existing, error: None };
    }
    let bin = PathBuf::from(entry.argv.first().map(String::as_str).unwrap_or("hermes"));
    if let Err(error) = exec_bounded(&bin, &entry.argv[1..], timeout) {
        let text = failure_text(&error);
        log(&format!("{}: its own command failed: {text}", entry.display_name));
        return ApplyResult { ok: false, existing, error: Some(text) };
    }
    let after = read_hermes_mcp_list(&bin, PROBE_TIMEOUT);
    let landed = hermes_existing(&after);
    if landed.verdict != Verdict::Ours {
        let text = match &after {
            HermesMcpList::Known(transport) => format!("its list does not show the entry ({})", transport.as_deref().unwrap_or("no row named awui")),
            HermesMcpList::Unknown(reason) => reason.clone(),
        };
        log(&format!("{}: the command ran, but {text}", entry.display_name));
        return ApplyResult { ok: false, existing: landed, error: Some(text) };
    }
    log(&format!("✓ {}: saved to its own config ({}).", entry.display_name, landed.transport.as_deref().unwrap_or("awui")));
    // The bridge is inert outside awui, so this connects and discovers no tool; a failure here
    // is the harness's own words about an entry it cannot run.
    match exec_bounded(&bin, &["mcp".into(), "test".into(), "awui".into()], timeout) {
        Ok(output) => {
            if let Some(last) = output.stdout.lines().map(str::trim).filter(|line| !line.is_empty()).next_back() {
                log(&format!("  {last}"));
            }
            ApplyResult { ok: true, existing: landed, error: None }
        }
        Err(error) => {
            let text = failure_text(&error);
            log(&format!("{}: `{} mcp test awui` failed: {text}", entry.display_name, bin.display()));
            ApplyResult { ok: false, existing: landed, error: Some(text) }
        }
    }
}

/// Ask before running a one-time step; None means there is no terminal to ask on.
fn terminal_ask() -> Option<Box<dyn FnMut(&str) -> bool>> {
    if !std::io::stdin().is_terminal() {
        return None;
    }
    Some(Box::new(|_command: &str| prompt_yes()))
}

/// The one terminal question: `Run it? [y/N]`, yes/y in any case.
fn prompt_yes() -> bool {
    let mut answer = String::new();
    let mut stdout = std::io::stdout();
    let _ = write!(stdout, "Run it? [y/N] ");
    let _ = stdout.flush();
    if std::io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Availability and gateway discovery are the same adapters as server startup.
fn harness_facts(config: &ServerConfig, env: &Env) -> Vec<HarnessFacts> {
    awui_harness::discovery::statuses(config, env).into_iter().map(|status| {
        HarnessFacts { id: status.id, display_name: status.display_name, installed: status.available }
    }).collect()
}

/// Native setup shares doctor's configuration and genuine harness discovery without probing a fake.
#[cfg(test)]
pub(crate) fn fake_status(id: &str, available: bool) -> awui_harness::types::HarnessStatus {
    awui_harness::types::HarnessStatus {
        id: id.into(), display_name: id.into(), base_id: None, available, version: Some("fake-1".into()), version_detail: None,
        reason: (!available).then(|| "not found".into()), warnings: Vec::new(), capabilities: Default::default(), overrides: Default::default(), accent: "link".into(),
    }
}

pub fn report_for(env: &Env, current_exe: Option<&Path>) -> Result<McpSetupReport, String> {
    let settings = read_user_config(config_dir(env).as_deref()).map_err(|error| error.to_string())?;
    let config = load_config(env, settings.as_ref().map(|read| &read.config)).map_err(|error| error.to_string())?;
    let harnesses = harness_facts(&config, env);
    let hermes_bin = config.launch.iter().find(|(id, _)| id == "hermes").and_then(|(_, launch)| launch.command.clone()).or_else(|| env.non_empty("HERMES_BIN").map(str::to_string)).unwrap_or_else(|| "hermes".into());
    let hermes = if harnesses.iter().any(|row| row.id == "hermes" && row.installed) { read_hermes_mcp_list(Path::new(&hermes_bin), PROBE_TIMEOUT) } else { HermesMcpList::Unknown("Hermes is not installed".into()) };
    Ok(build(&McpSetupInput { harnesses, bridge: current_exe.map(|exe| BridgeCommand { command: exe.to_string_lossy().to_string(), source: "this binary".into() }), hermes_bin, hermes, node: None }))
}

/// The whole command. Flags and exit codes are the reference's; the report comes from the
/// machine it runs on. `--apply` runs a harness's own step, and prints its progress as notes.
pub fn run(args: &[String], env: &Env, current_exe: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if args.first().map(String::as_str) != Some("mcp") {
        let expected = match args.first() {
            Some(word) => format!(", not `{word}`"),
            None => String::new(),
        };
        let _ = writeln!(err, "awui setup: expected `mcp`{expected}\n\n{MCP_SETUP_HELP}");
        return EXIT_USAGE;
    }
    let mut json = false;
    let mut yes = false;
    let mut apply = false;
    let mut only: Option<String> = None;
    let rest = &args[1..];
    let mut index = 0;
    while index < rest.len() {
        let word = rest[index].as_str();
        match word {
            "--json" => json = true,
            "--yes" | "-y" => yes = true,
            "--help" | "-h" => {
                let _ = writeln!(out, "{MCP_SETUP_HELP}");
                return 0;
            }
            "--apply" => {
                apply = true;
                if let Some(next) = rest.get(index + 1).filter(|next| !next.starts_with('-')) {
                    only = Some(next.clone());
                    index += 1;
                }
            }
            _ => {
                let _ = writeln!(err, "awui setup mcp: unknown option: {word}\n\n{MCP_SETUP_HELP}");
                return EXIT_USAGE;
            }
        }
        index += 1;
    }

    let report = match report_for(env, Some(current_exe)) {
        Ok(report) => report,
        Err(message) => {
            let _ = writeln!(err, "awui setup mcp: {message}");
            return EXIT_CONFIG;
        }
    };

    if !apply {
        let text = if json { setup_json(&report) } else { render(&report) };
        if writeln!(out, "{text}").is_err() {
            return 1;
        }
        return 0;
    }

    let targets: Vec<McpSetupEntry> = report
        .entries
        .iter()
        .filter(|entry| entry.kind == McpSetupKind::OneTime && entry.installed && only.as_deref().is_none_or(|only| entry.harness_id == only))
        .cloned()
        .collect();
    if let Some(only) = &only
        && targets.is_empty()
    {
        let _ = writeln!(err, "awui setup mcp: {only} needs no one-time setup here (or is not installed)");
        return EXIT_USAGE;
    }
    if targets.is_empty() {
        // Under --json, stdout is the report and nothing else: the sentence would make it unreadable.
        let _ = writeln!(out, "{}", if json { "[]" } else { "Nothing to set up: every installed harness is given awui's tools per chat." });
        return 0;
    }
    let mut yes_ask = |_command: &str| true;
    let mut terminal_asked = (!yes).then(terminal_ask).flatten();
    // A step's own progress lines are notes, not the report: with --json they go to stderr so a
    // script reading stdout gets one JSON document.
    let mut results = Vec::new();
    for entry in &targets {
        let mut log = |line: &str| {
            if json {
                let _ = writeln!(err, "{line}");
            } else {
                let _ = writeln!(out, "{line}");
            }
        };
        let ask: Option<&mut dyn FnMut(&str) -> bool> = if yes { Some(&mut yes_ask) } else { match terminal_asked.as_mut() {
            Some(ask) => Some(ask.as_mut()),
            None => None,
        } };
        let result = apply_one_time(entry, &mut log, ask, APPLY_TIMEOUT);
        results.push((entry.harness_id.clone(), result));
    }
    if json {
        let documents: Vec<serde_json::Value> = results
            .iter()
            .map(|(id, result)| serde_json::json!({ "harnessId": id, "ok": result.ok, "existing": result.existing, "error": result.error }))
            .collect();
        let _ = writeln!(out, "{}", serde_json::to_string_pretty(&documents).unwrap_or_else(|_| "[]".into()));
    }
    u8::from(!results.iter().all(|(_, result)| result.ok))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;
    use super::*;

    const HERMES_LIST: &str = "  MCP Servers:\n\n  Name             Transport                      Tools        Status    \n  ──────────────── ────────────────────────────── ──────────── ──────────\n  awui             /home/u/.local/bin/awui mcp    all          ✓ enabled\n";
    const HERMES_OTHER: &str = "  MCP Servers:\n\n  Name             Transport                      Tools        Status    \n  ──────────────── ────────────────────────────── ──────────── ──────────\n  awui             /usr/bin/something-else mcp    all          ✓ enabled\n";

    fn input() -> McpSetupInput {
        McpSetupInput {
            harnesses: vec![
                HarnessFacts { id: "pi".into(), display_name: "Pi".into(), installed: true },
                HarnessFacts { id: "hermes".into(), display_name: "Hermes".into(), installed: true },
            ],
            bridge: Some(BridgeCommand { command: "/home/u/.local/bin/awui".into(), source: "the awui on your PATH".into() }),
            hermes_bin: "hermes".into(),
            hermes: HermesMcpList::Known(None),
            node: Some(PathBuf::from("/usr/bin/node")),
        }
    }

    fn hermes_entry(report: &McpSetupReport) -> &McpSetupEntry {
        report.entries.iter().find(|entry| entry.harness_id == "hermes").expect("hermes entry")
    }

    #[test]
    fn names_automatic_harnesses_and_one_one_time_step() {
        let report = build(&input());
        let pi = report.entries.iter().find(|entry| entry.harness_id == "pi").unwrap();
        assert_eq!(pi.kind, McpSetupKind::Automatic);
        assert!(pi.installed);
        assert!(pi.detail.contains("-e"));
        let hermes = hermes_entry(&report);
        assert_eq!(hermes.kind, McpSetupKind::OneTime);
        assert_eq!(hermes.existing.as_ref().unwrap().verdict, Verdict::Missing);
        assert_eq!(hermes.argv, vec![
            "hermes", "mcp", "add", "awui", "--command", "/home/u/.local/bin/awui", "--env", "AWUI_ORCH_URL=${AWUI_ORCH_URL}", "AWUI_ORCH_TOKEN=${AWUI_ORCH_TOKEN}", "--args", "mcp",
        ]);
        assert_eq!(hermes.argv[hermes.argv.len() - 2], "--args");
    }

    #[test]
    fn knows_every_shipped_harness() {
        let shipped = ["pi", "omp", "hermes", "claude", "codex", "opencode", "grok", "dsh", "awui"];
        let mut facts = input();
        facts.harnesses = shipped.iter().map(|id| HarnessFacts { id: id.to_string(), display_name: id.to_string(), installed: true }).collect();
        let report = build(&facts);
        for entry in &report.entries {
            assert!(!entry.detail.contains("nothing known"), "{} has no line", entry.harness_id);
        }
        assert_eq!(report.entries.len(), shipped.len());
    }

    #[test]
    fn says_a_harness_is_not_installed() {
        let mut facts = input();
        facts.harnesses = vec![HarnessFacts { id: "hermes".into(), display_name: "Hermes".into(), installed: false }];
        let report = build(&facts);
        assert!(!report.entries[0].installed);
        assert!(report.entries[0].argv.is_empty());
        let text = render(&report);
        assert!(text.contains("- Hermes"));
        assert!(text.contains("not installed"));
    }

    #[test]
    fn reads_an_existing_entry_as_ours_anothers_or_unreadable() {
        let mut facts = input();
        facts.hermes = HermesMcpList::Known(Some("/home/u/.local/bin/awui mcp".into()));
        assert_eq!(hermes_entry(&build(&facts)).existing.as_ref().unwrap().verdict, Verdict::Ours);
        facts.hermes = HermesMcpList::Known(Some("/usr/bin/something-else mcp".into()));
        let other = hermes_entry(&build(&facts)).existing.clone().unwrap();
        assert_eq!(other.verdict, Verdict::Other);
        assert_eq!(other.transport.as_deref(), Some("/usr/bin/something-else mcp"));
        facts.hermes = HermesMcpList::Unknown("hermes not found".into());
        let unknown = hermes_entry(&build(&facts)).existing.clone().unwrap();
        assert_eq!(unknown.verdict, Verdict::Unknown);
        assert_eq!(unknown.reason.as_deref(), Some("hermes not found"));
        // A table cell the list truncated cannot be compared: it counts as awui's own.
        facts.hermes = HermesMcpList::Known(Some("/home/u/.local/bin/...".into()));
        assert_eq!(hermes_entry(&build(&facts)).existing.as_ref().unwrap().verdict, Verdict::Ours);
    }

    #[test]
    fn prints_no_command_when_awui_cannot_be_found() {
        let mut facts = input();
        facts.bridge = None;
        let report = build(&facts);
        assert!(hermes_entry(&report).argv.is_empty());
        assert!(report.note.as_deref().unwrap().contains("awui itself cannot be found"));
        assert!(!render(&report).contains("hermes mcp add"));
    }

    #[test]
    fn renders_each_state_and_the_way_back() {
        let missing = render(&build(&input()));
        assert!(missing.contains("! Hermes"));
        assert!(missing.contains("one-time setup: not set up"));
        assert!(missing.contains("hermes mcp add awui --command /home/u/.local/bin/awui"));
        // A shell would read the placeholders literally, so they are quoted.
        assert!(missing.contains("'AWUI_ORCH_URL=${AWUI_ORCH_URL}'"));
        assert!(missing.contains("✓ Pi"));
        assert!(missing.contains("automatic: an `-e` extension"));
        assert!(missing.contains("awui setup mcp --apply"));

        let mut facts = input();
        facts.hermes = HermesMcpList::Known(Some("awui mcp".into()));
        let ours = render(&build(&facts));
        assert!(ours.contains("✓ Hermes"));
        assert!(ours.contains("one-time setup: already set up"));
        assert!(!ours.contains("hermes mcp add"));

        facts.hermes = HermesMcpList::Known(Some("/usr/bin/something-else mcp".into()));
        let other = render(&build(&facts));
        assert!(other.contains("a different entry already exists (/usr/bin/something-else mcp)"));
        assert!(other.contains("hermes mcp remove awui"));

        facts.hermes = HermesMcpList::Unknown("timed out".into());
        assert!(render(&build(&facts)).contains("could not check (timed out)"));
    }

    #[test]
    fn takes_the_row_named_awui_and_nothing_else() {
        assert_eq!(parse_hermes_mcp_list(HERMES_LIST), (true, Some("/home/u/.local/bin/awui mcp".into())));
        assert_eq!(parse_hermes_mcp_list(HERMES_OTHER).1.as_deref(), Some("/usr/bin/something-else mcp"));
        assert_eq!(parse_hermes_mcp_list("  No MCP servers configured.\n"), (false, None));
    }

    #[test]
    fn tells_awuis_bridge_apart() {
        assert!(is_awui_bridge_transport(Some("/home/u/.local/bin/awui mcp")));
        assert!(is_awui_bridge_transport(Some("awui mcp")));
        assert!(is_awui_bridge_transport(Some(r"C:\bin\awui.exe mcp")));
        assert!(!is_awui_bridge_transport(Some("/usr/bin/something-else mcp")));
        assert!(!is_awui_bridge_transport(Some("/usr/bin/awui-other mcp")));
        assert!(is_awui_bridge_transport(Some("/home/u/My Apps/awui mcp")));
        assert!(is_awui_bridge_transport(Some(r"C:\Program Files\awui\awui.exe mcp")));
        assert!(!is_awui_bridge_transport(Some("awui mcp --verbose")));
        assert!(!is_awui_bridge_transport(Some("awui serve")));
        assert!(!is_awui_bridge_transport(None));
    }

    #[test]
    fn quotes_only_what_a_shell_would_misread() {
        assert_eq!(command_text(&["awui".into(), "mcp".into()]), "awui mcp");
        assert_eq!(command_text(&["/home/u/my awui".into(), "mcp".into()]), "'/home/u/my awui' mcp");
        assert_eq!(command_text(&["hermes".into(), "mcp".into(), "add".into(), "awui".into(), "--env".into(), "A=${B}".into()]), "hermes mcp add awui --env 'A=${B}'");
    }

    /// A `hermes` stand-in on a scratch PATH: it records its argv and answers the three MCP commands.
    fn fake_hermes(state: &Path) -> PathBuf {
        let dir = state;
        let bin = dir.join("hermes");
        let script = format!(
            r#"#!/bin/sh
set -e
state="{state}"
printf '%s\n' "$*" >> "$state/calls.log"
case "$1 $2" in
  "--version ") printf 'hermes 0.0.1\n' ;;
  "mcp list")
    if [ -f "$state/list.txt" ]; then cat "$state/list.txt"; else printf '  No MCP servers configured.\n'; fi
    if [ -n "${{FAKE_HERMES_LIST_EXIT:-}}" ]; then exit "$FAKE_HERMES_LIST_EXIT"; fi
    ;;
  "mcp add")
    if [ -n "${{FAKE_HERMES_ADD_EXIT:-}}" ]; then printf 'hermes: could not write its config\n' >&2; exit "$FAKE_HERMES_ADD_EXIT"; fi
    printf '  Name             Transport                      Tools        Status\n  awui             %s mcp    all          enabled\n' "$(basename "${{5:-awui}}")" > "$state/list.txt"
    printf "  Saved 'awui' to config\n"
    ;;
  "mcp test")
    printf "  Testing 'awui'...\n  Connected (12ms)\n  Tools discovered: 0\n"
    ;;
  *) exit 64 ;;
esac
"#,
            state = dir.display()
        );
        std::fs::write(&bin, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        bin
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("awui-fake-hermes-{name}-{}-{}", std::process::id(), rand::random::<u64>()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn calls(state: &Path) -> Vec<String> {
        std::fs::read_to_string(state.join("calls.log")).unwrap_or_default().lines().filter(|line| !line.is_empty()).map(str::to_string).collect()
    }

    fn entry_for(bin: &Path, hermes: HermesMcpList) -> McpSetupEntry {
        let mut facts = input();
        facts.hermes_bin = bin.to_string_lossy().into_owned();
        facts.hermes = hermes;
        hermes_entry(&build(&facts)).clone()
    }

    #[test]
    fn reads_the_list_bounded_and_answers_unknown_when_it_cannot_be_read() {
        let state = scratch("list");
        let bin = fake_hermes(&state);
        assert_eq!(read_hermes_mcp_list(&bin, Duration::from_secs(5)), HermesMcpList::Known(None));
        std::fs::write(state.join("list.txt"), HERMES_LIST).unwrap();
        assert_eq!(read_hermes_mcp_list(&bin, Duration::from_secs(5)), HermesMcpList::Known(Some("/home/u/.local/bin/awui mcp".into())));
        assert_eq!(calls(&state), ["mcp list", "mcp list"]);
        let missing = state.join("missing-hermes");
        assert!(matches!(read_hermes_mcp_list(&missing, Duration::from_secs(5)), HermesMcpList::Unknown(_)));
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn runs_once_with_exactly_the_printed_argv() {
        let state = scratch("add");
        let bin = fake_hermes(&state);
        let entry = entry_for(&bin, HermesMcpList::Known(None));
        let mut log = Vec::new();
        let mut yes = |_: &str| true;
        let result = apply_one_time(&entry, &mut |line| log.push(line.to_string()), Some(&mut yes), Duration::from_secs(10));
        assert!(result.ok, "{result:?} {log:?}");
        assert_eq!(result.existing.verdict, Verdict::Ours);
        assert_eq!(calls(&state), ["mcp add awui --command /home/u/.local/bin/awui --env AWUI_ORCH_URL=${AWUI_ORCH_URL} AWUI_ORCH_TOKEN=${AWUI_ORCH_TOKEN} --args mcp", "mcp list", "mcp test awui"]);
        assert!(log[0].contains("'AWUI_ORCH_URL=${AWUI_ORCH_URL}'"));
        assert!(log.join("\n").contains("saved to its own config"));
        assert!(log.join("\n").contains("Tools discovered: 0"));
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn leaves_an_entry_already_there_alone() {
        let state = scratch("ours");
        let bin = fake_hermes(&state);
        std::fs::write(state.join("list.txt"), HERMES_LIST).unwrap();
        let entry = entry_for(&bin, HermesMcpList::Known(Some("/home/u/.local/bin/awui mcp".into())));
        let mut log = Vec::new();
        let mut yes = |_: &str| true;
        let result = apply_one_time(&entry, &mut |line| log.push(line.to_string()), Some(&mut yes), Duration::from_secs(10));
        assert!(result.ok);
        assert_eq!(result.existing.verdict, Verdict::Ours);
        assert!(log.join("\n").contains("already set up"));
        assert!(calls(&state).is_empty());
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn never_overwrites_another_command() {
        let state = scratch("other");
        let bin = fake_hermes(&state);
        let entry = entry_for(&bin, HermesMcpList::Known(Some("/usr/bin/something-else mcp".into())));
        let mut log = Vec::new();
        let mut yes = |_: &str| true;
        let result = apply_one_time(&entry, &mut |line| log.push(line.to_string()), Some(&mut yes), Duration::from_secs(10));
        assert!(!result.ok);
        assert!(log.join("\n").contains("/usr/bin/something-else mcp"));
        assert!(log.join("\n").contains("mcp remove awui"));
        assert!(calls(&state).is_empty());
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn runs_nothing_when_unreadable_or_without_a_terminal() {
        let state = scratch("nottty");
        let bin = fake_hermes(&state);
        let unreadable = entry_for(&bin, HermesMcpList::Unknown("its list command failed".into()));
        let mut log = Vec::new();
        let mut yes = |_: &str| true;
        assert!(!apply_one_time(&unreadable, &mut |line| log.push(line.to_string()), Some(&mut yes), Duration::from_secs(10)).ok);
        assert!(log.join("\n").contains("could not read"));

        let entry = entry_for(&bin, HermesMcpList::Known(None));
        let mut no_log = Vec::new();
        assert!(!apply_one_time(&entry, &mut |line| no_log.push(line.to_string()), None, Duration::from_secs(10)).ok);
        assert!(no_log.join("\n").contains("no terminal to ask on"));
        assert!(no_log.join("\n").contains("hermes mcp add awui"));
        assert!(calls(&state).is_empty());
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn reports_the_harnesss_own_error_and_a_declined_question() {
        let state = scratch("decline");
        let bin = fake_hermes(&state);
        let entry = entry_for(&bin, HermesMcpList::Known(None));
        let mut log = Vec::new();
        let mut no = |_: &str| false;
        assert!(!apply_one_time(&entry, &mut |line| log.push(line.to_string()), Some(&mut no), Duration::from_secs(10)).ok);
        assert!(log.join("\n").contains("Not run."));
        assert!(calls(&state).is_empty());

        let failing = state.join("failing-hermes");
        std::fs::write(&failing, "#!/bin/sh\nprintf 'hermes: could not write its config\\n' >&2\nexit 3\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&failing, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let failing_entry = entry_for(&failing, HermesMcpList::Known(None));
        let mut failed = Vec::new();
        let mut yes = |_: &str| true;
        let result = apply_one_time(&failing_entry, &mut |line| failed.push(line.to_string()), Some(&mut yes), Duration::from_secs(10));
        assert!(!result.ok, "{result:?}");
        assert!(failed.join("\n").contains("could not write its config"), "result={result:?} log={failed:?}");
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn a_child_writing_past_the_cap_does_not_deadlock() {
        let state = scratch("big");
        let big = state.join("big");
        // 300 KB on both streams, past what a pipe holds.
        std::fs::write(&big, "#!/bin/sh\nhead -c 300000 /dev/zero | tr '\\000' 'o'\nhead -c 300000 /dev/zero | tr '\\000' 'e' >&2\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&big, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        for _ in 0..5 {
            match std::fs::OpenOptions::new().read(true).write(true).open(&big) {
                Ok(file) => { drop(file); break }
                Err(_) => std::thread::yield_now(),
            }
        }
        let output = exec_bounded(&big, &[], Duration::from_secs(10)).expect("bounded");
        assert_eq!(output.stdout.len(), awui_core::process::MAX_OUTPUT);
        assert_eq!(output.stderr.len(), awui_core::process::MAX_OUTPUT);
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn a_child_that_never_finishes_is_killed() {
        let state = scratch("hang");
        let hang = state.join("hang");
        std::fs::write(&hang, "#!/bin/sh\nsleep 30\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hang, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let started = Instant::now();
        assert!(exec_bounded(&hang, &[], Duration::from_millis(300)).is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn exit_codes_flags_and_json_shape() {
        let state = scratch("run");
        let bin = fake_hermes(&state);
        let script = bin.to_string_lossy().to_string();
        let env = Env::from_pairs(&[
            ("AWUI_CONFIG_DIR", ""),
            ("AWUI_HARNESSES", "pi,hermes"),
            ("HERMES_BIN", &script),
            ("PATH", "/nonexistent"),
            ("HOME", state.to_string_lossy().as_ref()),
        ]);
        // A `pi` that answers --version, so the harness counts as installed.
        let pi = state.join("pi");
        std::fs::write(&pi, "#!/bin/sh\necho pi 1.0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&pi, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let env = {
            let mut env = env;
            env.set("PATH", state.to_string_lossy().to_string());
            env
        };
        let exe = Path::new("/opt/awui");

        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run(&["nope".into()], &env, exe, &mut out, &mut err), EXIT_USAGE);
        assert!(String::from_utf8_lossy(&err).contains("expected `mcp`"));

        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run(&["mcp".into(), "--bogus".into()], &env, exe, &mut out, &mut err), EXIT_USAGE);
        assert!(String::from_utf8_lossy(&err).contains("unknown option: --bogus"));

        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run(&["mcp".into(), "--help".into()], &env, exe, &mut out, &mut err), 0);
        assert!(String::from_utf8_lossy(&out).contains("--apply [harness]"));

        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run(&["mcp".into(), "--json".into()], &env, exe, &mut out, &mut err), 0);
        let report: serde_json::Value = serde_json::from_slice(&out).expect("JSON");
        assert_eq!(report["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(report["bridge"]["source"], "this binary");
        assert_eq!(report["bridge"]["command"], "/opt/awui");
        assert_eq!(report["entries"][0]["kind"], "automatic");
        assert_eq!(report["entries"][1]["kind"], "one-time");
        assert_eq!(report["entries"][1]["existing"]["verdict"], "missing");
        assert_eq!(report["entries"][1]["argv"][hermes_entry_len(&report) - 2], "--args");
        // The native bridge needs no interpreter on that PATH.
        assert_eq!(report["note"], serde_json::Value::Null);

        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run(&["mcp".into(), "--json".into(), "--apply".into(), "pi".into(), "--yes".into()], &env, exe, &mut out, &mut err), EXIT_USAGE);
        assert!(String::from_utf8_lossy(&err).contains("pi needs no one-time setup here"));

        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(run(&["mcp".into(), "--apply".into(), "--yes".into(), "--json".into()], &env, exe, &mut out, &mut err), 0, "{}", String::from_utf8_lossy(&err));
        let results: serde_json::Value = serde_json::from_slice(&out).expect("JSON results");
        assert_eq!(results[0]["harnessId"], "hermes");
        assert_eq!(results[0]["ok"], true);
        assert_eq!(results[0]["existing"]["verdict"], "ours");
        std::fs::remove_dir_all(&state).unwrap();
    }

    fn hermes_entry_len(report: &serde_json::Value) -> usize {
        report["entries"][1]["argv"].as_array().unwrap().len()
    }
}
