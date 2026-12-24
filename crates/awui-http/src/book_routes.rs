//! The memory book routes (`/api/memory*`). The book is pi-book's shared
//! directory, not bot memory (`memory_tools.rs` serves `/api/bots/:id/memory`).
//! Memory is off unless config.yml's `memory.enabled` is true: the status route
//! says so, every other route refuses with 409 `memory_off`, and nothing is
//! created on disk. Every route sits behind the session gate; reads need
//! `chat.read`, edits `chat.write`.
use std::collections::BTreeMap;

use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use awui_core::book::book::Scope;
use awui_core::book::service::{BookService, MemoryConfig, ServiceConfig};
use awui_core::book::store::{StoreError, StoredChange};

use crate::app::{AppState, chat_or_404, error_response, object_body, require_grant, trusted_of, workspace_of};

/// Longest note fact stored; the route also accepts the appendix body cap.
const NOTE_BODY_LIMIT: usize = 32 * 1024;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/memory", get(list))
        .route("/api/memory/status", get(status))
        .route("/api/memory/project", get(project))
        .route("/api/memory/chapter", get(chapter))
        .route("/api/memory/notes", post(note))
        .route("/api/memory/appendix", post(save_appendix).delete(delete_appendix))
        .route("/api/memory/changes", get(changes))
        .route("/api/memory/changes/{id}/undo", post(undo))
}

fn service(state: &AppState) -> BookService {
    let read = state.user_config();
    let memory = MemoryConfig::from_user(read.as_ref().map(|r| &r.config));
    let env = &state.inner_env();
    BookService {
        config: ServiceConfig {
            memory,
            home: state.config().home.clone(),
            state_dir: state.config().state_dir.clone(),
            env_pi_memory_dir: env.get("PI_MEMORY_DIR").map(str::to_string),
            env_pi_coding_agent_dir: env.get("PI_CODING_AGENT_DIR").map(str::to_string),
        },
        shared: state.book_shared(),
    }
}

/// The memory book service at this moment (`memory.enabled` may change in config.yml).
pub fn book_service(state: &AppState) -> BookService {
    service(state)
}

fn refuse(error: StoreError) -> Response {
    let status = StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_REQUEST);
    let code = if status == StatusCode::SERVICE_UNAVAILABLE { "memory_busy" } else if status == StatusCode::INTERNAL_SERVER_ERROR { "memory_write_failed" } else { error.code };
    error_response(status, code, &error.message, None)
}

/// Run one service call off the async worker: the book's lock may wait up to 3 s.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, Response> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "memory_write_failed", "The memory book task failed", None))
}

fn grant(state: &AppState, req: &Request, write: bool) -> Result<(), Response> {
    if let Some(result) = require_grant(state, trusted_of(req).as_ref(), if write { "chat.write" } else { "chat.read" }) { Err(result) } else { Ok(()) }
}

fn query_param(req: &Request, key: &str) -> Option<String> {
    let query = req.uri().query()?;
    url::form_urlencoded::parse(query.as_bytes()).find(|(k, _)| k == key).map(|(_, v)| v.into_owned())
}

fn string_field(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(Value::as_str).map(str::to_string)
}

fn checked_string(body: &Value, key: &str, max: usize, allow_empty: bool) -> Result<Option<String>, Response> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.chars().count() <= max && (allow_empty || !text.is_empty()) => Ok(Some(text.clone())),
        Some(_) => Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", &format!("{key}: expected a string of at most {max} characters"), None)),
    }
}

fn reject_unknown(body: &Value, allowed: &[&str]) -> Result<(), Response> {
    let Some(object) = body.as_object() else {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "Expected an object body", None));
    };
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "An unknown field is not allowed", None));
    }
    Ok(())
}

fn scope_of(text: &str) -> Option<Scope> {
    match text {
        "user" => Some(Scope::User),
        "project" => Some(Scope::Project),
        _ => None,
    }
}

/// The page knows its chat or workspace by id; the book's name for that project comes from the folder's git remote.
async fn project(State(state): State<AppState>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, false) { return response; }
    let (chat, workspace) = (query_param(&req, "chatId"), query_param(&req, "workspaceId"));
    if [&chat, &workspace].into_iter().flatten().any(|id| id.encode_utf16().count() > 200) {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "An id is at most 200 characters", None);
    }
    let cwd = match chat.filter(|id| !id.is_empty()) {
        Some(id) => match chat_or_404(&state, &id) { Ok(chat) => chat.workspace.path.clone(), Err(response) => return response },
        None => match workspace_of(&state, workspace.as_deref().unwrap_or("")).await { Ok(workspace) => workspace.path, Err(response) => return response },
    };
    match blocking(move || service(&state).project_of(&cwd)).await {
        Ok(project) => Json(json!({ "project": project })).into_response(),
        Err(response) => response,
    }
}

async fn status(State(state): State<AppState>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, false) { return response; }
    let owned = state.clone();
    let status = match blocking(move || service(&owned).status()).await { Ok(status) => status, Err(response) => return response };
    let capture = state.capture_queue().status().to_json();
    Json(json!({
        "enabled": status.enabled,
        "path": status.path,
        "oversized": status.oversized,
        "chapters": status.chapters,
        "notes": status.notes,
        "journalDigests": status.journal_digests,
        "appendices": status.appendices,
        "embeddings": { "enabled": false, "reason": "embeddings are not part of this phase (BM25 keywords only)" },
        "recall": { "enabled": true, "budgetTokens": 600, "maxChars": 4800 },
        "capture": capture,
        "web": { "enabled": false },
    }))
    .into_response()
}

async fn list(State(state): State<AppState>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, false) { return response; }
    let project = query_param(&req, "project");
    let scope = query_param(&req, "scope");
    let query = query_param(&req, "query");
    if let Some(project) = &project {
        if project.len() > 48 || !project.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "project: lowercase letters, digits, or '-'", None);
        }
    }
    if let Some(scope) = &scope {
        if !matches!(scope.as_str(), "user" | "project" | "all") {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "scope: user, project, or all", None);
        }
    }
    if let Some(query) = &query {
        if query.chars().count() > 500 {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "query: at most 500 characters", None);
        }
    }
    let owned = state.clone();
    let result = blocking(move || service(&owned).list(project.as_deref(), scope.as_deref(), query.as_deref())).await;
    match result.and_then(|r| r.map_err(refuse)) {
        Ok(listed) => {
            let chapters: Vec<Value> = listed.chapters.iter().map(|c| {
                let mut row = serde_json::Map::new();
                row.insert("rel".into(), json!(c.rel));
                row.insert("scope".into(), json!(c.scope));
                if let Some(project) = &c.project { row.insert("project".into(), json!(project)); }
                row.insert("chapter".into(), json!(c.chapter));
                row.insert("title".into(), json!(c.title));
                row.insert("summary".into(), json!(c.summary));
                row.insert("sections".into(), json!(c.sections));
                row.insert("notes".into(), json!(c.notes));
                Value::Object(row)
            }).collect();
            let appendices: Vec<Value> = listed.appendices.iter().map(|a| {
                let mut row = serde_json::Map::new();
                row.insert("rel".into(), json!(a.rel));
                row.insert("scope".into(), json!(a.scope));
                if let Some(project) = &a.project { row.insert("project".into(), json!(project)); }
                row.insert("summary".into(), json!(a.summary));
                row.insert("date".into(), json!(a.date));
                Value::Object(row)
            }).collect();
            let mut body = serde_json::Map::new();
            body.insert("chapters".into(), json!(chapters));
            body.insert("appendices".into(), json!(appendices));
            if let Some(hits) = &listed.hits {
                let rows: Vec<Value> = hits.iter().map(|h| json!({"rel": h.rel, "section": h.section, "text": h.text, "score": h.score})).collect();
                body.insert("hits".into(), json!(rows));
            }
            Json(Value::Object(body)).into_response()
        }
        Err(response) => response,
    }
}

async fn chapter(State(state): State<AppState>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, false) { return response; }
    let Some(rel) = query_param(&req, "rel") else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "rel: Required", None);
    };
    if rel.is_empty() || rel.chars().count() > 200 {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "rel: at most 200 characters", None);
    }
    let owned = state.clone();
    let wanted = rel.clone();
    let result = blocking(move || service(&owned).chapter(&wanted)).await;
    match result.and_then(|r| r.map_err(refuse)) {
        Ok((text, hash)) => Json(json!({"rel": rel, "text": text, "hash": hash})).into_response(),
        Err(response) => response,
    }
}

async fn note(State(state): State<AppState>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, true) { return response; }
    let body = match object_body(req, NOTE_BODY_LIMIT).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if let Err(response) = reject_unknown(&body, &["op", "rel", "scope", "project", "chapter", "section", "old", "text"]) { return response; }
    let Some(op) = string_field(&body, "op") else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "op: Required", None);
    };
    if !matches!(op.as_str(), "add" | "update" | "delete") {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "op: add, update, or delete", None);
    }
    let checked = (|| -> Result<(Option<String>, Option<Scope>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>), Response> {
        let rel = checked_string(&body, "rel", 200, false)?;
        let scope = match checked_string(&body, "scope", 16, false)? {
            None => None,
            Some(text) => Some(scope_of(&text).ok_or_else(|| error_response(StatusCode::BAD_REQUEST, "invalid_request", "scope: user or project", None))?),
        };
        let project = checked_string(&body, "project", 48, true)?;
        if let Some(project) = &project {
            if !project.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "project: lowercase letters, digits, or '-'", None));
            }
        }
        let chapter = checked_string(&body, "chapter", 64, true)?;
        let section = checked_string(&body, "section", 120, true)?;
        let old = checked_string(&body, "old", 600, true)?;
        let text = checked_string(&body, "text", 600, true)?;
        Ok((rel, scope, project, chapter, section, old, text))
    })();
    let (rel, scope, project, chapter, section, old, text) = match checked {
        Ok(values) => values,
        Err(response) => return response,
    };
    let owned = state.clone();
    let result = blocking(move || service(&owned).note(&op, rel.as_deref(), scope, project.as_deref(), chapter.as_deref(), section.as_deref(), old.as_deref(), text.as_deref())).await;
    match result.and_then(|r| r.map_err(refuse)) {
        Ok((applied, change, rel)) => {
            Json(json!({
                "ok": applied.ok,
                "rel": rel,
                "note": applied.note,
                "changeId": change.as_ref().map(|c| c.id.clone()),
                "undo": change.as_ref().map(change_json),
            }))
            .into_response()
        }
        Err(response) => response,
    }
}

fn change_json(change: &StoredChange) -> Value {
    json!({"id": change.id, "at": change.at, "kind": change.kind, "rel": change.rel, "note": change.note, "undone": change.undone})
}

async fn save_appendix(State(state): State<AppState>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, true) { return response; }
    let body = match object_body(req, NOTE_BODY_LIMIT).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if let Err(response) = reject_unknown(&body, &["scope", "project", "title", "summary", "text"]) { return response; }
    let Some(scope_text) = string_field(&body, "scope") else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "scope: Required", None);
    };
    let Some(scope) = scope_of(&scope_text) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "scope: user or project", None);
    };
    let checked = (|| -> Result<(Option<String>, Option<String>, String, String), Response> {
        let project = checked_string(&body, "project", 48, true)?;
        if let Some(project) = &project {
            if !project.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "project: lowercase letters, digits, or '-'", None));
            }
        }
        let title = checked_string(&body, "title", 160, true)?.unwrap_or_default();
        let Some(summary) = checked_string(&body, "summary", 600, true)? else {
            return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "summary: Required", None));
        };
        let Some(text) = checked_string(&body, "text", 12000, true)? else {
            return Err(error_response(StatusCode::BAD_REQUEST, "invalid_request", "text: Required", None));
        };
        Ok((project, Some(title), summary, text))
    })();
    let (project, title, summary, text) = match checked {
        Ok(values) => values,
        Err(response) => return response,
    };
    let owned = state.clone();
    let result = blocking(move || service(&owned).save_appendix(scope, project.as_deref(), &title.unwrap_or_default(), &summary, &text)).await;
    match result.and_then(|r| r.map_err(refuse)) {
        Ok((ok, note, rel, change)) => Json(json!({
            "ok": ok,
            "rel": rel,
            "note": note,
            "changeId": change.as_ref().map(|c| c.id.clone()),
            "undo": change.as_ref().map(change_json),
        }))
        .into_response(),
        Err(response) => response,
    }
}

async fn delete_appendix(State(state): State<AppState>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, true) { return response; }
    let body = match object_body(req, NOTE_BODY_LIMIT).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    if let Err(response) = reject_unknown(&body, &["rel"]) { return response; }
    let Some(rel) = string_field(&body, "rel") else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "rel: Required", None);
    };
    let owned = state.clone();
    let result = blocking(move || service(&owned).delete_appendix(&rel)).await;
    match result.and_then(|r| r.map_err(refuse)) {
        Ok((note, change)) => Json(json!({
            "ok": true,
            "note": note,
            "changeId": change.as_ref().map(|c| c.id.clone()),
            "undo": change.as_ref().map(change_json),
        }))
        .into_response(),
        Err(response) => response,
    }
}

async fn changes(State(state): State<AppState>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, false) { return response; }
    let owned = state.clone();
    let result = blocking(move || service(&owned).changes()).await;
    match result.and_then(|r| r.map_err(refuse)) {
        Ok(list) => {
            let rows: Vec<Value> = list.iter().map(|c| json!({"id": c.id, "at": c.at, "kind": c.kind, "rel": c.rel, "note": c.note, "undone": c.undone})).collect();
            Json(json!({"changes": rows})).into_response()
        }
        Err(response) => response,
    }
}

async fn undo(State(state): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    if let Err(response) = grant(&state, &req, true) { return response; }
    let owned = state.clone();
    let result = blocking(move || service(&owned).undo(&id)).await;
    match result.and_then(|r| r.map_err(refuse)) {
        Ok((rel, text, change)) => Json(json!({
            "ok": true,
            "rel": rel,
            "text": text,
            "state": {"id": change.id, "at": change.at, "kind": change.kind, "rel": change.rel, "note": change.note, "undone": change.undone},
        }))
        .into_response(),
        Err(response) => response,
    }
}

/// The settings summary fields for the memory block (`memoryEnabled`, `memoryDir`),
/// read from config.yml's `memory:` with the off-by-default rule.
pub fn settings_memory_values(config: Option<&awui_core::user_config::UserConfig>) -> BTreeMap<&'static str, Value> {
    let memory = MemoryConfig::from_user(config);
    let mut out = BTreeMap::new();
    out.insert("memoryEnabled", json!(memory.enabled));
    out.insert("memoryDir", json!(memory.dir));
    let file = config.and_then(|c| c.memory.as_ref());
    let web = file.and_then(|m| m.web.as_ref());
    out.insert("memoryWebEnabled", json!(web.and_then(|w| w.enabled).unwrap_or(false)));
    out.insert("memoryWebHarnesses", json!(web.map(|w| w.harnesses.clone()).unwrap_or_default()));
    out
}
