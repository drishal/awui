//! Two short lists a person keeps beside their agents, each its own state file written whole: recipes (worker plans to
//! draft from again, `awui_orchestrate::recipes`) and lineups (which model and level each agent runs on, by name). A
//! lineup changes nothing by itself: a client shows what would change and saves each agent the ordinary way.
use std::{path::PathBuf, sync::Mutex};

use awui_orchestrate::recipes::Recipe;
use axum::{extract::{Path, Request, State}, http::StatusCode, response::{IntoResponse, Response}, routing::get, Json, Router};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

use crate::app::{error_response, object_body, require_grant, trusted_of, AppState};

pub const MAX_KEPT: usize = 32;
const MAX_LINEUP_AGENTS: usize = 64;

pub trait Item: Clone + Serialize + DeserializeOwned { fn id(&self) -> &str; }
impl Item for Recipe { fn id(&self) -> &str { &self.id } }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineupAgent { pub bot_id: String, #[serde(default)] pub model: Option<String>, #[serde(default)] pub thinking_level: Option<String> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lineup { #[serde(default)] pub id: String, pub name: String, pub agents: Vec<LineupAgent> }
impl Item for Lineup { fn id(&self) -> &str { &self.id } }

pub struct Shelf<T> { items: Mutex<Vec<T>>, file: PathBuf }
impl<T: Item> Shelf<T> {
    /// What the file holds; an entry that no longer reads is left out rather than losing the rest.
    pub fn open(file: PathBuf) -> Self {
        let rows: Vec<Value> = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        Self { items: Mutex::new(rows.into_iter().filter_map(|row| serde_json::from_value(row).ok()).take(MAX_KEPT).collect()), file }
    }
    fn held(&self) -> std::sync::MutexGuard<'_, Vec<T>> { self.items.lock().unwrap_or_else(|error| error.into_inner()) }
    pub fn list(&self) -> Vec<T> { self.held().clone() }
    /// Keep it under its id, in place of the one that had it.
    pub fn put(&self, item: T) -> Result<(), String> {
        let mut held = self.held();
        let mut next = held.clone();
        match next.iter().position(|old| old.id() == item.id()) {
            Some(at) => next[at] = item,
            None if next.len() >= MAX_KEPT => return Err(format!("At most {MAX_KEPT} can be saved; delete one first")),
            None => next.push(item),
        }
        self.write(&mut held, next)
    }
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        let mut held = self.held();
        let next: Vec<T> = held.iter().filter(|item| item.id() != id).cloned().collect();
        if next.len() == held.len() { return Ok(false); }
        self.write(&mut held, next).map(|_| true)
    }
    fn write(&self, held: &mut Vec<T>, next: Vec<T>) -> Result<(), String> {
        awui_core::state::write_json_sync(&self.file, &next).map_err(|error| format!("It could not be saved: {error}"))?;
        *held = next;
        Ok(())
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/recipes", get(list_recipes)).route("/api/recipes/{id}", axum::routing::put(put_recipe).delete(delete_recipe))
        .route("/api/lineups", get(list_lineups)).route("/api/lineups/{id}", axum::routing::put(put_lineup).delete(delete_lineup))
}
fn bad(message: &str) -> Response { error_response(StatusCode::BAD_REQUEST, "invalid_request", message, None) }
fn allowed(state: &AppState, req: &Request, grant: &'static str) -> Option<Response> { require_grant(state, trusted_of(req).as_ref(), grant) }
/// The saved list, or the item just kept, or the reason it was not.
fn kept<T: Item>(shelf: &Shelf<T>, item: T) -> Response {
    match shelf.put(item.clone()) { Ok(()) => Json(item).into_response(), Err(reason) => error_response(StatusCode::UNPROCESSABLE_ENTITY, "not_saved", &reason, None) }
}
fn removed<T: Item>(shelf: &Shelf<T>, id: &str) -> Response {
    match shelf.remove(id) {
        Ok(true) => Json(json!({ "ok": true })).into_response(),
        Ok(false) => error_response(StatusCode::NOT_FOUND, "not_found", "It was already deleted", None),
        Err(reason) => error_response(StatusCode::UNPROCESSABLE_ENTITY, "not_saved", &reason, None),
    }
}
fn missing() -> Response { error_response(StatusCode::NOT_FOUND, "unsupported", "Orchestration is not wired on this server", None) }

async fn list_recipes(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = allowed(&state, &req, "chat.read") { return refusal; }
    state.orchestration().map_or_else(missing, |service| Json(service.recipes().list()).into_response())
}
/// A recipe put back after a delete, or one written by a client; an agent's own goes through the person's card instead.
async fn put_recipe(State(state): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    if let Some(refusal) = allowed(&state, &req, "boards.manage") { return refusal; }
    let body = match object_body(req, 1024 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(service) = state.orchestration() else { return missing() };
    let Ok(sent) = serde_json::from_value::<Recipe>(body) else { return bad("A recipe needs id, title, tasks and maxParallel") };
    match Recipe::new(&sent.title, sent.tasks, sent.max_parallel) {
        Ok(recipe) if recipe.id == id => kept(service.recipes(), recipe),
        Ok(recipe) => bad(&format!("This title's id is {}", recipe.id)),
        Err(error) => bad(&error.message),
    }
}
async fn delete_recipe(State(state): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    if let Some(refusal) = allowed(&state, &req, "boards.manage") { return refusal; }
    state.orchestration().map_or_else(missing, |service| removed(service.recipes(), &id))
}
async fn list_lineups(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = allowed(&state, &req, "chat.read") { return refusal; }
    state.orchestration().map_or_else(missing, |service| Json(service.lineups().list()).into_response())
}
async fn put_lineup(State(state): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    if let Some(refusal) = allowed(&state, &req, "boards.manage") { return refusal; }
    let body = match object_body(req, 64 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(service) = state.orchestration() else { return missing() };
    let Ok(mut lineup) = serde_json::from_value::<Lineup>(body) else { return bad("A lineup needs a name and its agents") };
    lineup.name = lineup.name.trim().into();
    lineup.id = awui_orchestrate::roles::agent_slug(&lineup.name);
    let long = |text: &Option<String>, max: usize| text.as_ref().is_some_and(|text| text.is_empty() || text.len() > max);
    if lineup.id.is_empty() || lineup.name.chars().count() > 64 { return bad("A lineup needs a name of 1-64 characters with a letter in it"); }
    if lineup.id != id { return bad(&format!("This name's id is {}", lineup.id)); }
    if lineup.agents.is_empty() || lineup.agents.len() > MAX_LINEUP_AGENTS || lineup.agents.iter().any(|agent| agent.bot_id.is_empty() || agent.bot_id.len() > 128 || long(&agent.model, 512) || long(&agent.thinking_level, 64)) { return bad("A lineup names 1-64 agents, each with its model and level"); }
    kept(service.lineups(), lineup)
}
async fn delete_lineup(State(state): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    if let Some(refusal) = allowed(&state, &req, "boards.manage") { return refusal; }
    state.orchestration().map_or_else(missing, |service| removed(service.lineups(), &id))
}
