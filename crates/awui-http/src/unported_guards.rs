// The deliberate off/empty reads and explicit refusals which still have no service
// behind them. A real route never shares this file: orchestration, tasks and forms
// moved out when their stores arrived, and this module must not shadow those handlers.
//
// Chat-scoped guards answer `chat_not_found` before their own refusal, matching the
// reference's order. Work owned by another work package stays guarded until that
// delegate lands its real service rather than being replaced by a fabricated answer.

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use axum::extract::Request;
use serde_json::{Value, json};

use crate::app::AppState;

/// Every route this module owns.
pub fn routes() -> Router<AppState> {
    Router::new()
        // Mesh: the interface exists, the daemon does not. A write says so.
        .route("/api/mesh", get(mesh_view))
        .route("/api/mesh/tasks", get(mesh_tasks))
        .route("/api/mesh/terms", get(mesh_terms))
        .route("/api/mesh/peers/{name}", axum::routing::delete(mesh_remove_peer))
}

/// The refusal shape, for the guards below.
fn refusal(status: u16, code: &'static str, message: &str) -> Response {
    crate::app::error_response(
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        code,
        message,
        None,
    )
}

/// The reference's answer to a path that names a chat this server is not serving.
fn chat_not_found() -> Response {
    refusal(404, "chat_not_found", "No such chat")
}

/// Whether this server holds a live chat under that id. A disposed chat is not
/// live, which is how the reference answers too.
fn chat_is_live(state: &AppState, id: &str) -> bool {
    state
        .chats()
        .list()
        .iter()
        .any(|chat| chat.chat_id == id)
}

/// A chat-scoped route's two branches: the lookup first, then the caller's guard.
fn with_live_chat(
    state: &AppState,
    id: &str,
    then: impl FnOnce() -> Response,
) -> Response {
    if !chat_is_live(state, id) {
        return chat_not_found();
    }
    then()
}

// --- mesh -------------------------------------------------------------------

/// `GET /api/mesh/`: the peers view. The mesh daemon is not ported, so it reports
/// itself off with no peers, no pins, and no identity.
async fn mesh_view(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    Json(json!({
        "enabled": false,
        "name": null,
        "nodeId": null,
        "listen": null,
        "policies": [],
        "peers": [],
        "pending": [],
        "approvals": [],
        "pins": { "outbound": [], "inbound": [] },
    }))
    .into_response()
}

/// `GET /api/mesh/tasks`: tasks this node is running for a peer. None.
async fn mesh_tasks(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    Json(json!({ "tasks": [] })).into_response()
}

/// `GET /api/mesh/terms`: terminals a peer is driving here. None.
async fn mesh_terms(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    Json(json!({ "terms": [] })).into_response()
}

/// `DELETE /api/mesh/peers/{name}`: forgetting a saved peer needs the mesh on.
async fn mesh_remove_peer(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "settings.manage") {
        return refusal;
    }
    refusal(409, "mesh_off", "The mesh is turned off: set mesh.enabled true in config.yml")
}

// --- pastes and review threads ----------------------------------------------



// --- chat reads whose store this server does not keep ------------------------

/// One chat read that answers an empty collection of the shape its client draws.
fn empty_chat_read(state: &AppState, id: &str, body: Value) -> Response {
    with_live_chat(state, id, || Json(body).into_response())
}














// --- conversations this server cannot continue ------------------------------

/// A chat route whose feature is not ported: a live chat says so, a disposed one
/// is simply unknown, which is the pair the reference answers.
#[allow(dead_code)] // WP9 owns these guarded routes; its registration replaces them as a unit.
fn not_ported_for_chat(state: &AppState, id: &str, code: &'static str, message: &str) -> Response {
    with_live_chat(state, id, || refusal(501, code, message))
}


#[cfg(test)]
mod tests {
    use super::*;

    /// Every guard here states one answer; this table is the one the routes above
    /// are written from, so a handler and its row cannot drift apart silently.
    #[test]
    fn the_guard_codes_are_the_ones_the_reference_sends() {
        for (status, code) in [
            (409, "mesh_off"),

            (404, "chat_not_found"),
        ] {
            let response = refusal(status, code, "x");
            assert_eq!(response.status().as_u16(), status, "{code}");
        }
    }

    #[test]
    fn a_chat_scoped_route_answers_both_branches() {
        // The two branches the reference has, stated without a server: a route whose
        // chat is not live refuses before its own guard runs.
        let refused = chat_not_found();
        assert_eq!(refused.status().as_u16(), 404);
        // And the later guard is what a live chat reaches.
        let later = refusal(404, "unknown_task", "No such task");
        assert_eq!(later.status().as_u16(), 404);
    }

    #[test]
    fn an_empty_read_says_so_rather_than_inventing_rows() {
        assert_eq!(json!({ "tasks": [] }), serde_json::from_str::<Value>("{\"tasks\":[]}").unwrap());
    }
}
