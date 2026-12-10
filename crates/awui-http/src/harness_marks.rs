//! Uploaded ACP harness icons (`src/server/harness-marks.ts`). Bytes, not the
//! declared content type, prove a stored image; ids keep the file inside its folder.
use std::path::Path;

use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::app::{AppState, error_response, object_body, require_grant, trusted_of};

const MAX_BYTES: usize = 64 * 1024;
const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// One id is also one file name, so neither route can name another path.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The signature and IHDR's dimensions; no decoder or untrusted metadata is needed.
fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 33 || bytes[..8] != SIGNATURE || bytes[8..12] != 13u32.to_be_bytes() || &bytes[12..16] != b"IHDR" { return None; }
    Some((u32::from_be_bytes(bytes[16..20].try_into().ok()?), u32::from_be_bytes(bytes[20..24].try_into().ok()?)))
}

fn read(root: &Path, id: &str) -> Option<Vec<u8>> {
    if !valid_id(id) { return None; }
    let bytes = std::fs::read(root.join("harness-marks").join(format!("{id}.png"))).ok()?;
    (bytes.len() <= MAX_BYTES && dimensions(&bytes) == Some((64, 64))).then_some(bytes)
}

/// Only config.yml's ACP entries may own a mark. Values in its env never leave this check.
fn saved_agent(state: &AppState, id: &str) -> Result<(), Response> {
    if !valid_id(id) { return Err(error_response(StatusCode::BAD_REQUEST, "bad_mark_id", "A harness id is a slug: lowercase letters, digits, or '-', at most 32 characters", None)); }
    let Some(config) = state.user_config() else { return Err(error_response(StatusCode::NOT_FOUND, "no_settings", "Settings are not available on this server", None)); };
    if config.config.acp_agents.iter().any(|agent| agent.id == id) { return Ok(()); }
    Err(error_response(StatusCode::NOT_FOUND, "unknown_acp_agent", &format!("config.yml has no ACP agent \"{id}\""), None))
}

fn version(bytes: &[u8]) -> String { Sha256::digest(bytes).iter().take(6).map(|b| format!("{b:02x}")).collect::<String>() }

/// Bootstrap and the harness list carry a revision, so a replaced icon refreshes its URL.
pub fn icon_url(root: &Path, id: &str) -> Option<String> { read(root, id).map(|bytes| format!("/api/harness-marks/{id}.png?v={}", version(&bytes))) }

async fn image(State(state): State<AppState>, UrlPath(file): UrlPath<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") { return refusal; }
    let Some(id) = file.strip_suffix(".png") else { return missing(); };
    match read(&state.config().state_dir, id) {
        Some(bytes) => {
            let mut response = bytes.into_response();
            response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
            response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
            response.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            response
        }
        None => missing(),
    }
}

fn missing() -> Response { error_response(StatusCode::NOT_FOUND, "no_mark", "No icon is stored for that harness", None) }

async fn upload(State(state): State<AppState>, UrlPath(id): UrlPath<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") { return refusal; }
    if let Err(response) = saved_agent(&state, &id) { return response; }
    let bounded = crate::app::read_limited(req, MAX_BYTES).await;
    let body = match bounded { Ok(body) => body, Err(response) => return response };
    if body.oversized || body.bytes.is_empty() { return error_response(StatusCode::BAD_REQUEST, "bad_mark", "An icon is at most 64 KiB", None); }
    let Some((width, height)) = dimensions(&body.bytes) else { return error_response(StatusCode::BAD_REQUEST, "bad_mark", "An icon must be a PNG", None); };
    if (width, height) != (64, 64) { return error_response(StatusCode::BAD_REQUEST, "bad_mark", &format!("An icon must be 64x64, not {width}x{height}"), None); }
    let dir = state.config().state_dir.join("harness-marks");
    if let Err(error) = std::fs::create_dir_all(&dir) { return store_failed(&error.to_string()); }
    awui_core::state::set_dir_private(&dir).await;
    let target = dir.join(format!("{id}.png"));
    let temp = dir.join(format!(".{id}.{}.tmp", std::process::id()));
    if let Err(error) = awui_core::state::write_private(&temp, &body.bytes).await { return store_failed(&error.to_string()); }
    if let Err(error) = std::fs::rename(&temp, &target) { let _ = std::fs::remove_file(&temp); return store_failed(&error.to_string()); }
    Json(json!({"icon":format!("/api/harness-marks/{id}.png?v={}",version(&body.bytes))})).into_response()
}

fn store_failed(message: &str) -> Response { error_response(StatusCode::INTERNAL_SERVER_ERROR, "mark_store_failed", message, None) }

async fn remove(State(state): State<AppState>, UrlPath(id): UrlPath<String>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") { return refusal; }
    if let Err(response) = saved_agent(&state, &id) { return response; }
    if valid_id(&id) { let _ = std::fs::remove_file(state.config().state_dir.join("harness-marks").join(format!("{id}.png"))); }
    Json(json!({"icon":null})).into_response()
}

/// One registration replaces the two read-only stubs in the monolithic router.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/harness-marks/{file}", get(image))
        .route("/api/settings/harness-marks/{id}", put(upload).delete(remove))
}

/// ACP's Test starts a separate bounded probe process, never mounts a second writer.
async fn acp_test(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "settings.manage") { return refusal; }
    let body = match object_body(req, 8 * 1024).await { Ok(body) => body, Err(response) => return response };
    let Some(object) = body.as_object().filter(|object| object.keys().all(|key| key == "id")) else { return error_response(StatusCode::BAD_REQUEST, "invalid_request", "Only id is accepted", None); };
    let Some(id) = object.get("id").and_then(serde_json::Value::as_str).map(str::trim).filter(|id| !id.is_empty() && id.len() <= 64) else { return error_response(StatusCode::BAD_REQUEST, "invalid_request", "id: 1-64 characters are required", None); };
    let Some(config) = state.user_config() else { return error_response(StatusCode::NOT_FOUND, "no_settings", "Settings are not available on this server", None); };
    let Some(agent) = config.config.acp_agents.iter().find(|agent| agent.id == id).cloned() else { return error_response(StatusCode::NOT_FOUND, "unknown_acp_agent", &format!("config.yml has no ACP agent \"{id}\""), None); };
    let adapter = awui_harness::acp::AcpAdapter::from_agent(&agent, &state.config().home, &state.config().state_dir);
    match adapter.probe_agent(&state.config().home).await {
        Ok((probe,ready,needs_sign_in)) => {
            let mut warnings=Vec::new();
            if probe.protocol_version.is_some_and(|version|version!=1.0){warnings.push(format!("It speaks ACP protocol {}; awui expects 1.",probe.protocol_version.unwrap_or_default()))}
            if agent.auth_method.as_ref().is_some_and(|method|!probe.auth_methods.contains(method)){warnings.push(format!("config.yml names the auth method \"{}\", which this agent does not offer.",agent.auth_method.unwrap_or_default()))}
            Json(json!({
                "agentName":probe.agent_name,"version":probe.version,"resume":probe.load_session||probe.resume_session,
                "replay":probe.load_session,"images":probe.image,"mcpHttp":probe.mcp_http,"authMethods":probe.auth_methods,
                "warnings":warnings,"ready":ready,"needsSignIn":needs_sign_in,"signInMethods":probe.sign_in_methods.into_iter().map(|(id,name)|json!({"id":id,"name":name})).collect::<Vec<_>>()
            })).into_response()
        },
        Err(error) => error_response(StatusCode::BAD_GATEWAY, "acp_handshake_failed", &error.chars().take(500).collect::<String>(), None),
    }
}

/// The probe route is registered beside mark storage, not as a fallback refusal.
pub fn acp_routes() -> Router<AppState> { Router::new().route("/api/settings/acp/test", axum::routing::post(acp_test)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_64_pixel_png_is_accepted() {
        let mut png = SIGNATURE.to_vec();
        png.extend_from_slice(&13u32.to_be_bytes()); png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&64u32.to_be_bytes()); png.extend_from_slice(&64u32.to_be_bytes()); png.extend_from_slice(&[0; 9]);
        assert_eq!(dimensions(&png), Some((64, 64))); png[20] = 1; assert_ne!(dimensions(&png), Some((64, 64)));
    }
}
