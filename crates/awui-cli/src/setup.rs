//! `awui setup`: the first-run questions in a terminal, for a server or anyone who would rather not open a page. The
//! same two as the screens (which agents, then the sidebar and the theme), with the same rows (`awui_view::setup`),
//! then whether awui should run in the background and whether to fetch the desktop app. Plain lines and no full-screen
//! drawing, so it works over SSH, in a serial console, and with a screen reader.
//!
//! Nothing is written before the last answer. Without a terminal it never asks: `--yes` takes the answers as they
//! stand, and `--json` says what they are. `awui setup mcp` is another command and keeps its own module.
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use awui_api::{HarnessStatus, SetupAgent, SetupInfo};
use awui_core::config::{Env, ServerConfig, config_dir, load_config};
use awui_core::setup::{self, SetupStatus};
use awui_core::user_config::{UserConfig, read_user_config};
use awui_proto::desktop::{ENDPOINT_FILE, parse_endpoint};
use awui_view::setup::{SetupAction, SetupRow, SetupRows, setup_patch, setup_rows, setup_toggle};
use serde_json::{Value, json};

use crate::service::{InstallOptions, Systemctl, default_bin_dir, default_unit_dir, install_service};
use crate::system::ProcessSystemctl;

const EXIT_USAGE: u8 = 64;
const EXIT_CONFIG: u8 = 78;

const HELP: &str = "awui setup [--yes] [--json] [answers]
awui setup mcp [--json] [--apply [harness]] [--yes]

Finds the coding agents on this computer, asks which ones awui should use, how the
sidebar and the theme should look, and saves the answers to config.yml. Everything
can be changed later in Settings, or by running this again.

  --yes, -y           ask nothing: keep the answers as they stand, with any given below
  --json              print the answers for a script (with --yes, after saving them)
  --help, -h          this help

Answers, each of which also skips its question:
  --agents LIST       the agents to use, by id: --agents claude,codex
  --sidebar LAYOUT    agents (one agent at a time) or inbox (every chat in one list)
  --theme THEME       system, light or dark
  --service           keep awui running in the background (Linux, a systemd user service)
  --desktop           also install the desktop app (Linux)

`awui setup mcp` shows how awui's own tools reach each agent.";

#[derive(Default)]
struct Args {
    yes: bool,
    json: bool,
    agents: Option<Vec<String>>,
    sidebar: Option<String>,
    theme: Option<String>,
    service: bool,
    desktop: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        let mut value = |allowed: &[&str]| -> Result<String, String> {
            let value = rest.next().filter(|value| !value.starts_with('-')).ok_or_else(|| format!("{word} needs a value"))?;
            if !allowed.is_empty() && !allowed.contains(&value.as_str()) { return Err(format!("{word} takes {}, not {value}", allowed.join(", "))); }
            Ok(value.clone())
        };
        match word.as_str() {
            "--yes" | "-y" => parsed.yes = true,
            "--json" => parsed.json = true,
            "--service" => parsed.service = true,
            "--desktop" => parsed.desktop = true,
            "--agents" => parsed.agents = Some(value(&[])?.split(',').map(str::trim).filter(|id| !id.is_empty()).map(str::to_string).collect()),
            "--sidebar" => parsed.sidebar = Some(value(&["agents", "inbox"])?),
            "--theme" => parsed.theme = Some(value(&["system", "light", "dark"])?),
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(parsed)
}

/// What is asked, and the answers so far: what is saved already, or a new install's defaults.
struct Draft {
    harnesses: Vec<HarnessStatus>,
    rows: SetupRows,
    off: Vec<String>,
    sidebar: String,
    theme: String,
    /// A colour scheme of the person's own is on this computer, so it is offered beside the three.
    scheme: bool,
}

impl Draft {
    fn on<'a>(&'a self) -> impl Iterator<Item = &'a SetupRow> { self.rows.found.iter().filter(|row| row.ready && !self.off.contains(&row.harness.id)) }

    /// Use exactly these agents; the ones nobody named are switched off.
    fn choose(&mut self, wanted: &[String]) -> Result<(), String> {
        let ready: Vec<&str> = self.rows.found.iter().filter(|row| row.ready).map(|row| row.harness.id.as_str()).collect();
        if let Some(missing) = wanted.iter().find(|id| !ready.contains(&id.as_str())) {
            return Err(format!("--agents: {missing} is not ready on this computer (found: {})", if ready.is_empty() { "none".to_string() } else { ready.join(", ") }));
        }
        if wanted.is_empty() { return Err("--agents: name at least one agent".into()); }
        let named_off: Vec<String> = ready.iter().filter(|id| !wanted.iter().any(|name| name == *id)).map(|id| id.to_string()).collect();
        self.off.retain(|id| !ready.contains(&id.as_str()));
        self.off.extend(named_off);
        Ok(())
    }

    fn patch(&self) -> Value { setup_patch(&self.off, &self.sidebar, &self.theme, &self.harnesses) }
}

/// Every agent awui can run here, whether it starts, and what it says about being signed in.
fn look(config: &ServerConfig, saved: &UserConfig, env: &Env) -> Draft {
    let harnesses: Vec<HarnessStatus> = awui_harness::discovery::statuses(config, env).iter()
        .filter_map(|status| serde_json::to_value(status).ok().and_then(|status| serde_json::from_value(status).ok())).collect();
    let agents = std::thread::scope(|scope| {
        let asking: Vec<_> = harnesses.iter().map(|harness| scope.spawn(move || {
            let (program, environment) = setup::launch_of(config, &harness.id, env.pairs());
            let installed = harness.available || setup::installed(&program, &environment);
            let sign_in = if harness.available { setup::ask_signed_in(&harness.id, &program, environment) } else { None };
            (harness.id.clone(), SetupAgent {
                install_page: setup::install_page(&harness.id).map(str::to_string), installed,
                sign_in: sign_in.map(|signed_in| if signed_in { "in" } else { "out" }.to_string()), sign_in_page: None, sign_in_failed: false,
            })
        })).collect();
        asking.into_iter().filter_map(|agent| agent.join().ok()).collect()
    });
    let rows = setup_rows(&harnesses, Some(&SetupInfo { pending: true, agents }));
    let scheme = saved.theme_scheme.is_some() || saved.theme.as_deref() == Some("base16") || config.config_dir.as_ref().is_some_and(|dir| dir.join("theme.yml").is_file());
    Draft {
        harnesses, rows, off: saved.harnesses_off.clone(), scheme,
        sidebar: saved.sidebar_layout.clone().unwrap_or_else(|| "agents".into()),
        theme: saved.theme.clone().unwrap_or_else(|| if scheme { "base16" } else { "system" }.into()),
    }
}

/// The words on a terminal: bold where it can be, and plain ASCII where the locale says nothing else will show.
#[derive(Clone, Copy)]
struct Style { bold: bool, unicode: bool }

impl Style {
    fn of(env: &Env, terminal: bool) -> Self {
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|name| env.non_empty(name)).unwrap_or("").to_ascii_lowercase();
        Self { bold: terminal && env.non_empty("NO_COLOR").is_none() && !matches!(env.get("TERM"), None | Some("dumb")), unicode: locale.contains("utf-8") || locale.contains("utf8") }
    }
    fn title(self, words: &str) -> String { if self.bold { format!("\x1b[1m{words}\x1b[0m") } else { words.to_string() } }
    fn plain(self, words: &str) -> String { if self.unicode { words.to_string() } else { words.replace('…', "...").replace('·', "-").replace('’', "'").chars().map(|c| if c.is_ascii() { c } else { '?' }).collect() } }
}

/// One line of the person's; `None` when the input has ended, which is never an answer.
fn line(input: &mut dyn BufRead, out: &mut dyn Write, prompt: &str) -> Result<Option<String>, String> {
    write!(out, "{prompt} ").and_then(|()| out.flush()).map_err(|error| error.to_string())?;
    let mut answer = String::new();
    match input.read_line(&mut answer) {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(answer.trim().to_string())),
        Err(error) => Err(format!("cannot read the answer: {error}")),
    }
}

fn yes_no(input: &mut dyn BufRead, out: &mut dyn Write, question: &str, default: bool) -> Result<Option<bool>, String> {
    loop {
        let Some(answer) = line(input, out, &format!("{question} {}", if default { "[Y/n]" } else { "[y/N]" }))? else { return Ok(None) };
        match answer.to_ascii_lowercase().as_str() {
            "" => return Ok(Some(default)),
            "y" | "yes" => return Ok(Some(true)),
            "n" | "no" => return Ok(Some(false)),
            _ => say(out, "  Answer y or n.")?,
        }
    }
}

fn say(out: &mut dyn Write, words: &str) -> Result<(), String> { writeln!(out, "{words}").map_err(|error| error.to_string()) }

/// What a row says here: a terminal has no Sign in button, so it names the command instead.
fn words_of(row: &SetupRow) -> String {
    match (row.action, setup::sign_in(&row.harness.id)) {
        (Some(SetupAction::SignIn), Some(known)) => format!("{}: run `{} {}`", row.line, row.harness.id, known.login.join(" ")),
        _ => row.line.clone(),
    }
}

fn agents_list(draft: &Draft, style: Style) -> String {
    let wide = draft.rows.found.iter().map(|row| row.harness.display_name.chars().count()).max().unwrap_or(0);
    let mut number = 0;
    let mut text = String::new();
    for row in &draft.rows.found {
        let lead = if row.ready { number += 1; format!("{number:>3} [{}]", if draft.off.contains(&row.harness.id) { ' ' } else { 'x' }) } else { "      -".into() };
        text += &style.plain(&format!("{lead} {:<wide$}  {}\n", row.harness.display_name, words_of(row)));
    }
    text
}

fn ask_agents(draft: &mut Draft, input: &mut dyn BufRead, out: &mut dyn Write, style: Style) -> Result<Option<()>, String> {
    say(out, &format!("\n{}\n", style.title("Which agents do you use?")))?;
    if draft.rows.found.is_empty() { say(out, "  None found yet. Install one of these, then run `awui setup` again:\n")?; }
    else { say(out, &agents_list(draft, style))?; }
    let others: Vec<String> = draft.rows.others.iter().map(|row| match &row.page { Some(page) => format!("  {}: {page}", row.harness.display_name), None => format!("  {}", row.harness.display_name) }).collect();
    if !others.is_empty() {
        if !draft.rows.found.is_empty() { say(out, "  Not installed here, and awui works with them too:")?; }
        say(out, &style.plain(&format!("{}\n", others.join("\n"))))?;
    }
    let ready: Vec<String> = draft.rows.found.iter().filter(|row| row.ready).map(|row| row.harness.id.clone()).collect();
    // With one agent, or none, there is nothing to choose.
    if ready.len() < 2 { return Ok(Some(())); }
    loop {
        let Some(answer) = line(input, out, "Numbers to switch on or off, or Enter to go on:")? else { return Ok(None) };
        if answer.is_empty() { return Ok(Some(())); }
        let picked: Option<Vec<&String>> = answer.split([' ', ',']).filter(|word| !word.is_empty()).map(|word| word.parse::<usize>().ok().and_then(|at| ready.get(at.checked_sub(1)?))).collect();
        let Some(picked) = picked else { say(out, &format!("  Use the numbers 1 to {}.", ready.len()))?; continue };
        let mut kept = false;
        for id in picked {
            let on = draft.off.contains(id);
            let off = setup_toggle(&draft.rows.found, &draft.off, id, on);
            kept |= off == draft.off;
            draft.off = off;
        }
        if kept { say(out, "  One agent always stays on.")?; }
        say(out, &format!("\n{}", agents_list(draft, style)))?;
    }
}

/// One of a few, by number; Enter keeps the one that is marked.
fn pick(input: &mut dyn BufRead, out: &mut dyn Write, style: Style, title: &str, options: &[(&str, &str)], current: &str) -> Result<Option<String>, String> {
    let at = options.iter().position(|(id, _)| *id == current).unwrap_or(0);
    say(out, &format!("\n{}\n", style.title(title)))?;
    for (i, (_, name)) in options.iter().enumerate() { say(out, &format!("  {} {name}", i + 1))?; }
    say(out, "")?;
    loop {
        let Some(answer) = line(input, out, &format!("Number, or Enter for {}:", at + 1))? else { return Ok(None) };
        if answer.is_empty() { return Ok(Some(options[at].0.into())); }
        match answer.parse::<usize>().ok().and_then(|number| options.get(number.checked_sub(1)?)) {
            Some((id, _)) => return Ok(Some(id.to_string())),
            None => say(out, &format!("  Use a number from 1 to {}.", options.len()))?,
        }
    }
}

/// The questions no option has answered yet. `None` when the input ended first.
fn converse(draft: &mut Draft, args: &Args, input: &mut dyn BufRead, out: &mut dyn Write, style: Style) -> Result<Option<()>, String> {
    if args.agents.is_none() && ask_agents(draft, input, out, style)?.is_none() { return Ok(None); }
    if args.sidebar.is_none() {
        let layouts = [("agents", "By agent: pick an agent to see its projects and chats"), ("inbox", "One inbox: chats from every agent in one list")];
        let Some(sidebar) = pick(input, out, style, "How should the sidebar list your chats?", &layouts, &draft.sidebar)? else { return Ok(None) };
        draft.sidebar = sidebar;
    }
    if args.theme.is_none() {
        let mut themes = vec![("system", "System: follow the computer"), ("light", "Light"), ("dark", "Dark")];
        if draft.scheme { themes.push(("base16", "Your own colour scheme")); }
        let Some(theme) = pick(input, out, style, "Which theme?", &themes, &draft.theme)? else { return Ok(None) };
        draft.theme = theme;
    }
    Ok(Some(()))
}

/// The server already running on this state folder, which must hear of the answers itself. Only its own record is
/// looked at: an `AWUI_URL` may name another computer's, and the default port somebody else's.
fn running(config: &ServerConfig) -> Option<(String, awui_client::Client)> {
    let endpoint = parse_endpoint(&std::fs::read_to_string(config.state_dir.join(ENDPOINT_FILE)).ok()?)?;
    let base = format!("http://127.0.0.1:{}", endpoint.port);
    if !crate::headless::is_awui(&base) { return None; }
    awui_client::Client::new(base.clone()).ok().map(|client| (base, client))
}

fn save(draft: &Draft, config: &ServerConfig, folder: &Path, server: Option<&awui_client::Client>) -> Result<(), String> {
    let patch = draft.patch();
    if let Some(client) = server {
        client.save_settings_value(&patch).map_err(|error| format!("the running awui did not save the answers: {error}"))?;
        // The answers are in; a lost note of it only means being asked once more.
        let _ = client.save_setup("completed");
        return Ok(());
    }
    let file = folder.join(awui_core::user_config::CONFIG_FILE);
    awui_core::settings_edit::write_patch(&file, patch.as_object().ok_or("the answers are not a settings patch")?).map_err(|error| error.message)?;
    setup::save(&config.state_dir, SetupStatus::Completed).map_err(|error| format!("cannot write to {}: {error}", config.state_dir.display()))
}

fn over_ssh(env: &Env) -> bool { env.non_empty("SSH_CONNECTION").is_some() || env.non_empty("SSH_TTY").is_some() }

/// Where awui opens, and from another computer how to get there without opening it to the network.
fn where_to(env: &Env, url: &str, port: u16, up: bool) -> String {
    let start = if up { String::new() } else { "Start it with `awui`. ".to_string() };
    if !over_ssh(env) { return format!("{start}Open {url}"); }
    let user = env.non_empty("USER").unwrap_or("you");
    // SSH_CONNECTION is "client port server port": the address this computer was reached at.
    let host = env.non_empty("SSH_CONNECTION").and_then(|connection| connection.split_whitespace().nth(2)).unwrap_or("this-computer");
    format!("{start}From your own computer, run\n\n  ssh -L {port}:127.0.0.1:{port} {user}@{host}\n\nand open {url} there.")
}

/// Whether this computer can keep awui running, and nothing does so yet.
fn service_offered(env: &Env, options: &crate::CliOptions, manager: &impl Systemctl) -> bool {
    if !cfg!(target_os = "linux") { return false; }
    let units = options.unit_dir.clone().unwrap_or_else(|| default_unit_dir(env));
    !units.join("awui.service").exists() && manager.run(&["--user", "show-environment"]).is_ok_and(|output| output.status.success())
}

/// The command's surroundings, so a test can answer for the person and the computer.
pub(crate) struct Surroundings<'a> {
    pub env: &'a Env,
    pub options: &'a crate::CliOptions,
    pub current_exe: &'a Path,
    /// Both ends are a terminal, so there is somebody to ask.
    pub terminal: bool,
}

pub(crate) fn run(args: &[String], env: &Env, options: &crate::CliOptions, current_exe: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let input = std::io::stdin();
    run_with(args, &Surroundings { env, options, current_exe, terminal }, &mut input.lock(), out, err)
}

fn run_with(args: &[String], at: &Surroundings<'_>, input: &mut dyn BufRead, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if args.iter().any(|word| matches!(word.as_str(), "--help" | "-h")) { return writeln!(out, "{HELP}").map_or(1, |()| 0); }
    let args = match parse(args) { Ok(args) => args, Err(error) => { let _ = writeln!(err, "awui setup: {error}\n\n{HELP}"); return EXIT_USAGE } };
    match steps(&args, at, input, out) {
        Ok(code) => code,
        Err((code, error)) => { let _ = out.flush(); let _ = writeln!(err, "awui setup: {error}"); code }
    }
}

fn steps(args: &Args, at: &Surroundings<'_>, input: &mut dyn BufRead, out: &mut dyn Write) -> Result<u8, (u8, String)> {
    let env = at.env;
    let folder = config_dir(env).ok_or((EXIT_CONFIG, "awui has no settings folder here (AWUI_CONFIG_DIR is empty), so there is nowhere to save the answers".to_string()))?;
    let saved = read_user_config(Some(&folder)).map_err(|error| (EXIT_CONFIG, error.to_string()))?.map(|read| read.config).unwrap_or_default();
    let config = load_config(env, Some(&saved)).map_err(|error| (EXIT_CONFIG, error.to_string()))?;
    let style = Style::of(env, at.terminal);
    let asking = at.terminal && !args.yes && !args.json;
    let failed = |error: String| (1, error);
    if !args.json {
        say(out, &style.plain("Looking for the agents on this computer…")).and_then(|()| out.flush().map_err(|error| error.to_string())).map_err(failed)?;
    }
    let mut draft = look(&config, &saved, env);
    if let Some(agents) = &args.agents { draft.choose(agents).map_err(|error| (EXIT_USAGE, error))?; }
    if let Some(sidebar) = &args.sidebar { draft.sidebar.clone_from(sidebar); }
    if let Some(theme) = &args.theme { draft.theme.clone_from(theme); }

    if asking {
        if converse(&mut draft, args, input, out, style).map_err(failed)?.is_none() { return Err((1, "the input ended, so nothing was saved".into())); }
    } else if !args.json {
        say(out, &format!("\n{}", agents_list(&draft, style))).map_err(failed)?;
        if !args.yes { return Err((1, "this is not a terminal, so there is nobody to ask and nothing was saved; `awui setup --yes` saves the answers as they stand, and --help lists the options that change them".into())); }
    }

    let manager = ProcessSystemctl::new(at.options.systemctl.as_deref());
    let server = running(&config);
    let mut service = args.service;
    let mut desktop = args.desktop;
    if asking {
        if !service && server.is_none() && service_offered(env, at.options, &manager) {
            say(out, "").map_err(failed)?;
            let Some(answer) = yes_no(input, out, "Keep awui running in the background?", true).map_err(failed)? else { return Err((1, "the input ended, so nothing was saved".into())) };
            service = answer;
        }
        if !desktop && cfg!(target_os = "linux") && crate::desktop::find_rune(at.current_exe, env).is_none() {
            // Somebody at the screen may want a window; over SSH there is none.
            let screen = !over_ssh(env) && (env.non_empty("WAYLAND_DISPLAY").is_some() || env.non_empty("DISPLAY").is_some());
            let Some(answer) = yes_no(input, out, "Install the desktop app too?", screen).map_err(failed)? else { return Err((1, "the input ended, so nothing was saved".into())) };
            desktop = answer;
        }
    }

    let write = asking || args.yes;
    if write { save(&draft, &config, &folder, server.as_ref().map(|(_, client)| client)).map_err(failed)?; }
    let url = server.as_ref().map_or_else(|| format!("http://127.0.0.1:{}", config.port), |(base, _)| base.clone());
    let port = url.rsplit(':').next().and_then(|port| port.parse().ok()).unwrap_or(config.port);
    if args.json {
        let agent = |row: &SetupRow| json!({ "id": row.harness.id, "name": row.harness.display_name, "ready": row.ready, "on": row.ready && !draft.off.contains(&row.harness.id), "status": row.line, "installPage": row.page });
        let report = json!({ "agents": draft.rows.found.iter().chain(&draft.rows.others).map(agent).collect::<Vec<_>>(), "sidebar": draft.sidebar, "theme": draft.theme, "saved": write, "url": url });
        say(out, &serde_json::to_string_pretty(&report).map_err(|error| failed(error.to_string()))?).map_err(failed)?;
    } else {
        say(out, &format!("\nSaved to {}.", folder.join(awui_core::user_config::CONFIG_FILE).display())).map_err(failed)?;
        if draft.on().next().is_none() { say(out, "No agent is ready yet. Install one and awui will find it.").map_err(failed)?; }
    }
    if !write { return Ok(0); }

    // The answers are saved by now, so what fails from here on is said, and the rest still goes ahead.
    let mut code = 0;
    let mut up = server.is_some();
    // With --json, stdout holds the report alone.
    let mut quiet = std::io::sink();
    let notes: &mut dyn Write = if args.json { &mut quiet } else { &mut *out };
    let mut problems = Vec::new();
    if service {
        let units = at.options.unit_dir.clone().unwrap_or_else(|| default_unit_dir(env));
        let done = if !cfg!(target_os = "linux") { Err("the background service is for Linux".to_string()) } else {
            default_bin_dir(env).and_then(|bin| install_service(&InstallOptions { unit_dir: &units, bin_dir: &bin, current_exe: at.current_exe, env, print: false, force: false, link: false }, &manager, notes))
        };
        match done {
            Ok(()) => {
                up = true;
                // A user's services stop with their last login, which on a server is every time the SSH session ends.
                if over_ssh(env) { let _ = say(notes, "To keep it up after you log out: loginctl enable-linger"); }
            }
            Err(error) => problems.push(format!("the background service was not set up: {error}")),
        }
    }
    if desktop {
        let done = if cfg!(target_os = "linux") { crate::desktop::install(env, notes) } else { Err("the desktop app comes with the installer here".to_string()) };
        if let Err(error) = done { problems.push(format!("the desktop app was not installed: {error}")); }
    }
    if !args.json { say(out, &format!("\n{}", where_to(env, &url, port, up))).map_err(failed)?; }
    if !problems.is_empty() { code = 1; }
    if code != 0 { return Err((code, format!("your answers are saved, but {}", problems.join("; ")))); }
    Ok(code)
}

#[cfg(all(test, unix))]
#[path = "setup_tests.rs"]
mod tests;
