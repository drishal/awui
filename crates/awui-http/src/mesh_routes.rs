//! The mesh's owner-facing REST surface (`src/server/mesh/routes.ts`): the Settings
//! dialog's Peers half and the real tasks peers own on this machine. Every route lives
//! under `/api` behind the same auth as settings; mutations additionally need
//! `settings.manage` and the mesh switch. Reads stay shaped when the mesh is off.
//! Constructing the shared task host opens no listener and no harness.
use axum::{
    extract::{Path, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};

use crate::app::{domain_error_response, error_response, object_body, require_grant, trusted_of, AppState};
use awui_mesh::approvals::Decision;
use awui_mesh::identity::{node_id_of, sas_of, Identity, SAS_CONTEXT};
use awui_mesh::policy::resolve_policies;
use awui_mesh::store::{merge_peers, pending_node_id, peer_transport, PinBook, PeerStore};

/// The one refusal every mutating route makes while the mesh is off: the same words the CLI exits 78 with.
const MESH_OFF_MESSAGE: &str = "The mesh is turned off: set mesh.enabled true in config.yml";

/// The mesh config is validated by the same owner loader the routes use; a supplied record can still be core-read.
fn mesh_config(state: &AppState) -> Option<awui_mesh::config::MeshFileConfig> {
    let read = state.user_config()?;
    match crate::mesh_config::resolve_mesh(&read) {
        Ok(mesh) => mesh,
        Err(error) => {
            state.log(&format!("{error}"));
            None
        }
    }
}

/// The mesh name the way the CLI spells it: config.yml's, else the hostname sanitized.
/// The TS server reads the real hostname; this port cannot without libc-wide calls in a
/// route, so an unnamed node is "awui" — the same default config.yml's parser applies.
fn mesh_name(state: &AppState) -> String {
    mesh_config(state).and_then(|mesh| mesh.name).unwrap_or_else(|| "awui".into())
}

/// Whether the mesh is on: `enabled: true` in config.yml is the only switch (`AWUI_MESH=0`
/// is an env force-off this port's Env never carries into a handler; the launcher, not the
/// route, owns it). A null mesh block is an off service.
fn mesh_enabled(state: &AppState) -> bool {
    mesh_config(state).is_some_and(|mesh| mesh.enabled == Some(true))
}

/// The file-backed stores, one per process-wide path (the PinBook serializes its own
/// read-modify-rename across instances, so a new one per call is correct and cheap).
fn pin_book(state: &AppState) -> PinBook {
    PinBook::new(state.config().state_dir.join("mesh").join("pins.json"))
}
fn peer_store(state: &AppState) -> PeerStore {
    PeerStore::new(state.config().state_dir.join("mesh").join("peers.json"))
}

/// The effective `mesh.listen` from config.yml, or null when this node answers no TLS port.
/// Reads only answer the configured address: whether a listener is up is the service's own
/// runtime fact, and this module never starts one.
fn listen_of(state: &AppState) -> Option<Value> {
    let listen = mesh_config(state)?.listen?;
    Some(json!({ "host": listen.host, "port": listen.port }))
}

/// The guard every mutating route shares: a settings.manage grant (a remote session needs
/// the invitation's grant; local and full-password sessions pass) and the mesh switch.
/// It borrows the request only within one synchronous call: an await across the borrow
/// would make the handler's future `!Send`, which axum's Handler bound refuses.
fn owner_gate(state: &AppState, req: &Request) -> Result<(), Response> {
    if let Some(refusal) = require_grant(state, trusted_of(req).as_ref(), "settings.manage") {
        return Err(refusal);
    }
    if !mesh_enabled(state) {
        return Err(error_response(StatusCode::CONFLICT, "mesh_off", MESH_OFF_MESSAGE, None));
    }
    Ok(())
}

/// A request body that must be a JSON object, read once through the shared body reader.
async fn json_object(req: Request, limit: usize) -> Result<Value, Response> {
    object_body(req, limit).await
}


/// Every peer both sources know (config.yml and peers.json, config winning on a name
/// clash), each labelled with where it came from and whether an outbound pin exists.
/// A peer entry config.yml would not accept is skipped: the config parse already refuses
/// such a file at startup, so a row here is always one the routes can name.
fn peer_rows(state: &AppState, pinned: &std::collections::BTreeSet<String>) -> Vec<Value> {
    let Some(config_mesh) = mesh_config(state) else { return Vec::new() };

    let saved = peer_store(state).read().unwrap_or_default();
    let from_config = config_mesh.peers.iter().map(|peer| peer.name.to_ascii_lowercase()).collect::<std::collections::BTreeSet<_>>();
    merge_peers(&config_mesh.peers, &saved)
        .into_iter()
        .filter_map(|peer| {
            let transport = peer_transport(&peer)?;
            let address = peer.ssh.clone().or_else(|| peer.docker.clone()).or_else(|| peer.tls.clone()).unwrap_or_default();
            let source = if from_config.contains(&peer.name.to_ascii_lowercase()) { "config" } else { "ui" };
            Some(json!({
                "name": peer.name,
                "transport": transport,
                "address": address,
                "source": source,
                "pinned": pinned.contains(&peer.name),
            }))
        })
        .collect()
}

/// `GET /api/mesh`: one read of everything the Peers section shows. With the mesh off the
/// lists are honestly empty (no link can exist) while the node's own name, id and peers
/// stay visible: a person turning the mesh on wants to see what turning it on would reach.
/// A broken identity file is one `nodeId: null`, not a dead dialog.
async fn overview(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let enabled = mesh_enabled(&state);
    // The identity loads on the first use, exactly as every mesh surface loads it (P0):
    // a view with no identity file yet creates one, and a broken file is never regenerated.
    let identity = Identity::load_or_create(&state.config().state_dir).ok();
    let book = pin_book(&state);
    let pins = empty_pins_if_unreadable(book.snapshot());
    let pinned = pins.outbound.keys().cloned().collect::<std::collections::BTreeSet<_>>();
    // The pending list and its SAS answers need this node's own key; with no readable
    // identity there is no SAS to compare, so the requests are still listed, unnamed.
    let pending = identity
        .as_ref()
        .map(|identity| {
            pins.pending
                .iter()
                .filter_map(|(_key, pin)| {
                    let node = pending_node_id(pin).ok()?;
                    let public_key = hex_key(&pin.public_key)?;
                    let row = json!({
                        "nodeId": node,
                        "name": pin.name,
                        "sas": sas_of(&public_key, identity.public_key(), SAS_CONTEXT),
                        "seenAt": pin.seen_at,
                    });
                    Some(match &pin.invited {
                        Some(invited) => json!({ "nodeId": row["nodeId"], "name": row["name"], "sas": row["sas"], "seenAt": pin.seen_at, "invitedPolicy": invited.policy }),
                        None => row,
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let queue = state.mesh_approvals().clone();
    let approvals = queue.list(crate::security::now_millis())
        .into_iter()
        .map(|approval| {
            json!({
                "id": approval.id,
                "peerName": approval.peer_name,
                "nodeId": approval.node_id,
                "method": approval.method,
                "cap": approval.cap,
                "summary": approval.summary,
                "root": approval.root,
                "createdAt": approval.created_at,
                "expiresAt": approval.expires_at,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({
        "enabled": enabled,
        "name": mesh_name(&state),
        "nodeId": identity.as_ref().map(|identity| node_id_of(identity.public_key())),
        "listen": if enabled { listen_of(&state) } else { None },
        "policies": policy_names(mesh_config(&state).as_ref()),
        "peers": peer_rows(&state, &pinned),
        "pending": pending,
        "approvals": approvals,
    }))
    .into_response()
}

/// The policy names an Accept or an invite may choose: the built-ins plus mesh.policies.
/// A policy set config.yml would refuse falls back to the built-ins alone, the same
/// floor the wire's own resolver answers with.
fn policy_names(mesh: Option<&awui_mesh::config::MeshFileConfig>) -> Vec<String> {
    let raw = mesh.map(|mesh| &mesh.policies).cloned().unwrap_or_default();
    resolve_policies(&raw).map(|resolved| resolved.into_keys().collect()).unwrap_or_else(|_| {
        resolve_policies(&Default::default()).map(|resolved| resolved.into_keys().collect()).unwrap_or_default()
    })
}

/// A pins file that cannot be read is an honestly empty one: a malformed file must never
/// dead-end the whole view, and `read_pins`'s own empty-file answer is the same shape.
fn empty_pins_if_unreadable(read: Result<awui_mesh::store::IdentityFile, String>) -> awui_mesh::store::IdentityFile {
    match read {
        Ok(pins) => pins,
        Err(_) => awui_mesh::store::IdentityFile { v: 1, outbound: Default::default(), inbound: Default::default(), pending: Default::default() },
    }
}

fn hex_key(encoded: &str) -> Option<[u8; 32]> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded).ok()?;
    bytes.try_into().ok()
}

/// A request id the wire bounds: pending node ids and approval ids are generated slugs.
fn path_segment(state: &AppState, value: &str) -> Result<String, Response> {
    if value.is_empty() || value.len() > 200 || value.chars().any(|c| c.is_control()) {
        return Err(error_response(StatusCode::NOT_FOUND, "unknown_pending", "No pending request from that node", None));
    }
    let _ = state;
    Ok(value.to_string())
}


/// `POST /api/mesh/pending/:nodeId/accept` { policy }: the pin the CLI's `peer accept`
/// would write, with the same policy check (a typo must never pin a caller to the "none"
/// floor silently) and the same SAS the view already showed beside the button.
/// The request this Accept answered is spent: it leaves the pending list, so the dialog
/// never shows a caller it already pinned.
async fn accept_pending(
    State(state): State<AppState>,
    Path(node_id): Path<String>,
    req: Request,
) -> Response {
    if let Err(refusal) = owner_gate(&state, &req) {
        return refusal;
    }
    let body = match json_object(req, 4 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(policy) = body.get("policy").and_then(Value::as_str) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "policy: must be a string", None);
    };
    if !policy.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') || policy.is_empty() || policy.len() > 32 {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "policy: must be a lowercase name of letters, digits, '_' or '-', 1..32 characters", None);
    }
    if !policy_names(mesh_config(&state).as_ref()).iter().any(|name| name == policy) {
        return error_response(StatusCode::BAD_REQUEST, "unknown_policy", &format!("no mesh policy named \"{policy}\" is configured here"), None);
    }
    if let Err(response) = path_segment(&state, &node_id) {
        return response;
    }
    let book = pin_book(&state);
    let pins = empty_pins_if_unreadable(book.snapshot());
    let Some(pending) = pins.pending.get(&node_id) else {
        return error_response(StatusCode::NOT_FOUND, "unknown_pending", "No pending request from that node; it may have expired or been rejected", None);
    };
    let Ok(public_key) = hex_key(&pending.public_key).ok_or_else(|| {
        error_response(StatusCode::INTERNAL_SERVER_ERROR, "identity_error", "the pending pin has no readable public key", None)
    }) else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "identity_error", "the pending pin has no readable public key", None);
    };
    let name = pending.name.clone();
    let now = crate::security::now_millis();
    if let Err(message) = book.set_inbound(public_key, &name, policy, "accept", now) {
        return domain_error_response(StatusCode::BAD_REQUEST, "pin_not_written".into(), &message);
    }
    if let Err(message) = book.remove_pending(&node_id) {
        return domain_error_response(StatusCode::BAD_REQUEST, "pin_not_written".into(), &message);
    }
    Json(json!({ "accepted": true, "name": name })).into_response()
}

/// `POST /api/mesh/pending/:nodeId/reject`: forgetting the request only — the caller
/// stays unpinned (its next hello lands in pending again), and any invite it redeemed
/// is spent already.
async fn reject_pending(
    State(state): State<AppState>,
    Path(node_id): Path<String>,
    req: Request,
) -> Response {
    if let Err(refusal) = owner_gate(&state, &req) {
        return refusal;
    }
    if let Err(response) = path_segment(&state, &node_id) {
        return response;
    }
    let removed = pin_book(&state).remove_pending(&node_id).unwrap_or(false);
    if !removed {
        return error_response(StatusCode::NOT_FOUND, "unknown_pending", "No pending request from that node", None);
    }
    Json(json!({ "rejected": true })).into_response()
}

/// `POST /api/mesh/approvals/:id` { decision }: one ask approval answered, exactly the
/// CLI's three decisions, on the one queue every link waits on. The queue is process
/// memory, so a decision names a card this server still holds; the answer a waiter sees
/// is `allow` for either allow decision, `deny` for deny.
async fn decide_approval(
    State(state): State<AppState>,
    Path(id): Path<String>,
    req: Request,
) -> Response {
    if let Err(refusal) = owner_gate(&state, &req) {
        return refusal;
    }
    let body = match json_object(req, 4 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(decision) = body.get("decision").and_then(Value::as_str) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "decision: must be a string", None);
    };
    let decision = match decision {
        "allow-once" => Decision::AllowOnce,
        "allow-for-link" => Decision::AllowForLink,
        "deny" => Decision::Deny,
        other => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                &format!("decision: must be one of \"allow-once\", \"allow-for-link\", \"deny\" (got \"{other}\")"),
                None,
            )
        }
    };
    if id.is_empty() || id.len() > 128 || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_') {
        return error_response(StatusCode::NOT_FOUND, "unknown_approval", "No mesh approval with that id is pending on this node", None);
    }
    // The one process-wide queue: a decision names a card a served link raised on it.
    let queue = state.mesh_approvals().clone();
    if queue.decide(&id, decision, crate::security::now_millis()) == awui_mesh::approvals::Verdict::NotFound {
        return error_response(StatusCode::NOT_FOUND, "unknown_approval", "No mesh approval with that id is pending on this node", None);
    }
    Json(json!({ "decided": true })).into_response()
}

/// `GET /api/mesh/tasks`: each real peer-owned Chat and its pending request summaries.
/// With the mesh off this hides live records without claiming to dispose them; daemon
/// cleanup is a separate lifecycle slice. No secret values or transcript rows cross it.
async fn tasks(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if !mesh_enabled(&state) { return Json(json!({ "tasks": [] })).into_response() }
    let tasks = state.mesh_task_host().list_all().into_iter().map(|task| {
        json!({
            "remoteTaskId": task.remote_task_id,
            "chatId": task.chat.chat_id,
            "peerName": task.peer_name,
            "nodeId": task.node_id,
            "harness": task.harness,
            "cwd": task.cwd,
            "state": task.chat.status().as_str(),
            "pendingRequests": task.chat.pending_requests().into_iter().filter_map(pending_request).collect::<Vec<_>>(),
            "createdAt": task.created_at,
        })
    }).collect::<Vec<_>>();
    Json(json!({ "tasks": tasks })).into_response()
}

/// The two plain-approval answers the composer and TS's shared approval rules expose.
/// Questions without this exact shape have no Approve/Deny shortcut.
fn approval_answers(request: &Value) -> Option<Value> {
    let kind = request.get("kind").and_then(Value::as_str)?;
    if kind == "confirm" {
        return Some(json!({ "approve": { "kind": "confirm", "confirmed": true }, "deny": { "kind": "confirm", "confirmed": false } }));
    }
    if kind != "select" { return None }
    let options = request.get("options").and_then(Value::as_array)?;
    if options.len() != 2 { return None }
    let find = |word: &str| options.iter().find_map(|option| option.as_str().filter(|value| value.eq_ignore_ascii_case(word)));
    let (Some(approve), Some(deny)) = (find("approve"), find("deny")) else { return None };
    Some(json!({ "approve": { "kind": "select", "value": approve }, "deny": { "kind": "select", "value": deny } }))
}

fn pending_request(request: Value) -> Option<Value> {
    let id = request.get("id").and_then(Value::as_str)?.to_string();
    let kind = request.get("kind").and_then(Value::as_str)?.to_string();
    let summary = request.get("title").and_then(Value::as_str)?.to_string();
    let mut row = json!({ "id": id, "kind": kind, "summary": summary });
    if let Some(approval) = approval_answers(&request) { row["approval"] = approval; }
    Some(row)
}
// Integration tests check the exact select spelling through the same serializer.
#[doc(hidden)]
pub fn pending_for_test(request: Value) -> Value { pending_request(request).expect("the test request has its public identity") }

fn unknown_task() -> Response {
    error_response(StatusCode::NOT_FOUND, "unknown_task", "No mesh task with that id is open on this node", None)
}

fn invalid(reason: &str) -> Response {
    error_response(StatusCode::BAD_REQUEST, "invalid_request", reason, None)
}

/// The TS answerSchema, including each union member's actual required fields and bounds.
fn valid_answer(answer: &Value) -> Result<(), Response> {
    let Some(fields) = answer.as_object() else { return Err(invalid("answer: must be an object")) };
    let Some(kind) = fields.get("kind").and_then(Value::as_str) else { return Err(invalid("answer.kind: select, confirm, input, editor, form, or cancel is required")) };
    let string = |name: &str, maximum: usize| -> Result<(), Response> {
        match fields.get(name).and_then(Value::as_str) {
            Some(value) if value.chars().count() <= maximum => Ok(()),
            _ => Err(invalid(&format!("answer.{name}: a string of at most {maximum} characters is required"))),
        }
    };
    let allowed: &[&str] = match kind {
        "select" => { string("value", 10_000)?; &["kind", "value"] }
        "confirm" => {
            if !fields.get("confirmed").is_some_and(Value::is_boolean) { return Err(invalid("answer.confirmed: a boolean is required")) }
            &["kind", "confirmed"]
        }
        "input" => { string("value", 100_000)?; &["kind", "value"] }
        "editor" => { string("value", 1_000_000)?; &["kind", "value"] }
        "cancel" => &["kind"],
        "form" => {
            let Some(data) = fields.get("data").and_then(Value::as_object).filter(|data| data.len() <= 500) else { return Err(invalid("answer.data: at most 500 form controls are required")) };
            for (name, value) in data {
                let valid = match value {
                    Value::String(text) => text.chars().count() <= 100_000,
                    Value::Number(number) => number.as_f64().is_some_and(f64::is_finite),
                    Value::Array(values) => !values.is_empty() && values.len() <= 1_000 && values.iter().all(|value| value.as_str().is_some_and(|text| text.chars().count() <= 10_000)),
                    _ => false,
                };
                if name.is_empty() || name.chars().count() > 200 || !valid { return Err(invalid("answer.data: a bounded object of named form controls is required")) }
            }
            &["kind", "data"]
        }
        _ => return Err(invalid("answer.kind: select, confirm, input, editor, form, or cancel is required")),
    };
    if fields.keys().any(|key| !allowed.contains(&key.as_str())) { return Err(invalid("answer: unknown fields are not accepted")) }
    Ok(())
}

fn task_answer_body(body: &Value) -> Result<(&str, &Value, Option<&str>), Response> {
    if body.as_object().is_some_and(|fields| fields.keys().any(|key| !matches!(key.as_str(), "requestId" | "answer" | "denialReason"))) {
        return Err(invalid("only requestId, answer, and denialReason are accepted"));
    }
    let Some(request_id) = body.get("requestId").and_then(Value::as_str).filter(|id| !id.is_empty() && id.len() <= 128) else { return Err(invalid("requestId: 1-128 characters are required")) };
    let Some(answer) = body.get("answer") else { return Err(invalid("answer: an answer object is required")) };
    valid_answer(answer)?;
    let denial_reason = match body.get("denialReason") {
        None => None,
        Some(value) => match value.as_str().map(str::trim) {
            Some(reason) if !reason.is_empty() && reason.chars().count() <= 4_000 => Some(reason),
            _ => return Err(invalid("denialReason: 1-4000 characters are required")),
        },
    };
    Ok((request_id, answer, denial_reason))
}

/// `POST /api/mesh/tasks/:remoteTaskId/answer`: the real Chat's first-answer-wins rule.
async fn answer_task(State(state): State<AppState>, Path(remote_task_id): Path<String>, req: Request) -> Response {
    if let Err(refusal) = owner_gate(&state, &req) { return refusal }
    let Some(task) = state.mesh_task_host().peek(&remote_task_id) else { return unknown_task() };
    let body = match json_object(req, 2 * 1024 * 1024).await { Ok(body) => body, Err(response) => return response };
    let (request_id, answer, denial_reason) = match task_answer_body(&body) { Ok(parsed) => parsed, Err(response) => return response };
    match task.chat.answer(&request_id, answer.clone(), denial_reason) {
        Ok(outcome) => Json(json!({ "outcome": outcome })).into_response(),
        Err((status, code, message)) => error_response(StatusCode::from_u16(status).unwrap_or(StatusCode::CONFLICT), code, message, None),
    }
}

/// `POST /api/mesh/tasks/:remoteTaskId/abort`: the same stop as the ordinary chat.
async fn abort_task(State(state): State<AppState>, Path(remote_task_id): Path<String>, req: Request) -> Response {
    if let Err(refusal) = owner_gate(&state, &req) { return refusal }
    let Some(task) = state.mesh_task_host().peek(&remote_task_id) else { return unknown_task() };
    task.chat.abort();
    Json(json!({ "aborted": true })).into_response()
}

/// `GET /api/mesh/terms`: this host's peer terminals. The target-side terminal host is a
/// later slice; the route answers the honest empty shape so the dialog's section never
/// draws a refusal where a list belongs.
async fn terms(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "terms": [] })).into_response()
}

/// The router app.ts's `/api/mesh` mount would merge. Reads need a session only;
/// mutations add the `settings.manage` grant and the mesh switch, exactly as the
/// TS router mounts behind `requireGrant("settings.manage")`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/mesh", get(overview))
        .route("/api/mesh/", get(overview))
        .route("/api/mesh/tasks", get(tasks))
        .route("/api/mesh/tasks/{remote_task_id}/answer", post(answer_task))
        .route("/api/mesh/tasks/{remote_task_id}/abort", post(abort_task))
        .route("/api/mesh/terms", get(terms))
        .route("/api/mesh/pending/{node_id}/accept", post(accept_pending))
        .route("/api/mesh/pending/{node_id}/reject", post(reject_pending))
        .route("/api/mesh/approvals/{id}", post(decide_approval))
}


#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_names_list_the_built_ins_and_configured_entries() {
        let raw: awui_mesh::config::MeshFileConfig = serde_json::from_str(r#"{"policies":{"lab":{"caps":["fs.read"]}}}"#).unwrap();
        let names = policy_names(Some(&raw));
        assert!(names.contains(&"worker".to_string()));
        assert!(names.contains(&"lab".to_string()));
        assert_eq!(policy_names(None).len(), 3, "the built-ins alone");
    }

    #[test]
    fn an_approval_decision_keeps_the_wire_words() {
        assert_eq!(serde_json::to_value(Decision::AllowOnce).unwrap(), "allow-once");
        assert_eq!(serde_json::to_value(Decision::AllowForLink).unwrap(), "allow-for-link");
        assert_eq!(serde_json::to_value(Decision::Deny).unwrap(), "deny");
    }
}
