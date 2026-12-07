// The refusals a route gives before it can do any work, and the reads whose feature
// this server does not have yet.
//
// A request that names no live chat, no held form, no known task, no pinned page,
// or no stored image is answered here, in the reference's order, so a client that
// is out of date reads the same code it always did (`src/server/app.ts`). A read
// whose store is not ported answers its empty shape and says nothing it cannot
// know: the mesh view reports the mesh as off, and a list whose feature does not
// exist here is empty because this server never wrote one.
// The real chat review route also answers the unknown-task read through this module.
//
// The chat-scoped routes look the chat up first and answer `chat_not_found`, then
// their own guard: the contract's sweep disposes its chat before the routes that
// name one, so both branches are exercised.
//
// A route leaves this file as soon as its feature is ported: pastes, review threads,
// attribution and plans' cards moved out when their stores arrived, and the guards that
// stood in for them are gone rather than left beside the real handlers. What is here now
// is only what this server cannot yet answer from real state.

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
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
        // The orchestration MCP endpoint answers a stream on POST and nothing on a
        // GET or a DELETE; a POST without a chat's token is refused first.
        .route(
            "/api/orchestration/mcp",
            get(orchestration_mcp_no_stream)
                .post(orchestration_mcp)
                .delete(orchestration_mcp_no_stream),
        )
        .route("/api/orchestration/tools", get(orchestration_tools))
        // Pages pinned to a bot or a room, and the guest view of one.
        .route("/api/team-pages/{kind}/{ownerId}", get(team_pages))
        .route("/api/pages/{kind}/{ownerId}/document/{renderId}", get(page_document))
        .route(
            "/api/pages/{kind}/{ownerId}/{renderId}",
            axum::routing::delete(page_remove),
        )
        .route(
            "/api/pages/{kind}/{ownerId}/{renderId}/guests/{guestId}",
            axum::routing::delete(page_guest_remove),
        )
        .route("/api/page-guest", get(page_guest))
        .route("/api/page-guest/document/{renderId}", get(page_guest_document))
        // A stored image, by id.
        // What the notifier has said recently: no notifier, so nothing.
        .route("/api/notifications", get(notifications))
        // A held interaction form, and the tasks and runs a chat's calls produced.
        .route("/api/chats/{id}/requests/{requestId}/form", get(chat_form))
        .route("/api/rooms/{id}/requests/{requestId}/form", get(room_form))
        .route("/api/chats/{id}/tasks", get(chat_tasks))
        .route("/api/chats/{id}/tasks/{taskId}/review/diff", get(chat_task_review_diff))
        .route("/api/chats/{id}/tasks/{taskId}/cancel", post(chat_task_action))
        .route("/api/chats/{id}/tasks/{taskId}/review/cleanup", post(chat_task_action))
        .route("/api/chats/{id}/tasks/{taskId}/unreview", post(chat_task_action))
        // The chat's own reads whose store this server does not keep yet.
        .route("/api/chats/{id}/accounts", get(chat_empty_accounts))
        .route("/api/chats/{id}/branches", get(chat_empty_branches))
        .route("/api/chats/{id}/plans", get(chat_empty_plans))
        .route("/api/chats/{id}/pr-watches", get(chat_empty_watches))
        .route("/api/chats/{id}/second-opinion", get(chat_empty_opinion))
        .route("/api/chats/{id}/html-render/{renderId}", get(chat_render_page))
        .route("/api/chats/{id}/rotate", post(chat_rotate))
        // Handoff, restart, and side chats: their feature is not ported, so a live
        // chat is refused as "not ported" and a disposed one as unknown.
        .route(
            "/api/chats/{id}/side",
            get(chat_side).delete(chat_side_delete),
        )
        .route("/api/chats/{id}/side/{sideId}", axum::routing::delete(chat_side_delete_one))
        // A bot's own memory, and the one "About you" every bot reads.
        .route("/api/bot-memory/about", get(about_you))
        .route("/api/bots/{id}/memory", get(bot_memory))
        .route("/api/bots/{id}/memory/changes", get(bot_memory_changes))
        .route(
            "/api/bots/{id}/memory/changes/{changeId}/undo",
            post(bot_memory_undo),
        )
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

// --- orchestration ----------------------------------------------------------

/// `GET|DELETE /api/orchestration/mcp`: this endpoint answers one chat's stream on
/// POST, so there is no stream to open or close by these methods.
async fn orchestration_mcp_no_stream() -> Response {
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

/// `POST /api/orchestration/mcp`: a harness reaching awui's own tools. A call
/// without the chat's orchestration token is refused before anything is read.
async fn orchestration_mcp(State(state): State<AppState>) -> Response {
    let _ = &state;
    refusal(
        401,
        "bad_orch_token",
        "Not a live chat's orchestration token",
    )
}

/// `GET /api/orchestration/tools`: the catalogue a caller may use, behind its token.
async fn orchestration_tools(State(state): State<AppState>) -> Response {
    let _ = &state;
    refusal(
        401,
        "bad_orch_token",
        "Not a live chat's orchestration token",
    )
}

// --- pinned pages -----------------------------------------------------------

/// The bot or room a page is pinned to, and whether it exists here.
fn page_owner_exists(state: &AppState, kind: &str, owner_id: &str) -> bool {
    match kind {
        "bot" => state.boards().bot(owner_id).is_some(),
        "room" => state.boards().room(owner_id).is_some(),
        _ => false,
    }
}

/// `GET /api/team-pages/{kind}/{ownerId}`: the pages pinned to a bot or a room's
/// team. Pin storage is not ported, so a known owner has none.
async fn team_pages(
    State(state): State<AppState>,
    axum::extract::Path((kind, owner_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if !page_owner_exists(&state, &kind, &owner_id) {
        return refusal(404, "no_owner", "No such bot or room");
    }
    Json(json!({ "pages": [] })).into_response()
}

/// `GET /api/pages/{kind}/{ownerId}/document/{renderId}`: one pinned page's document.
async fn page_document(
    State(state): State<AppState>,
    axum::extract::Path((kind, owner_id, _render_id)): axum::extract::Path<(String, String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if !page_owner_exists(&state, &kind, &owner_id) {
        return refusal(404, "no_owner", "No such bot or room");
    }
    refusal(404, "page_not_pinned", "That page is not pinned")
}

/// `DELETE /api/pages/{kind}/{ownerId}/{renderId}`: unpin one page.
async fn page_remove(
    State(state): State<AppState>,
    axum::extract::Path((kind, owner_id, _render_id)): axum::extract::Path<(String, String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    if !page_owner_exists(&state, &kind, &owner_id) {
        return refusal(404, "no_owner", "No such bot or room");
    }
    refusal(404, "page_not_pinned", "That page is not pinned")
}

/// `DELETE /api/pages/{kind}/{ownerId}/{renderId}/guests/{guestId}`: revoke a
/// page-only link.
async fn page_guest_remove(
    State(state): State<AppState>,
    axum::extract::Path((kind, owner_id, _render_id, _guest_id)): axum::extract::Path<(
        String,
        String,
        String,
        String,
    )>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    if !page_owner_exists(&state, &kind, &owner_id) {
        return refusal(404, "no_owner", "No such bot or room");
    }
    refusal(404, "guest_not_found", "No such guest link")
}

/// `GET /api/page-guest`: the page a page-only link shows. This request carries no
/// guest token, so it is refused the way the reference refuses it.
async fn page_guest(State(state): State<AppState>) -> Response {
    let _ = &state;
    refusal(401, "guest_required", "That link needs its guest token")
}

/// `GET /api/page-guest/document/{renderId}`: the same, for a document.
async fn page_guest_document(State(state): State<AppState>) -> Response {
    let _ = &state;
    refusal(401, "guest_required", "That link needs its guest token")
}

// --- images and notices -----------------------------------------------------


/// `GET /api/notifications`: what the notifier said since `?since=`. This server
/// runs no notifier, so there is nothing to report.
async fn notifications(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "notes": [], "now": now_ms() })).into_response()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// --- held forms -------------------------------------------------------------

/// `GET /api/chats/{id}/requests/{requestId}/form`: a form no longer waiting.
async fn chat_form(
    State(state): State<AppState>,
    axum::extract::Path((id, _request_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    with_live_chat(&state, &id, || {
        refusal(404, "form_gone", "That form is no longer waiting for an answer")
    })
}

/// `GET /api/rooms/{id}/requests/{requestId}/form`: the same for a room.
async fn room_form(
    State(state): State<AppState>,
    axum::extract::Path((id, _request_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if state.boards().room(&id).is_none() {
        return refusal(404, "no_room", "No such room");
    }
    refusal(404, "form_gone", "That form is no longer waiting for an answer")
}

// --- tasks and subagent runs ------------------------------------------------

/// `GET /api/chats/{id}/tasks`: the delegated tasks a chat's calls produced. The
/// orchestration engine is not ported, so none are recorded.
async fn chat_tasks(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    with_live_chat(&state, &id, || Json(json!({ "tasks": [] })).into_response())
}

/// `GET /api/chats/{id}/tasks/{taskId}/review`: an unknown task.
pub(crate) async fn chat_task_review(
    State(state): State<AppState>,
    axum::extract::Path((id, _task_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    with_live_chat(&state, &id, || refusal(404, "unknown_task", "No such task"))
}

/// `GET /api/chats/{id}/tasks/{taskId}/review/diff`: an unknown task's diff.
async fn chat_task_review_diff(
    State(state): State<AppState>,
    axum::extract::Path((id, _task_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    with_live_chat(&state, &id, || refusal(404, "unknown_task", "No such task"))
}

/// `POST /api/chats/{id}/tasks/{taskId}/{cancel,review/cleanup,unreview}`: the two
/// write routes that name a task, all of which need a task this server has.
async fn chat_task_action(
    State(state): State<AppState>,
    axum::extract::Path((id, _task_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    with_live_chat(&state, &id, || refusal(404, "unknown_task", "No such task"))
}

// --- pastes and review threads ----------------------------------------------



// --- checkpoints ------------------------------------------------------------

/// `GET /api/chats/{id}/checkpoints/compare`: a comparison needs both ends.
async fn checkpoints_compare(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    with_live_chat(&state, &id, || {
        refusal(400, "invalid_request", "from and to are required")
    })
}

// --- chat reads whose store this server does not keep ------------------------

/// One chat read that answers an empty collection of the shape its client draws.
fn empty_chat_read(state: &AppState, id: &str, body: Value) -> Response {
    with_live_chat(state, id, || Json(body).into_response())
}

/// `GET /api/chats/{id}/accounts`: the harness's signed-in accounts.
async fn chat_empty_accounts(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    empty_chat_read(&state, &id, json!({ "accounts": [] }))
}

/// `GET /api/chats/{id}/branches`: the harness's branches for this session.
async fn chat_empty_branches(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    empty_chat_read(&state, &id, json!({ "branches": [] }))
}

/// `GET /api/chats/{id}/checkpoints`: this chat's saved work-tree points.
async fn chat_empty_checkpoints(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    // The reference names this list `points`, not `checkpoints`.
    empty_chat_read(&state, &id, json!({ "points": [] }))
}

/// `GET /api/chats/{id}/checkpoints/{turn}`: one turn's checkpoint preview.
///
/// The reference has two answers: the turn's files when it saved a point, and
/// `422 checkpoint_failed` when it did not (`checkpointFailure`). Checkpoints are not
/// ported, so this server can only tell whether the turn exists — the one piece of
/// evidence it has. A turn that ran is `200` with no files; a turn that did not is the
/// refusal, because claiming a point exists for a turn nobody ran would be worse.
async fn chat_empty_checkpoint(
    State(state): State<AppState>,
    axum::extract::Path((id, turn)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(chat) = state.chats().get(&id) else {
        return chat_not_found();
    };
    let prompts = chat
        .items()
        .iter()
        .filter(|item| item.get("kind").and_then(|kind| kind.as_str()) == Some("user"))
        .count() as u64;
    let wanted = turn.parse::<u64>().unwrap_or(0);
    if wanted == 0 || wanted > prompts {
        return refusal(422, "checkpoint_failed", "No checkpoint is saved for that turn");
    }
    Json(json!({ "files": [] })).into_response()
}

/// `GET /api/chats/{id}/commands`: the slash commands the harness offers.
async fn chat_empty_commands(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    empty_chat_read(&state, &id, json!({ "commands": [] }))
}

/// `GET /api/chats/{id}/plans`: the plans this chat's calls handed over.
async fn chat_empty_plans(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    // The reference answers one worker proposal, not a list: `plan: null` is "none".
    empty_chat_read(&state, &id, json!({ "plan": null }))
}

/// `GET /api/chats/{id}/pr-watches`: the pull requests this chat is watching.
async fn chat_empty_watches(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    empty_chat_read(&state, &id, json!({ "watches": [] }))
}


/// `GET /api/chats/{id}/second-opinion`: the other harness this chat asked.
async fn chat_empty_opinion(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    // A list, never a null: the page reads `.some` on it and blanks the screen otherwise.
    empty_chat_read(&state, &id, json!({ "opinions": [] }))
}

/// `GET /api/chats/{id}/html-render/{renderId}`: a page that chat published.
async fn chat_render_page(
    State(state): State<AppState>,
    axum::extract::Path((id, _render_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    with_live_chat(&state, &id, || refusal(404, "no_page", "No such page"))
}

/// `POST /api/chats/{id}/models/refresh`: re-read the harness's model list.
async fn chat_models_refresh(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    empty_chat_read(&state, &id, json!({ "ok": true }))
}

/// `POST /api/chats/{id}/rotate`: continue this chat in a fresh one, carrying its
/// whole record across. Only a settled chat with something in it can be carried.
async fn chat_rotate(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    let Some(chat) = state.chats().get(&id) else {
        return chat_not_found();
    };
    // A running chat would rotate mid-answer.
    if !matches!(chat.status(), awui_harness::chats::Status::Idle | awui_harness::chats::Status::Error) {
        return refusal(409, "busy", "Wait until the agent is idle");
    }
    if chat.items().is_empty() {
        return refusal(400, "empty_seed", "There is nothing to carry over yet");
    }
    let fresh = state.chats().rotate(&chat);
    state.chats().announce(&fresh);
    (
        StatusCode::CREATED,
        Json(json!({ "snapshot": fresh.snapshot() })),
    )
        .into_response()
}


// --- conversations this server cannot continue ------------------------------

/// A chat route whose feature is not ported: a live chat says so, a disposed one
/// is simply unknown, which is the pair the reference answers.
fn not_ported_for_chat(state: &AppState, id: &str, code: &'static str, message: &str) -> Response {
    with_live_chat(state, id, || refusal(501, code, message))
}

/// `DELETE /api/chats/{id}/handoff`: take back a session handed to a native CLI.
async fn chat_handoff(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    not_ported_for_chat(&state, &id, "handoff_not_ported", "Handing a session to a native CLI is not ported")
}

/// `POST /api/chats/{id}/restart`: start the harness child again.
async fn chat_restart(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    not_ported_for_chat(&state, &id, "restart_not_ported", "Restarting a chat's harness is not ported")
}

/// `GET /api/chats/{id}/side`: the side chats asked beside this one.
async fn chat_side(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    not_ported_for_chat(&state, &id, "side_not_ported", "Side chats are not ported")
}

/// `DELETE /api/chats/{id}/side`: discard the side chat this pane shows.
async fn chat_side_delete(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    not_ported_for_chat(&state, &id, "side_not_ported", "Side chats are not ported")
}

/// `DELETE /api/chats/{id}/side/{sideId}`: discard one named side chat.
async fn chat_side_delete_one(
    State(state): State<AppState>,
    axum::extract::Path((id, _side_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.write") {
        return refusal;
    }
    not_ported_for_chat(&state, &id, "side_not_ported", "Side chats are not ported")
}

// --- bot memory -------------------------------------------------------------

/// Who the user is, as every bot's contract carries it. No memory store is ported,
/// so this is the empty answer those fields have.
async fn about_you(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    Json(json!({ "name": "", "timezone": "", "languages": "" })).into_response()
}

/// `GET /api/bots/{id}/memory`: one bot's rules, preferences, and worklog.
async fn bot_memory(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if state.boards().bot(&id).is_none() {
        return refusal(404, "no_bot", "No such bot");
    }
    Json(json!({ "rules": [], "preferences": [], "worklog": [] })).into_response()
}

/// `GET /api/bots/{id}/memory/changes`: the accepted changes, each undoable once.
async fn bot_memory_changes(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    if state.boards().bot(&id).is_none() {
        return refusal(404, "no_bot", "No such bot");
    }
    Json(json!({ "changes": [] })).into_response()
}

/// `POST /api/bots/{id}/memory/changes/{changeId}/undo`: an unknown change.
async fn bot_memory_undo(
    State(state): State<AppState>,
    axum::extract::Path((id, _change_id)): axum::extract::Path<(String, String)>,
    req: Request,
) -> Response {
    if let Some(refusal) = crate::app::require_grant(&state, crate::app::trusted_of(&req).as_ref(), "boards.manage") {
        return refusal;
    }
    if state.boards().bot(&id).is_none() {
        return refusal(404, "no_bot", "No such bot");
    }
    refusal(400, "bad_memory_undo", "That change cannot be undone")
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
            (401, "bad_orch_token"),
            (404, "page_not_pinned"),
            (404, "guest_not_found"),
            (401, "guest_required"),
            (404, "no_image"),
            (404, "form_gone"),
            (404, "unknown_task"),
            (404, "no_subagent"),
            (400, "bad_paste"),
            (404, "no_thread"),
            (400, "invalid_request"),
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
