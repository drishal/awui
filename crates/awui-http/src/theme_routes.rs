//! Theme library HTTP: plain reads for every session, mutations behind settings.manage.
//! The core library checks every id and scheme before this layer serializes or writes.
use axum::Router;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use serde_json::json;

use crate::app::{AppState, error_response, object_body, require_grant, trusted_of};

fn library(state: &AppState) -> awui_core::theme_library::ThemeLibrary {
    awui_core::theme_library::ThemeLibrary::new(state.config().config_dir.as_ref().map(|dir|dir.join(awui_core::user_config::THEMES_DIR)))
}
fn refusal(error: awui_core::theme_library::LibraryError) -> Response {
    error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),error.code,&error.message,None)
}

async fn list(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state,trusted_of(&req).as_ref(),"chat.read") { return refusal }
    let library=library(&state);let mut themes=Vec::new();
    if let Some(file)=library.file_entry(&state.config().theme_file,state.config().theme_file_explicit){themes.push(file)}
    themes.extend(library.list());
    let selected=state.user_config().and_then(|read|read.config.theme_scheme);
    Json(json!({"themes":themes,"selected":selected,"writable":library.writable(),"max":awui_core::theme_library::MAX_THEMES})).into_response()
}

async fn create(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"settings.manage"){return refusal}
    let body=match object_body(req,65536+4096).await{Ok(body)=>body,Err(response)=>return response};
    match library(&state).create(&body){Ok(theme)=>(StatusCode::CREATED,Json(theme)).into_response(),Err(error)=>refusal(error)}
}
async fn update(State(state): State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"settings.manage"){return refusal}
    let body=match object_body(req,16*1024).await{Ok(body)=>body,Err(response)=>return response};
    match library(&state).update(&id,&body){Ok(theme)=>Json(theme).into_response(),Err(error)=>refusal(error)}
}
async fn remove(State(state): State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"settings.manage"){return refusal}
    match library(&state).remove(&id){Ok(body)=>Json(body).into_response(),Err(error)=>refusal(error)}
}
async fn export(State(state): State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal}
    match library(&state).read(&id){Ok(text)=>{
        let mut response=text.into_response();response.headers_mut().insert(header::CONTENT_TYPE,HeaderValue::from_static("text/yaml; charset=utf-8"));
        if let Ok(name)=HeaderValue::from_str(&format!("attachment; filename=\"{id}.yml\"")){response.headers_mut().insert(header::CONTENT_DISPOSITION,name);}
        response.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS,HeaderValue::from_static("nosniff"));response
    },Err(error)=>refusal(error)}
}

/// One merge point keeps edits to app.rs small while the library owns the rest.
pub fn routes()->Router<AppState>{
    Router::new().route("/api/themes",get(list).post(create)).route("/api/themes/{id}/file",get(export)).route("/api/themes/{id}",axum::routing::put(update).delete(remove))
}
