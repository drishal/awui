//! `/api/setup`: what the first-run screens need beyond Settings' own routes. Whether setup is still to be done, where
//! a missing agent is installed from, and signing in to an agent through its own CLI, which opens the person's browser
//! and needs no terminal. All of it is for the person at this machine: a login opens a browser here.
use std::collections::HashMap;
use std::io::Read as _;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use awui_core::process::OwnedChild;
use awui_core::setup::{self, SetupStatus};
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Map, Value, json};

use crate::app::{AppState, error_response, object_body, require_grant, require_this_machine, trusted_of};

/// A sign-in page nobody finishes does not keep the agent's login waiting for good.
const LOGIN_LIMIT: Duration = Duration::from_secs(10 * 60);
/// A login prints an address and a line or two; nothing past this is read for it.
const LOGIN_OUTPUT: u64 = 64 * 1024;

struct Login {
    child: Arc<OwnedChild>,
    /// The address it printed, for a browser that did not open by itself.
    page: Arc<OnceLock<String>>,
}

/// What this server has learned about sign-ins since it started. Only the yes or no is kept, never an account.
#[derive(Default)]
pub struct Logins {
    known: Mutex<HashMap<String, bool>>,
    running: Mutex<HashMap<String, Login>>,
    /// Logins that ended without signing in, until the next try.
    failed: Mutex<std::collections::HashSet<String>>,
}

fn refusal(state: &AppState, req: &Request) -> Option<Response> {
    let trusted = trusted_of(req);
    require_grant(state, trusted.as_ref(), "settings.manage").or_else(|| require_this_machine(trusted.as_ref(), "Setup can only be done on the machine running the server"))
}

/// An agent's own program and the variables its chats are started with.
fn launch_of(state: &AppState, id: &str) -> (String, Vec<(String, String)>) {
    let launch = state.config().launch.iter().find(|(name, _)| name == id).map(|(_, launch)| launch.clone()).unwrap_or_default();
    let mut environment: Vec<(String, String)> = awui_core::platform::environment().filter(|(name, _)| !launch.env.iter().any(|(own, _)| own == name)).collect();
    environment.extend(launch.env.0);
    (launch.command.unwrap_or_else(|| id.to_string()), environment)
}

async fn ask(state: &AppState, id: String) {
    let (program, environment) = launch_of(state, &id);
    let asked = id.clone();
    let answer = tokio::task::spawn_blocking(move || setup::ask_signed_in(&asked, &program, environment)).await.ok().flatten();
    if let Ok(mut known) = state.setup_logins().known.lock() {
        match answer {
            Some(answer) => known.insert(id, answer),
            None => known.remove(&id),
        };
    }
}

/// Settle the logins that have ended: ask the agent whether it worked, rather than trust an exit code.
async fn settle(state: &AppState) {
    let logins = state.setup_logins();
    let ended: Vec<String> = {
        let Ok(mut running) = logins.running.lock() else { return };
        let ended: Vec<String> = running.iter().filter(|(_, login)| !matches!(login.child.try_wait(), Ok(None))).map(|(id, _)| id.clone()).collect();
        for id in &ended { running.remove(id); }
        ended
    };
    for id in ended {
        ask(state, id.clone()).await;
        let signed_in = logins.known.lock().is_ok_and(|known| known.get(&id) == Some(&true));
        if !signed_in && let Ok(mut failed) = logins.failed.lock() { failed.insert(id); }
    }
}

fn view(state: &AppState) -> Value {
    let logins = state.setup_logins();
    let (Ok(known), Ok(running), Ok(failed)) = (logins.known.lock(), logins.running.lock(), logins.failed.lock()) else { return json!({}) };
    let agents: Map<String, Value> = state.harnesses().iter().map(|row| {
        let mut agent = Map::new();
        if let Some(page) = setup::install_page(&row.id) { agent.insert("installPage".into(), json!(page)); }
        let (program, environment) = launch_of(state, &row.id);
        agent.insert("installed".into(), json!(row.available || setup::installed(&program, &environment)));
        if row.available && setup::sign_in(&row.id).is_some() {
            if let Some(login) = running.get(&row.id) {
                agent.insert("signIn".into(), json!("waiting"));
                if let Some(page) = login.page.get() { agent.insert("signInPage".into(), json!(page)); }
            } else if let Some(signed_in) = known.get(&row.id) {
                agent.insert("signIn".into(), json!(if *signed_in { "in" } else { "out" }));
                if !signed_in && failed.contains(&row.id) { agent.insert("signInFailed".into(), json!(true)); }
            }
        }
        (row.id.clone(), Value::Object(agent))
    }).collect();
    json!({ "pending": setup::pending(&state.config().state_dir), "agents": agents })
}

/// `GET /api/setup`: a page polls this while a login waits, so it only asks the agents themselves on `?fresh=1`.
async fn read(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = refusal(&state, &req) { return refusal; }
    let fresh = req.uri().query().is_some_and(|query| query.split('&').any(|part| part == "fresh=1"));
    if fresh {
        state.harnesses_settled().await;
        let ids: Vec<String> = state.harnesses().into_iter().filter(|row| row.available && setup::sign_in(&row.id).is_some()).map(|row| row.id).collect();
        let mut asking = tokio::task::JoinSet::new();
        for id in ids {
            let state = state.clone();
            asking.spawn(async move { ask(&state, id).await });
        }
        while asking.join_next().await.is_some() {}
    }
    settle(&state).await;
    Json(view(&state)).into_response()
}

/// `POST /api/setup { status }`: the screens were finished, skipped, or are wanted again.
async fn write(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = refusal(&state, &req) { return refusal; }
    let body = match object_body(req, 4 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(status) = body.get("status").cloned().and_then(|status| serde_json::from_value::<SetupStatus>(status).ok()) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "status: must be pending, completed or skipped", None);
    };
    match setup::save(&state.config().state_dir, status) {
        Ok(()) => Json(view(&state)).into_response(),
        Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "setup_not_saved", "The answer could not be written to the state folder", None),
    }
}

/// `POST /api/setup/agents/{id}/sign-in`: start the agent's own login. The command is one of setup's, never the client's.
async fn sign_in(State(state): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    if let Some(refusal) = refusal(&state, &req) { return refusal; }
    let Some(known) = state.harnesses().iter().find(|row| row.id == id && row.available).and_then(|row| setup::sign_in(&row.id)) else {
        return error_response(StatusCode::NOT_FOUND, "no_sign_in", "This agent signs in on its own, in its first chat", None);
    };
    let logins = state.setup_logins();
    if logins.running.lock().is_ok_and(|running| running.contains_key(&id)) { return Json(view(&state)).into_response(); }
    let (program, environment) = launch_of(&state, &id);
    let mut command = awui_core::process::command(&program, &environment);
    // Its input stays open and unanswered: a closed one reads as the person giving up.
    command.args(known.login).env_clear().envs(environment).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = match tokio::task::spawn_blocking(move || OwnedChild::spawn(command)).await {
        Ok(Ok(child)) => Arc::new(child),
        _ => return error_response(StatusCode::BAD_GATEWAY, "sign_in_failed", "The agent's sign-in could not be started", None),
    };
    let page = Arc::new(OnceLock::new());
    // What it says may carry a one-time code, so it is searched for the address and then dropped, never logged.
    let outputs: [Option<Box<dyn std::io::Read + Send>>; 2] = [child.take_stdout().map(|pipe| Box::new(pipe) as _), child.take_stderr().map(|pipe| Box::new(pipe) as _)];
    for mut output in outputs.into_iter().flatten() {
        let page = page.clone();
        let _ = std::thread::Builder::new().name("awui-sign-in".into()).spawn(move || {
            let (mut text, mut buffer) = (Vec::new(), [0u8; 4096]);
            while let Ok(read @ 1..) = output.read(&mut buffer) {
                if (text.len() as u64) < LOGIN_OUTPUT { text.extend_from_slice(&buffer[..read]); }
                // A line that has not ended yet may hold half an address.
                let whole = text.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
                if let Some(found) = setup::sign_in_page(&String::from_utf8_lossy(&text[..whole])) { let _ = page.set(found.to_string()); }
            }
        });
    }
    if let Ok(mut failed) = logins.failed.lock() { failed.remove(&id); }
    if let Ok(mut running) = logins.running.lock() { running.insert(id, Login { child: child.clone(), page }); }
    tokio::spawn(async move {
        tokio::time::sleep(LOGIN_LIMIT).await;
        let _ = tokio::task::spawn_blocking(move || child.terminate()).await;
    });
    (StatusCode::ACCEPTED, Json(view(&state))).into_response()
}

/// `DELETE /api/setup/agents/{id}/sign-in`: stop waiting for it.
async fn stop_sign_in(State(state): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    if let Some(refusal) = refusal(&state, &req) { return refusal; }
    let login = state.setup_logins().running.lock().ok().and_then(|mut running| running.remove(&id));
    if let Some(login) = login { let _ = tokio::task::spawn_blocking(move || login.child.terminate()).await; }
    Json(view(&state)).into_response()
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/setup", get(read).post(write))
        .route("/api/setup/agents/{id}/sign-in", post(sign_in).delete(stop_sign_in))
}
