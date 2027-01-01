//! `run`, `send`, `wait`, `chats`, `inspect`, `logs`, and `attach`, ported
//! from src/server/cli-run.ts. These commands are thin clients of a running
//! server: they never start a harness or write a transcript. Polling reads the
//! same ChatItems and settled status the web UI shows, with bounded waits.
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use awui_client::{ChatItem, ChatSnapshot, ChatStatus, Client, ResumeOptions, Workspace};
use awui_core::config::{DEFAULT_PORT, Env, config_dir};
use awui_core::user_config::read_user_config;
use awui_proto::desktop::{ENDPOINT_FILE, parse_endpoint};
use serde::Serialize;
use serde_json::{Value, json};

use crate::CliContext;

pub const EXIT_OK: u8 = 0;
pub const EXIT_FAILED: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_TIMEOUT: u8 = 3;
pub const DEFAULT_WAIT_SECONDS: f64 = 3600.0;
const POLL: Duration = Duration::from_millis(400);
const PROBE: Duration = Duration::from_millis(1500);

const USAGE: &str = "awui run/send/wait/chats/inspect/attach/logs: drive the running awui server, for scripts

Usage:
  awui run [--harness <id>] [--project <path>] [--model <id>] [--wait] [--json] \"<prompt>\"
  awui send <chatId> \"<prompt>\"
  awui wait <chatId> [--timeout <seconds>]
  awui chats [--json]
  awui inspect <chatId> [--json]
  awui logs <chatId> [--tail <n>] [--json]
  awui attach <sessionId> --harness <id> --project <path> [--reclaim] [--ignore-herdr] [--json]

run starts a chat and prints its id; with --wait it waits until the run settles
and prints the answer (the id goes to stderr, so stdout is the answer alone).
send adds a prompt to a chat that is open on the server. wait waits for that
chat's run and prints the answer. chats lists the chats open there, newest first.
inspect prints one chat's state (status, title, counts, the last answer).
logs prints its transcript, one item per line (kind, then the text).
attach resumes one session from the sidebar's list as a live chat here.

--json prints one object: {\"chatId\", \"status\", \"answer\", \"error\"?, \"usage\"?}.

The server is found at $AWUI_URL, else the port in <state folder>/server.json,
else http://127.0.0.1:4783. It is never started by this command.

Exit codes: 0 settled ok, 1 failed or error, 2 usage error, 3 timeout.";

/// Every parse variant retains its flags, so no handler silently accepts another command's options.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Run { prompt: String, harness: Option<String>, project: Option<String>, model: Option<String>, wait: bool, json: bool },
    Send { chat_id: String, prompt: String },
    Wait { chat_id: String, timeout_seconds: f64 },
    Chats { json: bool },
    Inspect { chat_id: String, json: bool },
    Logs { chat_id: String, tail: Option<usize>, json: bool },
    Attach { session_id: String, harness: String, project: Option<String>, reclaim: bool, ignore_herdr: bool, json: bool },
    Help,
}

fn take_value(args: &[String], at: usize) -> Result<String, String> {
    args.get(at).filter(|value| !value.is_empty()).cloned().ok_or_else(|| format!("{} needs a value", args[at - 1]))
}

fn parse_run(args: &[String]) -> Result<Command, String> {
    let mut words = Vec::new();
    let mut harness = None;
    let mut project = None;
    let mut model = None;
    let mut wait = false;
    let mut json = false;
    let mut at = 0;
    while at < args.len() {
        let argument = &args[at];
        if matches!(argument.as_str(), "--harness" | "--project" | "--model") {
            let name = argument.clone();
            at += 1;
            let value = take_value(args, at)?;
            match name.as_str() {
                "--harness" => harness = Some(value),
                "--project" => project = Some(value),
                _ => model = Some(value),
            }
        } else if argument == "--wait" {
            wait = true;
        } else if argument == "--json" {
            json = true;
        } else if argument.starts_with("--") {
            return Err(format!("unknown option {argument}"));
        } else {
            words.push(argument.clone());
        }
        at += 1;
    }
    let prompt = words.join(" ").trim().to_string();
    if prompt.is_empty() {
        return Err("a prompt is needed (quote it: awui run \"add a test\")".into());
    }
    Ok(Command::Run { prompt, harness, project, model, wait, json })
}

fn parse_send(args: &[String]) -> Result<Command, String> {
    if let Some(flag) = args.iter().find(|arg| arg.starts_with("--")) {
        return Err(format!("send takes no options ({flag})"));
    }
    let (chat_id, rest) = args.split_first().filter(|(id, _)| !id.is_empty()).ok_or_else(|| "a chat id is needed (see `awui chats`)".to_string())?;
    let prompt = rest.join(" ").trim().to_string();
    if prompt.is_empty() {
        return Err("a prompt is needed (quote it: awui send <chatId> \"carry on\")".into());
    }
    Ok(Command::Send { chat_id: chat_id.clone(), prompt })
}

fn parse_wait(args: &[String]) -> Result<Command, String> {
    let mut chat_id = None;
    let mut timeout_seconds = DEFAULT_WAIT_SECONDS;
    let mut at = 0;
    while at < args.len() {
        let argument = &args[at];
        if argument == "--timeout" {
            at += 1;
            let value = take_value(args, at)?;
            timeout_seconds = value.parse::<f64>().ok().filter(|value| value.is_finite() && *value > 0.0).ok_or_else(|| "--timeout takes a number of seconds".to_string())?;
        } else if argument.starts_with("--") {
            return Err(format!("unknown option {argument}"));
        } else if chat_id.is_some() {
            return Err(format!("unexpected word {argument}"));
        } else {
            chat_id = Some(argument.clone());
        }
        at += 1;
    }
    let chat_id = chat_id.filter(|id| !id.is_empty()).ok_or_else(|| "a chat id is needed (see `awui chats`)".to_string())?;
    Ok(Command::Wait { chat_id, timeout_seconds })
}

fn one_chat(args: &[String], json_allowed: bool, _kind: &str) -> Result<(String, bool), String> {
    let mut chat_id = None;
    let mut json = false;
    for argument in args {
        if json_allowed && argument == "--json" {
            json = true;
        } else if argument.starts_with("--") {
            return Err(format!("unknown option {argument}"));
        } else if chat_id.is_some() {
            return Err(format!("unexpected word {argument}"));
        } else {
            chat_id = Some(argument.clone());
        }
    }

    chat_id.filter(|id| !id.is_empty()).map(|id| (id, json)).ok_or_else(|| "a chat id is needed (see `awui chats`)".to_string())
}

fn parse_logs(args: &[String]) -> Result<Command, String> {
    let mut chat_id = None;
    let mut tail = None;
    let mut json = false;
    let mut at = 0;
    while at < args.len() {
        let argument = &args[at];
        if argument == "--tail" {
            at += 1;
            let value = take_value(args, at)?;
            let count = value.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0 && n.fract() == 0.0 && *n <= usize::MAX as f64).ok_or_else(|| "--tail takes a number of items".to_string())?;
            tail = Some(count as usize);
        } else if argument == "--json" {
            json = true;
        } else if argument.starts_with("--") {
            return Err(format!("unknown option {argument}"));
        } else if chat_id.is_some() {
            return Err(format!("unexpected word {argument}"));
        } else {
            chat_id = Some(argument.clone());
        }
        at += 1;
    }
    let chat_id = chat_id.filter(|id| !id.is_empty()).ok_or_else(|| "a chat id is needed (see `awui chats`)".to_string())?;
    Ok(Command::Logs { chat_id, tail, json })
}

fn parse_attach(args: &[String]) -> Result<Command, String> {
    let mut session_id = None;
    let mut harness = None;
    let mut project = None;
    let mut reclaim = false;
    let mut ignore_herdr = false;
    let mut json = false;
    let mut at = 0;
    while at < args.len() {
        let argument = &args[at];
        if matches!(argument.as_str(), "--harness" | "--project") {
            at += 1;
            let value = take_value(args, at)?;
            match argument.as_str() {
                "--harness" => harness = Some(value),
                _ => project = Some(value),
            }
            // --project is parsed for compatibility: the session list, not an unverified path,
            // still supplies the workspace, which cannot be escaped by a mismatched project flag.
        } else if argument == "--reclaim" {
            reclaim = true;
        } else if argument == "--ignore-herdr" {
            ignore_herdr = true;
        } else if argument == "--json" {
            json = true;
        } else if argument.starts_with("--") {
            return Err(format!("unknown option {argument}"));
        } else if session_id.is_some() {
            return Err(format!("unexpected word {argument}"));
        } else {
            session_id = Some(argument.clone());
        }
        at += 1;
    }
    let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
        return Err("a session id is needed (see `awui chats --json` or the sidebar)".into());
    };
    let Some(harness) = harness else {
        return Err("--harness is needed (the session's harness, e.g. fake, omp, claude)".into());
    };
    Ok(Command::Attach { session_id, harness, project, reclaim, ignore_herdr, json })
}

/// Pure argument parsing: no flag silently remains without being considered.
pub fn parse_command(args: &[String]) -> Result<Command, String> {
    let Some((name, rest)) = args.split_first() else {
        return Err("expected a command: run, send, wait, chats, inspect, attach, or logs".into());
    };
    if rest.iter().any(|arg| matches!(arg.as_str(), "--help" | "-h")) {
        return Ok(Command::Help);
    }
    match name.as_str() {
        "run" => parse_run(rest),
        "send" => parse_send(rest),
        "wait" => parse_wait(rest),
        "chats" => {
            if let Some(argument) = rest.iter().find(|arg| arg.as_str() != "--json") {
                Err(format!("unknown option {argument}"))
            } else {
                Ok(Command::Chats { json: rest.iter().any(|arg| arg == "--json") })
            }
        }
        "inspect" => one_chat(rest, true, "inspect").map(|(chat_id, json)| Command::Inspect { chat_id, json }),
        "logs" => parse_logs(rest),
        "attach" => parse_attach(rest),
        _ => Err(format!("unknown command {name} (run, send, wait, chats, inspect, attach, or logs)")),
    }
}

/// A settled answer includes the run's error, not a notice left by an earlier prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub settled: bool,
    pub ok: bool,
    pub answer: String,
    pub error: Option<String>,
}

fn has_text(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Read the last genuine assistant reply and only this turn's error notice.
pub fn outcome_of(snapshot: &ChatSnapshot) -> Outcome {
    let settled = snapshot.status.is_settled();
    let mut answer = String::new();
    let mut error = None;
    for item in snapshot.items.iter().rev() {
        if let ChatItem::Assistant(item) = item
            && (has_text(&item.text) || item.error.is_some())
        {
            answer = if has_text(&item.text) { item.text.trim().to_string() } else { String::new() };
            error = item.error.clone();
            break;
        }
    }
    if error.is_none() {
        for item in snapshot.items.iter().rev() {
            if error.is_some() { break }
            match item {
                ChatItem::User(_) => break,
                ChatItem::Notice(notice) if notice.level == "error" => error = Some(notice.text.clone()),
                _ => {}
            }
        }
    }
    Outcome { settled, ok: settled && snapshot.status == ChatStatus::Idle && error.is_none(), answer, error }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRow {
    pub chat_id: String,
    pub status: ChatStatus,
    pub harness_id: String,
    pub title: String,
    pub project: String,
}

/// Disk-only sessions have no live chat id, so they cannot be addressed by send/wait yet.
pub fn live_chats(overview: &awui_client::SessionsOverview) -> Vec<ChatRow> {
    let folders: HashMap<&str, &str> = overview.workspaces.iter().map(|workspace| (workspace.id.as_str(), workspace.path.as_str())).collect();
    overview.sessions.iter().filter_map(|session| {
        Some(ChatRow {
            chat_id: session.live_chat_id.clone()?,
            status: session.status.clone()?,
            harness_id: session.harness_id.clone(),
            title: session.title.clone(),
            project: session.workspace_id.as_deref().and_then(|id| folders.get(id)).unwrap_or(&"").to_string(),
        })
    }).collect()
}

fn state_dir(env: &Env) -> Option<PathBuf> {
    let dir = config_dir(env);
    let read = read_user_config(dir.as_deref()).ok().flatten();
    awui_core::config::load_config(env, read.as_ref().map(|read| &read.config)).ok().map(|config| config.state_dir)
}

/// An explicit URL is the only endpoint to drive; falling back would run a different server's chats.
pub(crate) fn candidates(env: &Env) -> Vec<String> {
    if let Some(url) = env.get("AWUI_URL").map(str::trim).filter(|url| !url.is_empty()) {
        return vec![url.trim_end_matches('/').to_string()];
    }
    let recorded = state_dir(env).and_then(|dir| std::fs::read_to_string(dir.join(ENDPOINT_FILE)).ok()).and_then(|body| parse_endpoint(&body)).map(|endpoint| format!("http://127.0.0.1:{}", endpoint.port));
    let mut out = Vec::new();
    for candidate in [recorded, Some(format!("http://127.0.0.1:{DEFAULT_PORT}"))].into_iter().flatten() {
        if !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    out
}

pub fn is_health(body: &str) -> bool {
    serde_json::from_str::<Value>(body).ok().is_some_and(|body| {
        body.is_object() && body.get("ok").and_then(Value::as_bool) == Some(true) && body.as_object().is_some_and(|object| object.contains_key("build"))
    })
}

pub(crate) fn is_awui(base: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(PROBE)).http_status_as_error(false).proxy(None).max_redirects(0).build().into();
    let Ok(mut response) = agent.get(&format!("{base}/api/health")).call() else { return false };
    response.status().is_success()
        && response.body_mut().with_config().limit(64 * 1024).read_to_vec().ok().is_some_and(|body| is_health(&String::from_utf8_lossy(&body)))
}

/// Probe every candidate with a short timeout. No endpoint file can launch a second server.
pub(crate) fn find_server(env: &Env) -> Result<(String, Client), String> {
    let candidates = candidates(env);
    for base in &candidates {
        if is_awui(base) {
            let client = Client::new(base.clone()).map_err(client_error)?;
            return Ok((base.clone(), client));
        }
    }
    Err(format!("no awui server answered on {}: start it with `awui`, or set AWUI_URL", candidates.join(", ")))
}

fn client_error(error: awui_client::ClientError) -> String {
    match error {
        awui_client::ClientError::Transport(message) if message.contains("invalid server URL") || message.contains("server URL") => message,
        awui_client::ClientError::Transport(message) if message.contains("timeout") || message.contains("Connection refused") => message,
        awui_client::ClientError::Http { message, .. } => message,
        awui_client::ClientError::Transport(message) => format!("cannot reach the awui server: {message}"),
        awui_client::ClientError::Decode(message) => format!("the server's answer could not be read: {message}"),
    }
}

fn workspace_route(base: &str) -> String {
    format!("{base}/api/workspaces/open")
}

fn chat_route(chat_id: &str, suffix: &str) -> String {
    let encoded: String = chat_id.bytes().map(|byte| if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect();
    format!("/api/chats/{encoded}{suffix}")
}

fn report(snapshot: &ChatSnapshot, json: bool, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, String> {
    let outcome = outcome_of(snapshot);
    if json {
        let mut report = json!({ "chatId": snapshot.chat_id, "status": snapshot.status, "answer": outcome.answer });
        if outcome.error.is_some() {
            report["error"] = json!(outcome.error);
        }
        if let Some(usage) = snapshot.usage.as_ref() {
            report["usage"] = json!(usage);
        }
        writeln!(out, "{}", serde_json::to_string(&report).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
    } else {
        if !outcome.answer.is_empty() {
            writeln!(out, "{}", outcome.answer).map_err(|error| error.to_string())?;
        }
        if !outcome.ok {
            crate::write_error(err, outcome.error.unwrap_or_else(|| format!("the run ended ({})", status_text(&snapshot.status))));
        }
    }
    Ok(if outcome.ok { EXIT_OK } else { EXIT_FAILED })
}

fn status_text(status: &ChatStatus) -> String {
    serde_json::to_value(status).ok().and_then(|value| value.as_str().map(str::to_string)).unwrap_or_else(|| "unknown".into())
}

fn wait_for_settle(client: &Client, chat_id: &str, timeout_seconds: f64) -> Result<Option<ChatSnapshot>, String> {
    // A finite f64 can still exceed the host timer's representable deadline.
    let deadline = Instant::now().checked_add(Duration::from_secs_f64(timeout_seconds)).ok_or_else(|| "the timeout is too large for this platform".to_string())?;
    loop {
        let snapshot = client.get_chat(chat_id).map_err(client_error)?;
        if outcome_of(&snapshot).settled {
            return Ok(Some(snapshot));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(POLL.min(deadline.saturating_duration_since(Instant::now())));
    }
}

fn receipt(client: &Client, method: &str, route: &str, body: &Value) -> Result<String, String> {
    client.idempotency_key(method, route, body).map_err(client_error)
}

fn default_harness(client: &Client) -> Result<String, String> {
    let bootstrap = client.bootstrap().map_err(client_error)?;
    bootstrap.harnesses.iter().filter(|harness| harness.available).find(|harness| harness.id != "awui").or_else(|| bootstrap.harnesses.iter().find(|harness| harness.available)).map(|harness| harness.id.clone()).ok_or_else(|| "no harness is available on that server (run `awui doctor` there)".into())
}

fn inspect_of(snapshot: &ChatSnapshot, outcome: &Outcome) -> Value {
    let mut report = json!({
        "chatId": snapshot.chat_id, "status": snapshot.status, "title": snapshot.title,
        "harnessId": snapshot.harness_id, "workspace": snapshot.workspace.path,
        "items": snapshot.items.len(), "pending": snapshot.pending.len(),
        "queue": snapshot.queue.steering.len() + snapshot.queue.follow_up.len(),
        "answer": outcome.answer,
    });
    if let Some(error) = &outcome.error {
        report["error"] = json!(error);
    }
    if let Some(usage) = snapshot.usage.as_ref() {
        report["usage"] = json!(usage);
    }
    report
}

fn execute(command: &Command, env: &Env, working_dir: &Path, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, String> {
    let (base, client) = find_server(env)?;
    match command {
        Command::Run { prompt, harness, project, model, wait, json: json_output } => {
            let project = project.as_deref().map(PathBuf::from).unwrap_or_else(|| working_dir.to_path_buf());
            let project = if project.is_absolute() { project } else { working_dir.join(project) };
            let path = awui_core::platform::real_path(&project).unwrap_or(project).to_string_lossy().to_string();
            let body = json!({"path": path});
            let workspace: Workspace = client.open_workspace_with_key_at(&base, &path, Some(&receipt(&client, "POST", &workspace_route(&base), &body)?)).map_err(client_error)?;
            let harness = match harness {
                Some(id) => id.clone(),
                None => default_harness(&client)?,
            };
            let body = json!({"harnessId": harness, "workspaceId": workspace.id, "model": model});
            let created = client.create_chat_with_key(&body, Some(&receipt(&client, "POST", "/api/chats", &body)?)).map_err(client_error)?;
            let route = chat_route(&created.chat_id, "/messages");
            let prompt_body = json!({"text": prompt});
            client.send_message_with_key(&created.chat_id, prompt, Some(&receipt(&client, "POST", &route, &prompt_body)?)).map_err(client_error)?;
            if !wait {
                if *json_output {
                    writeln!(out, "{}", json!({"chatId": created.chat_id, "status": created.status, "answer": ""})).map_err(|error| error.to_string())?;
                } else {
                    writeln!(out, "{}", created.chat_id).map_err(|error| error.to_string())?;
                }
                return Ok(EXIT_OK);
            }
            if !json_output {
                crate::write_error(err, format!("chat {}", created.chat_id));
            }
            let Some(settled) = wait_for_settle(&client, &created.chat_id, DEFAULT_WAIT_SECONDS)? else {
                crate::write_error(err, format!("chat {} did not settle within {}s; it is still running there", created.chat_id, default_wait_text()));
                return Ok(EXIT_TIMEOUT);
            };
            report(&settled, *json_output, out, err)
        }
        Command::Send { chat_id, prompt } => {
            let route = chat_route(chat_id, "/messages");
            let body = json!({"text": prompt});
            client.send_message_with_key(chat_id, prompt, Some(&receipt(&client, "POST", &route, &body)?)).map_err(client_error)?;
            Ok(EXIT_OK)
        }
        Command::Wait { chat_id, timeout_seconds } => {
            let Some(settled) = wait_for_settle(&client, chat_id, *timeout_seconds)? else {
                crate::write_error(err, format!("chat {chat_id} did not settle within {timeout_seconds}s; it is still running there"));
                return Ok(EXIT_TIMEOUT);
            };
            report(&settled, false, out, err)
        }
        Command::Chats { json } => {
            let rows = live_chats(&client.sessions().map_err(client_error)?);
            if *json {
                writeln!(out, "{}", serde_json::to_string(&rows).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
            } else if rows.is_empty() {
                crate::write_error(err, "no chats are open on that server (`awui run` starts one)");
            } else {
                for row in rows {
                    writeln!(out, "{}\t{}\t{}\t{}", row.chat_id, status_text(&row.status), row.harness_id, row.title).map_err(|error| error.to_string())?;
                }
            }
            Ok(EXIT_OK)
        }
        Command::Inspect { chat_id, json } => {
            let snapshot = client.get_chat(chat_id).map_err(client_error)?;
            let outcome = outcome_of(&snapshot);
            if *json {
                writeln!(out, "{}", inspect_of(&snapshot, &outcome)).map_err(|error| error.to_string())?;
            } else {
                writeln!(out, "{}\t{}\t{}\t{}", snapshot.chat_id, status_text(&snapshot.status), snapshot.harness_id, snapshot.title).map_err(|error| error.to_string())?;
                writeln!(out, "items {} · pending {} · queue {} · {}", snapshot.items.len(), snapshot.pending.len(), snapshot.queue.steering.len() + snapshot.queue.follow_up.len(), snapshot.workspace.path).map_err(|error| error.to_string())?;
                if !outcome.answer.is_empty() {
                    writeln!(out, "{}", outcome.answer).map_err(|error| error.to_string())?;
                }
                if let Some(error) = &outcome.error {
                    crate::write_error(err, error);
                }
            }
            Ok(if outcome.error.is_none() { EXIT_OK } else { EXIT_FAILED })
        }
        Command::Logs { chat_id, tail, json } => {
            let snapshot = client.get_chat(chat_id).map_err(client_error)?;
            let start = tail.map_or(0, |tail| snapshot.items.len().saturating_sub(tail));
            let items = &snapshot.items[start..];
            if *json {
                writeln!(out, "{}", serde_json::to_string(items).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
            } else if items.is_empty() {
                crate::write_error(err, "the chat has no transcript yet");
            } else {
                for item in items {
                    let line = match item {
                        ChatItem::Tool(item) => format!("tool\t{}\t{}", item.name, item.summary),
                        ChatItem::Notice(item) => format!("notice\t{}\t{}", item.level, item.text),
                        ChatItem::Request(item) => format!("request\t{}{}", item.request.title, item.request.message.as_deref().filter(|text| !text.is_empty()).map(|text| format!(" — {text}")).unwrap_or_default()),
                        ChatItem::User(item) => format!("user\t{}", item.text),
                        ChatItem::Assistant(item) => format!("assistant\t{}", item.text),
                        ChatItem::Other(value) => format!("{}\t{}", value.get("kind").and_then(Value::as_str).unwrap_or("unknown"), value.get("text").and_then(Value::as_str).unwrap_or("")),
                    };
                    writeln!(out, "{line}").map_err(|error| error.to_string())?;
                }
            }
            Ok(EXIT_OK)
        }
        Command::Attach { session_id, harness, project: _, reclaim, ignore_herdr, json } => {
            let overview = client.sessions().map_err(client_error)?;
            let Some(session) = overview.sessions.iter().find(|row| row.id == *session_id) else {
                crate::write_error(err, format!("no session {session_id} on that server (see `awui chats --json`, whose live rows name their sessions)"));
                return Ok(EXIT_FAILED);
            };
            let Some(workspace_id) = session.workspace_id.as_deref() else {
                return Err("that session has no workspace to resume into".into());
            };
            let options = ResumeOptions { reclaim: *reclaim, ignore_herdr: *ignore_herdr };
            let body = json!({"harnessId": harness, "workspaceId": workspace_id, "sessionId": session_id, "reclaim": options.reclaim, "ignoreHerdr": options.ignore_herdr});
            let created = client.resume_chat_with(harness, workspace_id, session_id, &options, Some(&receipt(&client, "POST", "/api/chats/resume", &body)?)).map_err(client_error)?;
            if *json {
                writeln!(out, "{}", json!({"chatId": created.chat_id, "status": created.status, "title": created.title})).map_err(|error| error.to_string())?;
            } else {
                writeln!(out, "{}", created.chat_id).map_err(|error| error.to_string())?;
            }
            Ok(EXIT_OK)
        }
        Command::Help => Ok(EXIT_OK),
    }
}

fn default_wait_text() -> String {
    format!("{DEFAULT_WAIT_SECONDS:.0}")
}

/// Keep usage errors distinct from an unavailable or refusing server.
pub(crate) fn run(args: &[String], env: &Env, context: CliContext<'_>, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, String> {
    let command = match parse_command(args) {
        Ok(command) => command,
        Err(error) => {
            crate::write_error(err, error);
            crate::write_error(err, USAGE);
            return Ok(EXIT_USAGE);
        }
    };
    if matches!(command, Command::Help) {
        writeln!(out, "{USAGE}").map_err(|error| error.to_string())?;
        return Ok(EXIT_OK);
    }
    match execute(&command, env, context.working_dir, out, err) {
        Ok(code) => Ok(code),
        Err(error) => {
            crate::write_error(err, error);
            Ok(EXIT_FAILED)
        }
    }
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    fn args(text: &[&str]) -> Vec<String> {
        text.iter().map(|arg| (*arg).to_string()).collect()
    }

    #[test]
    fn parses_options_prompts_and_usage_errors() {
        assert_eq!(parse_command(&args(&["run", "--harness", "omp", "--project", "/p", "--model", "pi/gpt-5", "--wait", "--json", "fix", "the bug"])).unwrap(), Command::Run { prompt: "fix the bug".into(), harness: Some("omp".into()), project: Some("/p".into()), model: Some("pi/gpt-5".into()), wait: true, json: true });
        assert_eq!(parse_command(&args(&["send", "abc", "carry", "on"])).unwrap(), Command::Send { chat_id: "abc".into(), prompt: "carry on".into() });
        assert!(parse_command(&args(&["run"])).is_err());
        assert!(parse_command(&args(&["send", "abc", "--json", "hi"])).is_err());
        assert!(parse_command(&args(&["wait", "abc", "--timeout", "soon"])).is_err());
        assert!(parse_command(&args(&["logs", "abc", "--tail", "0"])).is_err());
        assert!(parse_command(&args(&["attach", "session"])).is_err());
        assert_eq!(parse_command(&args(&["run", "--help"])).unwrap(), Command::Help);
    }

    #[test]
    fn a_timeout_is_fractional_but_finite() {
        assert_eq!(parse_command(&args(&["wait", "abc", "--timeout", "0.2"])).unwrap(), Command::Wait { chat_id: "abc".into(), timeout_seconds: 0.2 });
        for invalid in ["0", "-1", "NaN", "inf"] {
            assert!(parse_command(&args(&["wait", "abc", "--timeout", invalid])).is_err());
        }
    }

    #[test]
    fn an_explicit_url_does_not_fall_back_to_another_server() {
        let env = Env::from_pairs(&[("AWUI_URL", " http://127.0.0.1:4911/// ")]);
        assert_eq!(candidates(&env), vec!["http://127.0.0.1:4911".to_string()]);
    }
    #[test]
    fn the_last_genuine_answer_wins_and_an_old_error_does_not_fail_a_new_turn() {
        let snapshot: ChatSnapshot = serde_json::from_value(json!({
            "chatId": "chat", "harnessId": "fake", "title": "test", "workspace": {"id":"w", "path":"/tmp", "name":"tmp"},
            "status": "idle", "config": {}, "capabilities": {},
            "items": [
                {"kind":"user", "id":"1", "text":"first"},
                {"kind":"notice", "id":"2", "level":"error", "text":"old failure"},
                {"kind":"user", "id":"3", "text":"second"},
                {"kind":"assistant", "id":"4", "text":"  Added the test.  "}
            ]
        })).unwrap();
        assert_eq!(outcome_of(&snapshot), Outcome { settled: true, ok: true, answer: "Added the test.".into(), error: None });
    }

    #[test]
    fn accepts_only_awui_health_and_reads_a_failed_model_call() {
        assert!(is_health(r#"{"ok":true,"build":"2c0210d6a6"}"#));
        assert!(is_health(r#"{"ok":true,"build":null}"#));
        assert!(!is_health(r#"{"ok":true}"#));
        assert!(!is_health(r#"{"status":"ok"}"#));
        assert!(!is_health("null"));
        assert!(!is_health("<html>hello</html>"));
        let snapshot: ChatSnapshot = serde_json::from_value(json!({
            "chatId": "chat", "harnessId": "fake", "title": "test", "workspace": {"id":"w", "path":"/tmp", "name":"tmp"},
            "status": "idle", "config": {}, "capabilities": {},
            "items": [
                {"kind":"user", "id":"1", "text":"prompt"},
                {"kind":"assistant", "id":"2", "text":"…"},
                {"kind":"assistant", "id":"3", "text":"  "},
                {"kind":"assistant", "id":"4", "text":"Model call refused.", "error":"Model call refused."}
            ]
        })).unwrap();
        assert_eq!(outcome_of(&snapshot), Outcome { settled: true, ok: false, answer: "Model call refused.".into(), error: Some("Model call refused.".into()) });
    }

    #[test]
    fn an_idle_chat_with_no_transcript_has_an_empty_successful_answer() {
        let snapshot: ChatSnapshot = serde_json::from_value(json!({
            "chatId": "chat", "harnessId": "fake", "title": "test", "workspace": {"id":"w", "path":"/tmp", "name":"tmp"},
            "status": "idle", "config": {}, "capabilities": {}, "items": []
        })).unwrap();
        assert!(outcome_of(&snapshot).ok);
    }
}
