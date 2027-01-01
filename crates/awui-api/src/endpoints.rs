//! HTTP endpoint construction, shared by native and browser transports. Credentials and
//! retries are deliberately excluded: transports own transport-specific state.
use crate::http::{ApiError, Method, RawReq, Req, path_segment};
use crate::work::{CompareRequest, RaceCleanupRequest, RaceWinnerRequest};
use crate::pr::{PrDraftRequest, PrRepairRequest, PrWatchRequest};
use crate::stack::{PrStackCreateRequest, PrStackMergeRequest};
use crate::types::{InteractionAnswer, PrCreateRequest, QueueState, ResumeOptions};
use serde_json::{Value, json};
pub fn health() -> Req { Req::get("/api/health") }
pub fn invites() -> Req { Req::get("/api/invites") }
pub fn create_invite(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/invites", body) }
pub fn revoke_invite(id: &str) -> Req { Req::delete(format!("/api/invites/{}", path_segment(id))) }
pub fn sessions() -> Req { Req::get("/api/sessions") }
/// Remote rows are opt-in so an older native client sees only its own sessions.
pub fn linked_sessions() -> Req { sessions().with_query("computers", "1") }

pub fn computers() -> Req { Req::get("/api/computers") }
pub fn computer(id: &str) -> Req { Req::get(format!("/api/computers/{}", path_segment(id))) }
pub fn patch_self(body: &crate::computers::SelfPatch) -> Result<Req, ApiError> { Req::json(Method::Patch, "/api/computers/self", body) }
pub fn open_pairing(body: &crate::computers::PairingRequest) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/computers/pairing", body) }
pub fn close_pairing() -> Req { Req::delete("/api/computers/pairing") }
pub fn link_computer(body: &crate::computers::LinkRequest) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/computers/link", body) }
pub fn patch_computer(id: &str, body: &crate::computers::ComputerPatch) -> Result<Req, ApiError> { Req::json(Method::Patch, format!("/api/computers/{}", path_segment(id)), body) }
pub fn revoke_computer(id: &str) -> Result<Req, ApiError> { Req::json(Method::Delete, format!("/api/computers/{}", path_segment(id)), &serde_json::json!({})) }
pub fn delete_computer(id: &str) -> Req { Req::delete(format!("/api/computers/{}/delete", path_segment(id))) }
pub fn computer_activity(id: &str) -> Req { Req::get(format!("/api/computers/{}/activity", path_segment(id))) }
pub fn nearby_computers() -> Req { Req::get("/api/computers/nearby") }
/// Ask a discovered computer for its four-word comparison, without trusting the advertisement.
pub fn request_nearby_link(fingerprint: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/computers/nearby/{}/link", crate::http::path_segment(fingerprint)), &serde_json::json!({})) }

pub fn approve_link_request(id: u64) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/computers/requests/{id}/approve"), &serde_json::json!({})) }
pub fn approve_terminal_request(id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/computers/requests/{}/approve", path_segment(id)), &json!({})) }
pub fn reject_link_request(id: u64) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/computers/requests/{id}/decline"), &serde_json::json!({})) }
pub fn decline_terminal_request(id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/computers/requests/{}/decline", path_segment(id)), &json!({})) }
pub fn computer_presence() -> Req { Req::get("/api/computers/presence") }
/// Read only the target's grant-filtered harness, project and catalogue data.
pub fn remote_catalog(computer: &str) -> Req { Req::get(format!("/api/computers/{}/catalog", path_segment(computer))) }
/// Start a chat on a linked computer (the start screen's "start on" target); the body is the link's `SessionOpenRequest`.
pub fn start_remote_chat(computer: &str, workspace: &str, body: &serde_json::Value) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/computers/{}/workspaces/{}/chats", path_segment(computer), path_segment(workspace)), body) }
pub fn open_remote_session(computer: &str, session: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/sessions/@{}/{}/open", path_segment(computer), path_segment(session)), &serde_json::json!({})) }
/// Continue this chat on a linked computer: the tree crosses as a verified bundle, the target opens its own session in the resulting worktree.
pub fn continue_on(chat_id: &str, computer: &str, body: &serde_json::Value) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/computers/{}/continue", path_segment(chat_id), path_segment(computer)), body)
}
/// Fetch the work a continued chat did there back as one ref; the local tree and index are never touched.
pub fn bring_back(chat_id: &str, body: &serde_json::Value) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/bring-back", path_segment(chat_id)), body)
}
/// Read prompts and replies from the live transcript or the harness's own file, never by starting a harness.
pub fn session_search(query: &str, harness_id: Option<&str>) -> Req {
    let req = Req::get("/api/sessions/search").with_query("q", query);
    match harness_id.filter(|id| !id.is_empty()) { Some(id) => req.with_query("harnessId", id), None => req }
}
/// Search the current project's tracked and untracked files with a literal, case-sensitive server query.
/// Explicit project consent: the server, not the client, runs the workspace's direnv allow.
pub fn direnv_allow(workspace_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/direnv-allow", path_segment(workspace_id)), &json!({}))
}
pub fn project_search(workspace_id: &str, query: &str, case_sensitive: bool) -> Req {
    Req::get(format!("/api/workspaces/{}/search", path_segment(workspace_id))).with_query("q", query).with_query("case", if case_sensitive { "1" } else { "0" })
}
/// The read-only last prompt and answer behind a sidebar hover card.
pub fn session_preview(harness_id: &str, workspace_id: &str, session_id: &str) -> Req {
    Req::get("/api/sessions/preview").with_query("harnessId", harness_id).with_query("workspaceId", workspace_id).with_query("sessionId", session_id)
}
pub fn bootstrap() -> Req { Req::get("/api/bootstrap") }

/// Read the server's saved Settings document; device-local switches are not in this route.
pub fn settings_get() -> Req { Req::get("/api/settings") }
/// Read only the server-filtered MCP inventory, including which harness can be configured to reach each server.
pub fn mcp_inventory() -> Req { Req::get("/api/mcp/inventory") }
/// Save only the keys a draft changed. Both servers use PUT, not PATCH, for this partial document.
pub fn settings_save(patch: &Value) -> Result<Req, ApiError> { Req::json(Method::Put, "/api/settings", patch) }
/// Run the saved tool-card backend once on a fixed example (never a tool's output).
pub fn transcribe_voice(query: &crate::TranscribeVoiceQuery, body: Vec<u8>) -> crate::RawReq {
    let mut params = vec![("mime".into(), query.mime.clone())];
    if let Some(duration) = query.duration_ms {
        params.push(("durationMs".into(), duration.to_string()));
    }
    if let Some(language) = &query.language {
        params.push(("language".into(), language.clone()));
    }
    crate::RawReq {
        method: Method::Post, path: "/api/voice/transcribe".into(), query: params,
        content_type: query.mime.clone(), body,
    }
}

pub fn speak_voice(text: &str, format: Option<crate::SpeakFormat>) -> Result<Req, ApiError> {
    let mut body = json!({ "text": text });
    if let Some(format) = format { body["format"] = json!(format.as_str()); }
    Req::json(Method::Post, "/api/voice/speak", &body)
}

pub fn normalizer_test() -> Result<Req, ApiError> { Req::json(Method::Post, "/api/settings/normalizer/test", &json!({})) }
/// Ask one harness again now (Settings → Agents' Check again): POST, no body.
pub fn harness_check(harness_id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/harnesses/{}/check", path_segment(harness_id)), &json!({})) }
/// The first-run setup: what each agent still needs. `fresh` asks the agents themselves whether they are signed in.
pub fn setup(fresh: bool) -> Req { Req::get(if fresh { "/api/setup?fresh=1" } else { "/api/setup" }) }
/// Setup was finished (`completed`), passed over (`skipped`), or is wanted again (`pending`).
pub fn setup_save(status: &str) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/setup", &json!({ "status": status })) }
/// Start an agent's own login on the server's computer, or give up on one that waits.
pub fn setup_sign_in(harness_id: &str, start: bool) -> Result<Req, ApiError> {
    Req::json(if start { Method::Post } else { Method::Delete }, format!("/api/setup/agents/{}/sign-in", path_segment(harness_id)), &json!({}))
}
/// The Awui harness's isolated provider settings; keys are redacted to a flag by the server.
pub fn awui_settings_get() -> Req { Req::get("/api/awui/settings") }
/// Replace the Awui providers and, when present, apply the share-login toggle.
pub fn awui_settings_save(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Put, "/api/awui/settings", body) }
/// Scores and prices for the Compare chart; empty while config.yml's `model_scores` is off.
pub fn model_scores() -> Req { Req::get("/api/model-scores") }
/// The Add an ACP agent dialog's registry feed.
pub fn acp_registry() -> Req { Req::get("/api/settings/acp/registry") }
/// Which static command names this machine can run, for the known-agent picker.
pub fn acp_detect(commands: &[String]) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/settings/acp/detect", &json!({ "commands": commands })) }
/// One saved ACP agent's handshake probe, by id.
pub fn acp_test(id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/settings/acp/test", &json!({ "id": id })) }
pub fn theme() -> Req { Req::get("/api/theme") }
/// The read-only base16/base24 library, shared with the web's theme chooser.
pub fn themes() -> Req { Req::get("/api/themes") }
/// POST an uploaded `.yml` (ThemeLibrary's Upload; `id` only for Undo's restore under the same id).
pub fn theme_create_yaml(yaml: &str, id: Option<&str>) -> Result<Req, ApiError> {
    let mut body = json!({ "yaml": yaml });
    if let Some(id) = id { body["id"] = json!(id); }
    Req::json(Method::Post, "/api/themes", &body)
}
/// POST a scheme the caller built (Duplicate's copy; `id` only for Undo's restore under the same id).
pub fn theme_create_scheme(scheme: &crate::theme_list::ThemeSchemeInput, id: Option<&str>) -> Result<Req, ApiError> {
    let mut body = serde_json::to_value(scheme).map_err(|error| ApiError::Decode(format!("request could not be encoded: {error}")))?;
    if let Some(id) = id { body["id"] = json!(id); }
    Req::json(Method::Post, "/api/themes", &body)
}
/// PUT the edited scheme; the id (its file name) stays.
pub fn theme_update(id: &str, scheme: &crate::theme_list::ThemeSchemeInput) -> Result<Req, ApiError> {
    Req::json(Method::Put, format!("/api/themes/{}", path_segment(id)), scheme)
}
/// DELETE one library file; the answer carries its YAML for Undo.
pub fn theme_delete(id: &str) -> Req { Req::delete(format!("/api/themes/{}", path_segment(id))) }
/// Export one library file as its normalized YAML text.
pub fn theme_file(id: &str) -> Req { Req::get(format!("/api/themes/{}/file", path_segment(id))) }
pub fn open_workspace(path: &str) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/workspaces/open", &json!({ "path": path })) }
/// Folder names and allowed roots, through the server's confinement, never a local directory walk.
pub fn browse_workspaces(path: Option<&str>) -> Req {
    let req = Req::get("/api/workspaces/browse");
    match path { Some(path) => req.with_query("path", path), None => req }
}
/// The choices a new chat takes: only the harness and workspace read them.
pub fn harness_models(harness_id: &str, workspace_id: &str, refresh: bool) -> Req {
    let req = Req::get(format!("/api/harnesses/{}/models", path_segment(harness_id))).with_query("workspaceId", workspace_id);
    if refresh { req.with_query("refresh", "1") } else { req }
}
pub fn create_chat(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/chats", body) }
/// Re-read the chat's models from its harness; the new list arrives as a config event on the stream.
pub fn chat_models_refresh(chat_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/models/refresh", path_segment(chat_id)), &json!({}))
}
pub fn resume_chat(harness_id: &str, workspace_id: &str, session_id: &str, options: &ResumeOptions) -> Result<Req, ApiError> {
    let mut body = json!({ "harnessId": harness_id, "workspaceId": workspace_id, "sessionId": session_id });
    if options.reclaim { body["reclaim"] = json!(true); }
    if options.ignore_herdr { body["ignoreHerdr"] = json!(true); }
    Req::json(Method::Post, "/api/chats/resume", &body)
}
pub fn get_chat(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}", path_segment(chat_id))) }
/// The harness's slash commands for this chat, not the app-owned fixed list.
pub fn chat_commands(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/commands", path_segment(chat_id))) }
/// What a chat's session holds from before the compaction its transcript starts at.
pub fn earlier_conversation(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/earlier", path_segment(chat_id))) }
/// One delegated run's own transcript, read from the file its harness wrote.
pub fn agent_transcript(chat_id: &str, tool_id: &str, run_id: &str) -> Req { Req::get(format!("/api/chats/{}/tools/{}/agents/{}", path_segment(chat_id), path_segment(tool_id), path_segment(run_id))) }
/// One prepared image (already resized inside the caps), as the harness's provider accepts it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingImage {
    pub mime_type: String,
    pub data: String,
}

/// What a send carries (`sendMessageSchema`): the mode steers, queues or stops-then-sends, and a big
/// pasted blob already parked on the server goes as its paste id rather than inline text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SendBody<'a> {
    pub text: &'a str,
    pub mode: &'a str,
    pub images: &'a [OutgoingImage],
    pub attachments: &'a [String],
    pub compact_first: bool,
}

pub fn send_message(chat_id: &str, text: &str) -> Result<Req, ApiError> {
    send_message_body(chat_id, &SendBody { text, mode: "normal", images: &[], attachments: &[], compact_first: false })
}

pub fn send_message_body(chat_id: &str, body: &SendBody<'_>) -> Result<Req, ApiError> {
    let mut value = json!({ "text": body.text });
    if body.mode != "normal" { value["mode"] = json!(body.mode); }
    if !body.images.is_empty() { value["images"] = json!(body.images); }
    if !body.attachments.is_empty() { value["attachments"] = json!(body.attachments); }
    if body.compact_first { value["compactFirst"] = json!(true); }
    Req::json(Method::Post, format!("/api/chats/{}/messages", path_segment(chat_id)), &value)
}

/// Park an oversized paste as a file on the server; the composer then chips it as an attachment id.
pub fn create_paste(chat_id: &str, text: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/pastes", path_segment(chat_id)), &json!({ "text": text }))
}

/// Drop a paste that was never actually sent (delete-on-unsent, as the web composer does).
pub fn delete_paste(chat_id: &str, paste_id: &str) -> Req {
    Req::delete(format!("/api/chats/{}/pastes/{}", path_segment(chat_id), path_segment(paste_id)))
}

/// The device's saved prompts for the `#` menu (saved-prompts.ts on the server).
pub fn saved_prompts() -> Req { Req::get("/api/prompts") }
/// Save a new prompt, or replace the one `id` names (`{id?, name, text}`; the server validates).
pub fn save_prompt(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/prompts", body) }
/// Delete one saved prompt by its server id.
pub fn delete_prompt(id: &str) -> Req { Req::delete(format!("/api/prompts/{}", path_segment(id))) }
/// The live guest links of one native session (guests.ts `list`); plaintext tokens never return.
pub fn guest_links(harness_id: &str, native_id: &str) -> Req {
    Req::get(format!("/api/guests/{}/{}", path_segment(harness_id), path_segment(native_id)))
}
/// Make one expiring guest link for a chat; the server answers `{guest, url}` once.
pub fn create_guest_link(harness_id: &str, native_id: &str, workspace_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/guests/{}/{}", path_segment(harness_id), path_segment(native_id)), &json!({ "workspaceId": workspace_id }))
}
/// Revoke one chat guest link by its server id.
pub fn revoke_guest_link(id: &str) -> Req { Req::delete(format!("/api/guests/{}", path_segment(id))) }
/// Release one queued guest message into its chat (the owner review step).
pub fn send_guest_message(guest_id: &str, message_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/guests/{}/messages/{}/send", path_segment(guest_id), path_segment(message_id)), &json!({}))
}
/// Drop one queued guest message unanswered.
pub fn dismiss_guest_message(guest_id: &str, message_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/guests/{}/messages/{}/dismiss", path_segment(guest_id), path_segment(message_id)), &json!({}))
}
/// Make one expiring guest link for a pinned Team page (`POST /api/pages/:kind/:ownerId/:renderId/guests`).
pub fn create_page_guest_link(owner_kind: &str, owner_id: &str, render_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/pages/{}/{}/{}/guests", path_segment(owner_kind), path_segment(owner_id), path_segment(render_id)), &json!({}))
}
/// Revoke one pinned-page guest link.
pub fn revoke_page_guest_link(owner_kind: &str, owner_id: &str, render_id: &str, guest_id: &str) -> Req {
    Req::delete(format!("/api/pages/{}/{}/{}/guests/{}", path_segment(owner_kind), path_segment(owner_id), path_segment(render_id), path_segment(guest_id)))
}
pub fn stop(chat_id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/abort", path_segment(chat_id)), &json!({})) }
/// An explicit run mode reaches the same send route: ordinary prompts stay default normal sends.
pub fn send_message_mode(chat_id: &str, text: &str, mode: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/messages", path_segment(chat_id)), &json!({ "text": text, "mode": mode }))
}
/// Replace the harness's whole queue, preserving the protocol's two ordered groups.
pub fn replace_queue(chat_id: &str, queue: &QueueState) -> Result<Req, ApiError> {
    Req::json(Method::Put, format!("/api/chats/{}/queue", path_segment(chat_id)), &serde_json::to_value(queue).map_err(|error| ApiError::Decode(format!("queue request could not be encoded: {error}")))?)
}
/// Replace the chat's whole chain (`{steps, resume?}`): steps that run once the run before them settles.
pub fn replace_chain(chat_id: &str, body: &Value) -> Result<Req, ApiError> {
    Req::json(Method::Put, format!("/api/chats/{}/chain", path_segment(chat_id)), body)
}
pub fn answer_request(chat_id: &str, request_id: &str, answer: &InteractionAnswer) -> Result<Req, ApiError> {
    answer_request_with(chat_id, request_id, answer, None)
}
/// The answer plus the optional denial note the server records beside the outcome; empty reasons are not sent.
pub fn answer_request_with(chat_id: &str, request_id: &str, answer: &InteractionAnswer, denial_reason: Option<&str>) -> Result<Req, ApiError> {
    let reason = denial_reason.map(str::trim).filter(|r| !r.is_empty());
    let body = match reason {
        Some(reason) => json!({ "answer": answer, "denialReason": reason }),
        None => json!({ "answer": answer }),
    };
    Req::json(Method::Post, format!("/api/chats/{}/requests/{}", path_segment(chat_id), path_segment(request_id)), &body)
}

pub fn fallback(chat_id: &str, item_id: &str, action: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/fallback", path_segment(chat_id)), &json!({"id":item_id,"action":action}))
}

/// The HTML a `form` request is answered with (the server's own `chat_form_document`): a native client
/// parses its controls with `awui_view::interaction_form::parse_native_form`, never sandboxing a DOM.
pub fn form_document(chat_id: &str, request_id: &str) -> Req {
    Req::get(format!("/api/chats/{}/requests/{}/form", path_segment(chat_id), path_segment(request_id)))
}
pub fn patch_config(chat_id: &str, patch: &Value) -> Result<Req, ApiError> {
    Req::json(Method::Patch, format!("/api/chats/{}/config", path_segment(chat_id)), patch)
}
pub fn set_model(chat_id: &str, model: &str, thinking_level: Option<&str>) -> Result<Req, ApiError> {
    patch_config(chat_id, &match thinking_level { Some(level) => json!({ "model": model, "thinkingLevel": level }), None => json!({ "model": model }) })
}
pub fn rename(chat_id: &str, title: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/rename", path_segment(chat_id)), &json!({ "name": title }))
}
/// Compact only while the chat is idle; the server answers 202 and 409 `busy` otherwise. Instructions steer what to keep.
pub fn compact(chat_id: &str, instructions: Option<&str>) -> Result<Req, ApiError> {
    let body = match instructions { Some(text) if !text.trim().is_empty() => json!({ "instructions": text }), _ => json!({}) };
    Req::json(Method::Post, format!("/api/chats/{}/compact", path_segment(chat_id)), &body)
}
/// Continue only after the person asks for the rotation offer's fresh session.
/// The empty body matches the web; the server seeds without editing the old session file.
pub fn rotate(chat_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/rotate", path_segment(chat_id)), &json!({}))
}

/// Appoint a "continue" at `at` (epoch milliseconds), or cancel the appointment with `None`. The server keeps it, so it fires with every client closed.
pub fn continue_at(chat_id: &str, at: Option<i64>) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/continue-at", path_segment(chat_id)), &json!({ "at": at }))
}
/// A one-line command from an answer's shell fence, run in this chat's project by the server.
pub fn run_command(chat_id: &str, shell: &str, command: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/run", path_segment(chat_id)), &json!({"shell":shell,"command":command}))
}
pub fn close(chat_id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/dispose", path_segment(chat_id)), &json!({})) }
/// Project-relative source paths for a file picker, bounded by the server's own file query.
pub fn project_files(workspace_id: &str, query: &str) -> Req { Req::get(format!("/api/workspaces/{}/files", path_segment(workspace_id))).with_query("q", query) }
/// One project-relative source file; the server resolves and confines the path inside its workspace.
pub fn project_file(workspace_id: &str, path: &str) -> Req { Req::get(format!("/api/workspaces/{}/file", path_segment(workspace_id))).with_query("path", path) }
/// The first 512 KB of a project file's text, cut at a line (`file-view.ts` VIEW_BYTES).
pub const VIEW_BYTES: usize = 512 * 1024;
/// The largest image the viewer's media route serves (`file-view.ts` MEDIA_BYTES).
pub const MAX_MEDIA_BYTES: u64 = 20 * 1024 * 1024;
/// The largest raw upload the server accepts (`app.ts` 8mb limit).
pub const MAX_UPLOAD_BYTES: usize = 8 * 1024 * 1024;
/// A listed project file's raster image bytes; the server types them by magic bytes, not the name.
pub fn project_media(workspace_id: &str, path: &str) -> Req { Req::get(format!("/api/workspaces/{}/media", path_segment(workspace_id))).with_query("path", path) }
/// A new file dropped into the project: POST with the file's raw bytes and only its base name.
/// An empty content type is the web's `application/octet-stream` fallback; the server answers 409
/// for an existing name and 413 past the 8 MiB body limit.
pub fn project_upload(workspace_id: &str, name: &str, content_type: &str, bytes: &[u8]) -> Result<RawReq, ApiError> {
    if bytes.len() > MAX_UPLOAD_BYTES { return Err(ApiError::Decode(format!("a project upload must not exceed {} MiB", MAX_UPLOAD_BYTES / 1024 / 1024))); }
    let content_type = if content_type.is_empty() { "application/octet-stream" } else { content_type };
    crate::http::validate_header("Content-Type", content_type)?;
    Ok(RawReq {
        method: Method::Post,
        path: format!("/api/workspaces/{}/upload", path_segment(workspace_id)),
        query: vec![("name".into(), name.into())],
        content_type: content_type.to_string(),
        body: bytes.to_vec(),
    })
}
/// Tokens and cost across sessions for the last `days` days (1-90), by day, harness, model and chat.
pub fn usage_report(days: u32) -> Req { usage_report_refreshed(days, false) }

/// The same report, with `refresh=1` when the person pressed Refresh: the server re-reads the session files instead
/// of answering from its scan (the web dialog's explicit refresh).
pub fn usage_report_refreshed(days: u32, refresh: bool) -> Req {
    let mut req = Req::get("/api/usage").with_query("days", days.to_string());
    if refresh {
        req = req.with_query("refresh", "1");
    }
    req
}

/// A chat's delegated work; the route opens no child and carries no transcript.
pub fn chat_tasks(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/tasks", path_segment(chat_id))) }
/// The chat's own editable lead/worker proposal; mutating it never chooses a native session.
pub fn chat_plan(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/plans", path_segment(chat_id))) }
/// Save without starting workers, or take the server's explicit confirm/cancel decision.
pub fn edit_chat_plan(chat_id: &str, action: Option<&str>, body: &Value) -> Result<Req, ApiError> {
    let suffix = action.map_or_else(String::new, |action| format!("/{}", path_segment(action)));
    Req::json(Method::Post, format!("/api/chats/{}/plans{suffix}", path_segment(chat_id)), body)
}

    /// Stop a worker and its still-live descendants. This never stops an ordinary chat.
    pub fn cancel_task(chat_id: &str, task_id: &str) -> Result<Req, ApiError> {
        Req::json(Method::Post, format!("/api/chats/{}/tasks/{}/cancel", path_segment(chat_id), path_segment(task_id)), &json!({}))
    }

    /// File changes before a prompt, compared with the present working tree.
    pub fn checkpoint_preview(chat_id: &str, turn: u64) -> Req { Req::get(format!("/api/chats/{}/checkpoints/{turn}", path_segment(chat_id))) }

    /// Restore selected paths; every route segment comes from an id or a validated number.
    pub fn checkpoint_restore(chat_id: &str, turn: u64, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/checkpoints/{turn}/restore", path_segment(chat_id)), body) }

    /// Revert the immediately preceding restore, using only the tree that response returned.
    pub fn checkpoint_put_back(chat_id: &str) -> Result<Req, ApiError> {
        Req::json(Method::Post, format!("/api/chats/{}/checkpoints/put-back", path_segment(chat_id)), &json!({}))
    }

    /// Read Board data without creating a bot, a room, or a harness process.
    pub fn bots() -> Req { Req::get("/api/bots") }
    pub fn create_bot(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/bots", body) }
    pub fn patch_bot(bot_id: &str, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Patch, format!("/api/bots/{}", path_segment(bot_id)), body) }
    pub fn delete_bot(bot_id: &str) -> Req { Req::delete(format!("/api/bots/{}", path_segment(bot_id))) }
    /// A bot's earlier versions, newest first.
    pub fn bot_revisions(bot_id: &str) -> Req { Req::get(format!("/api/bots/{}/revisions", path_segment(bot_id))) }
    /// Put an earlier version back as a new one; the body's `baseRevision` is the one the editor shows.
    pub fn restore_bot_revision(bot_id: &str, revision: u64, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/bots/{}/revisions/{revision}/restore", path_segment(bot_id)), body) }
    /// The `lineups` or `recipes` a native server keeps, one kept or put back, and one deleted.
    pub fn shelf(kind: &str) -> Req { Req::get(format!("/api/{kind}")) }
    pub fn put_shelf(kind: &str, id: &str, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Put, format!("/api/{kind}/{}", path_segment(id)), body) }
    pub fn delete_shelf(kind: &str, id: &str) -> Req { Req::delete(format!("/api/{kind}/{}", path_segment(id))) }
    /// One bot's memory rows (rules, preferences, work log), as the server holds them.
    pub fn bot_memory(bot_id: &str) -> Req { Req::get(format!("/api/bots/{}/memory", path_segment(bot_id))) }
    /// One row operation in the Memory tab: add, edit, delete, or pin a row.
    pub fn bot_memory_row(bot_id: &str, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/bots/{}/memory/rows", path_segment(bot_id)), body) }
    /// Every accepted memory change for one bot, newest first.
    pub fn bot_memory_changes(bot_id: &str) -> Req { Req::get(format!("/api/bots/{}/memory/changes", path_segment(bot_id))) }
    /// Undo one accepted memory change, once.
    pub fn undo_bot_memory_change(bot_id: &str, change_id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/bots/{}/memory/changes/{}/undo", path_segment(bot_id), path_segment(change_id)), &json!({})) }
    /// The global About you every bot's injection shares.
    pub fn about_you() -> Req { Req::get("/api/bot-memory/about") }
    pub fn save_about_you(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Put, "/api/bot-memory/about", body) }
    pub fn harness_models_raw(harness_id: &str, workspace_id: &str) -> Req { Req::get(format!("/api/harnesses/{}/models", path_segment(harness_id))).with_query("workspaceId", workspace_id) }
    pub fn rooms() -> Req { Req::get("/api/rooms") }
    pub fn room(room_id: &str) -> Req { Req::get(format!("/api/rooms/{}", path_segment(room_id))) }
    pub fn room_message(room_id: &str, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/rooms/{}/messages", path_segment(room_id)), body) }
    pub fn room_events(room_id: &str) -> Req { Req::get(format!("/api/rooms/{}/events", path_segment(room_id))) }
    pub fn room_stop(room_id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/rooms/{}/stop", path_segment(room_id)), &json!({})) }
    pub fn room_form_document(room_id: &str, request_id: &str) -> Req { Req::get(format!("/api/rooms/{}/requests/{}/form", path_segment(room_id), path_segment(request_id))) }
    pub fn room_answer(room_id: &str, request_id: &str, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/rooms/{}/requests/{}/answer", path_segment(room_id), path_segment(request_id)), body) }
    pub fn room_cancel_queued(room_id: &str, turn_id: &str) -> Req { Req::delete(format!("/api/rooms/{}/queue/{}", path_segment(room_id), path_segment(turn_id))) }
    pub fn create_room(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/rooms", body) }
    pub fn patch_room(room_id: &str, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Patch, format!("/api/rooms/{}", path_segment(room_id)), body) }
    pub fn patch_member(room_id: &str, member_id: &str, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Patch, format!("/api/rooms/{}/members/{}", path_segment(room_id), path_segment(member_id)), body) }
    /// Add a bot profile to a room as a member (`rooms.ts`'s `addMember`).
    pub fn add_member(room_id: &str, body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/rooms/{}/members", path_segment(room_id)), body) }
    /// Remove a member from a room (`rooms.ts`'s `removeMember`).
    pub fn remove_member(room_id: &str, member_id: &str) -> Req { Req::delete(format!("/api/rooms/{}/members/{}", path_segment(room_id), path_segment(member_id))) }
    /// Start a member's native session again (`rooms.ts`'s `resetMember`).
    pub fn reset_member(room_id: &str, member_id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/rooms/{}/members/{}/reset", path_segment(room_id), path_segment(member_id)), &json!({})) }
    /// The room's Markdown transcript (`GET /api/rooms/:id/export`, text/markdown).
    pub fn room_export(room_id: &str) -> Req { Req::get(format!("/api/rooms/{}/export", path_segment(room_id))) }
/// The shared memory book's live status, project id, listing, chapter text, changes and edits.
pub fn memory_status() -> Req { Req::get("/api/memory/status") }
pub fn memory_project(chat: Option<&str>, workspace: Option<&str>) -> Req {
    let mut req = Req::get("/api/memory/project");
    if let Some(chat) = chat.filter(|id| !id.is_empty()) { req = req.with_query("chatId", chat); }
    if let Some(workspace) = workspace.filter(|id| !id.is_empty()) { req = req.with_query("workspaceId", workspace); }
    req
}
pub fn memory_list(scope: Option<&str>, project: Option<&str>, query: Option<&str>) -> Req {
    let mut req = Req::get("/api/memory");
    if let Some(scope) = scope.filter(|value| !value.is_empty()) { req = req.with_query("scope", scope); }
    if let Some(project) = project.filter(|value| !value.is_empty()) { req = req.with_query("project", project); }
    if let Some(query) = query.filter(|value| !value.is_empty()) { req = req.with_query("query", query); }
    req
}
pub fn memory_chapter(rel: &str) -> Req { Req::get("/api/memory/chapter").with_query("rel", rel) }
pub fn memory_changes() -> Req { Req::get("/api/memory/changes") }
pub fn memory_note(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/memory/notes", body) }
pub fn memory_undo(id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/memory/changes/{}/undo", path_segment(id)), &json!({})) }
/// A parent's side chats, newest use first. Opening one is a separate, write-side operation.
pub fn routines() -> Req { Req::get("/api/routines") }
pub fn routine_runs(limit: u32) -> Req { Req::get("/api/routines/runs").with_query("limit", limit.to_string()) }
pub fn save_routine(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Put, "/api/routines", body) }
pub fn run_routine(id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/routines/{}/run", path_segment(id)), &json!({})) }
pub fn delete_routine(id: &str) -> Req { Req::delete(format!("/api/routines/{}", path_segment(id))) }
pub fn heartbeats() -> Req { Req::get("/api/heartbeats") }
pub fn delete_heartbeat(id: &str) -> Req { Req::delete(format!("/api/heartbeats/{}", path_segment(id))) }
pub fn side_chats(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/side", path_segment(chat_id))) }

/// Ask a question beside the parent, or reopen one of its stored side chats. Only the parent is written to.
pub fn side_thread(chat_id: &str, body: &Value) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/side", path_segment(chat_id)), body)
}
/// Discard a side chat from itself. Its native transcript stays with its harness, not with awui.
pub fn side_discard(chat_id: &str) -> Req { Req::delete(format!("/api/chats/{}/side", path_segment(chat_id))) }
/// How the conversation continues in another harness (copy, summary, optionally a writer).
pub fn handoff(chat_id: &str, body: &Value) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/handoff", path_segment(chat_id)), body)
}
/// Stop the summary-writing phase. The server says when it is already too late to stop.
pub fn handoff_stop(chat_id: &str) -> Req { Req::delete(format!("/api/chats/{}/handoff", path_segment(chat_id))) }
/// Every prompt's checkpoint. Comparing two of them never changes the working tree.
pub fn checkpoints(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/checkpoints", path_segment(chat_id))) }
pub fn checkpoint_compare(chat_id: &str, from: &str, to: &str) -> Req {
    checkpoints(chat_id).with_query("from", from).with_query("to", to)
}
/// Preserve the conversation separately from the selected file restore when it asks for a fork.
pub fn fork_chat(chat_id: &str, through: u64) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/fork", path_segment(chat_id)), &json!({"through":through}))
}
/// An exact shell line, provided by the adapter rather than guessed by a client.
pub fn resume_command(harness_id: &str, workspace_id: &str, session_id: &str) -> Req {
    Req::get("/api/sessions/resume-command").with_query("harnessId", harness_id).with_query("workspaceId", workspace_id).with_query("sessionId", session_id)
}
/// Change only the person-owned marks in `change`; server-owned data stays out of the type.
pub fn session_marks(session_id: &str, change: &crate::SessionMarkChange) -> Result<Req, ApiError> {
    let mut body = serde_json::to_value(change).map_err(|error| ApiError::Decode(error.to_string()))?;
    body["sessionId"] = Value::String(session_id.to_string());
    Req::json(Method::Post, "/api/sessions/marks", &body)
}
/// One write and one inverse for the same change over the selected sessions, capped by the route at 500.
pub fn bulk_session_marks(ids: &[String], change: &crate::SessionMarkChange) -> Result<Req, ApiError> {
    if ids.is_empty() || ids.len() > 500 { return Err(ApiError::Decode("bulk session marks require 1 to 500 ids".into())); }
    let mut body = serde_json::to_value(change).map_err(|error| ApiError::Decode(error.to_string()))?;
    body["ids"] = json!(ids);
    Req::json(Method::Post, "/api/sessions/marks/bulk", &body)
}
/// The whole order for one harness in one workspace, not just the dragged row.
pub fn session_order(harness_id: &str, workspace_id: &str, ids: &[String]) -> Result<Req, ApiError> {
    if ids.len() > 500 { return Err(ApiError::Decode("session order accepts at most 500 ids".into())); }
    Req::json(Method::Post, "/api/sessions/order", &json!({"harnessId": harness_id, "workspaceId": workspace_id, "ids": ids}))
}
/// Usage windows used to choose a written summary's author.
pub fn limits() -> Req { Req::get("/api/limits") }
pub fn session_action(path: &str, harness_id: &str, workspace_id: &str, session_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/sessions/{path}"), &json!({"harnessId":harness_id,"workspaceId":workspace_id,"sessionId":session_id}))
}
/// The native session's own replace-and-resend operation, not a transcript edit. Image payloads are preserved whole.
pub fn rewind(chat_id: &str, turn: u64, text: &str, images: &[Value]) -> Result<Req, ApiError> {
    let mut body = json!({"turn":turn,"text":text});
    if !images.is_empty() { body["images"] = Value::Array(images.to_vec()); }
    Req::json(Method::Post, format!("/api/chats/{}/rewind", path_segment(chat_id)), &body)
}

/// All comparisons; a client shows only the current chat's workspace.
pub fn races() -> Req { Req::get("/api/races") }

/// One comparison as the panel reads it: each member's status, counts and answer.
pub fn race(id: &str) -> Req { Req::get(format!("/api/races/{}", path_segment(id))) }

/// One prompt in one isolated worktree per chosen harness. The server validates its fields.
pub fn compare(request: &CompareRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, "/api/compare", request)
}

/// Mark the member kept, or also apply its change into the project's working tree.
pub fn race_winner(id: &str, request: &RaceWinnerRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/races/{}/winner", path_segment(id)), request)
}

/// Remove the losers git agrees to drop; anything with uncommitted work is kept and said so.
pub fn race_cleanup(id: &str, request: &RaceCleanupRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/races/{}/cleanup", path_segment(id)), request)
}

/// One member's change to a file against the race's fork point, bounded by the server's own read.
pub fn race_member_diff(id: &str, chat_id: &str, path: &str) -> Req {
    Req::get(format!("/api/races/{}/members/{}/diff", path_segment(id), path_segment(chat_id))).with_query("path", path)
}

/// A chat's second opinions, each with a bounded report when the other agent replied.
pub fn second_opinions(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/second-opinion", path_segment(chat_id))) }

/// Ask another harness about one turn: the turn goes to it as an ordinary chat's first prompt.
/// An empty question is left out, as the web leaves it, so the server's default question stands.
pub fn second_opinion(chat_id: &str, turn: u64, harness: &str, ask: &str) -> Result<Req, ApiError> {
    let mut body = json!({"turn":turn,"harness":harness});
    let ask = ask.trim();
    if !ask.is_empty() { body["ask"] = Value::String(ask.to_string()); }
    Req::json(Method::Post, format!("/api/chats/{}/second-opinion", path_segment(chat_id)), &body)
}

/// Where a chat's stored page is served, the live document itself.
pub fn chat_page_path(chat_id: &str, render_id: &str) -> String {
    format!("/api/chats/{}/html-render/{}", path_segment(chat_id), path_segment(render_id))
}

/// Where one version of a bot's or room's pinned page is served.
pub fn pinned_page_path(owner_kind: &str, owner_id: &str, render_id: &str) -> String {
    format!("/api/pages/{}/{}/document/{}", path_segment(owner_kind), path_segment(owner_id), path_segment(render_id))
}

/// A stored page (one of the two paths above) captured as the server's own PNG: the whole page at `width` CSS pixels, in
/// the screen's `scale`, themed with `theme` in `appearance`.
pub fn render_preview(page_path: &str, theme: &Value, appearance: &str, width: u32, scale: f64) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("{page_path}/preview"), &json!({"theme":theme,"appearance":appearance,"width":width,"scale":scale}))
}

/// Pin one of this chat's rendered pages to a bot or room (`POST /api/pages`, `pinPageSchema`).
/// The server opens the existing page when the render is already a version of it.
pub fn pin_page(owner_kind: &str, owner_id: &str, chat_id: &str, render_id: &str) -> Result<Req, ApiError> {
    if !matches!(owner_kind, "bot" | "room") { return Err(ApiError::Decode("unknown page owner".into())); }
    Req::json(Method::Post, "/api/pages".to_string(), &json!({"owner":{"kind":owner_kind,"id":owner_id},"chatId":chat_id,"renderId":render_id}))
}

/// One bot or room's pinned pages (`GET /api/team-pages/:kind/:ownerId`); the answer is `{pages: [...]}`.
pub fn team_pages(owner_kind: &str, owner_id: &str) -> Result<Req, ApiError> {
    if !matches!(owner_kind, "bot" | "room") { return Err(ApiError::Decode("unknown page owner".into())); }
    Ok(Req::get(format!("/api/team-pages/{}/{}", path_segment(owner_kind), path_segment(owner_id))))
}

/// Unpin one page from its bot or room; the server counts that pin's guest links as revoked (`DELETE /api/pages/:kind/:ownerId/:renderId`).
pub fn unpin_page(owner_kind: &str, owner_id: &str, render_id: &str) -> Result<Req, ApiError> {
    if !matches!(owner_kind, "bot" | "room") { return Err(ApiError::Decode("unknown page owner".into())); }
    Ok(Req::delete(format!("/api/pages/{}/{}/{}", path_segment(owner_kind), path_segment(owner_id), path_segment(render_id))))
}

/// A chat's pinned review comments.
pub fn review_threads(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/review-threads", path_segment(chat_id))) }
/// Pin a comment at a changed line detected by the shared review rules.
pub fn review_create(chat_id: &str, anchor: &crate::ReviewAnchor, text: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/review-threads", path_segment(chat_id)), &json!({"anchor":anchor,"text":text})) }
pub fn review_reply(chat_id: &str, thread_id: &str, text: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/review-threads/{}/notes", path_segment(chat_id), path_segment(thread_id)), &json!({"text":text})) }
/// Set the server's `open` or `resolved` status.
pub fn review_status(chat_id: &str, thread_id: &str, status: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/review-threads/{}/status", path_segment(chat_id), path_segment(thread_id)), &json!({"status":status})) }
pub fn review_delete(chat_id: &str, thread_id: &str) -> Req { Req::delete(format!("/api/chats/{}/review-threads/{}", path_segment(chat_id), path_segment(thread_id))) }
pub fn review_reanchor(chat_id: &str, moves: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/review-threads/reanchor", path_segment(chat_id)), &json!({"moves":moves})) }
/// Send this chat's open threads to the same chat, retaining server ownership of them.
pub fn review_send(chat_id: &str, stale: &[String]) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/review-threads/send", path_segment(chat_id)), &json!({"target":{"kind":"chat","chatId":chat_id},"stale":stale})) }
pub fn chat_attribution(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/attribution", path_segment(chat_id))) }
pub fn git_status(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/git", path_segment(chat_id))) }
pub fn git_diff(chat_id: &str, path: &str, side: &str) -> Req { Req::get(format!("/api/chats/{}/git/diff", path_segment(chat_id))).with_query("path", path).with_query("side", side) }
/// Only the repository actions this native client exposes; credentials stay server-side.
pub fn git_write(chat_id: &str, operation: &str, body: &Value) -> Result<Req, ApiError> {
    if !matches!(operation, "stage" | "unstage" | "commit") { return Err(ApiError::Decode("unknown git write".into())); }
    Req::json(Method::Post, format!("/api/chats/{}/git/{}", path_segment(chat_id), operation), body)
}
/// Branch and `gh` availability. Git commands and credentials stay on the server.
pub fn github_status(workspace_id: &str) -> Req { Req::get(format!("/api/workspaces/{}/github", path_segment(workspace_id))) }

/// The current branch's reported CI checks, in the server's own confirmed context.
pub fn github_checks(workspace_id: &str) -> Req { Req::get(format!("/api/workspaces/{}/github/checks", path_segment(workspace_id))) }

/// The branch's current PR, or null; a URL never becomes a guessed PR number in a client.
pub fn github_pr(workspace_id: &str) -> Req { Req::get(format!("/api/workspaces/{}/github/pr", path_segment(workspace_id))) }

/// Push only the branch the server identified; the empty body mirrors the web panel.
pub fn github_push(workspace_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/github/push", path_segment(workspace_id)), &json!({}))
}

/// Create a PR without pushing or merging. The server applies its own field validation.
pub fn github_create_pr(workspace_id: &str, request: &PrCreateRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/github/pr", path_segment(workspace_id)), request)
}

/// Read the saved PR guide and check its head. Rebuild only when `regenerate` is explicit.
pub fn pr_tour(workspace_id: &str, pr: u32, regenerate: bool) -> Req {
    Req::get(format!("/api/workspaces/{}/pr-tour", path_segment(workspace_id))).with_query("pr", pr.to_string()).with_query("regenerate", regenerate.to_string())
}

/// Ask the chat's own harness for a proposal. The server runs its hidden read-only writer.
pub fn pr_draft(chat_id: &str, request: &PrDraftRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/pr-draft", path_segment(chat_id)), request)
}

/// Only this chat's native session owns the returned watches.
pub fn pr_watches(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}/pr-watches", path_segment(chat_id))) }

pub fn pr_watch(chat_id: &str, request: &PrWatchRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/pr-watch", path_segment(chat_id)), request)
}

/// DELETE deliberately keeps its JSON body; no query substitution is accepted by the server.
pub fn pr_unwatch(chat_id: &str, request: &PrWatchRequest) -> Result<Req, ApiError> {
    Req::json(Method::Delete, format!("/api/chats/{}/pr-watch", path_segment(chat_id)), request)
}

/// Open a new repair chat. This does not push or alter the owning chat's session.
pub fn pr_repair(workspace_id: &str, request: &PrRepairRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/pr-repair", path_segment(workspace_id)), request)
}
/// Read every saved stack in the workspace, newest stack first.
pub fn pr_stacks(workspace_id: &str) -> Req { Req::get(format!("/api/workspaces/{}/pr-stack", path_segment(workspace_id))) }

/// Create one layer, above a PR or on an explicit base. The request alone pushes or merges nothing.
pub fn pr_stack_create(workspace_id: &str, request: &PrStackCreateRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/pr-stack", path_segment(workspace_id)), request)
}

/// Delete only awui's saved record. The server's route accepts no request body.
pub fn pr_stack_delete(workspace_id: &str, stack_id: &str) -> Req {
    Req::delete(format!("/api/workspaces/{}/pr-stack/{}", path_segment(workspace_id), path_segment(stack_id)))
}

/// Merge bottom-up, retaining any per-layer refusal in the response. Archive is opt-in.
pub fn pr_stack_merge(workspace_id: &str, stack_id: &str, request: &PrStackMergeRequest) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/pr-stack/{}/merge", path_segment(workspace_id), path_segment(stack_id)), request)
}


fn terminal_route(workspace_id: &str, terminal_id: Option<&str>, suffix: &str) -> String {
    let workspace = path_segment(workspace_id);
    match terminal_id {
        Some(id) => format!("/api/workspaces/{workspace}/terminal/{}{suffix}", path_segment(id)),
        None => format!("/api/workspaces/{workspace}/terminal"),
    }
}

/// Open one project shell. The server chooses its shell and environment; only the measured grid crosses the wire.
pub fn terminal_create(workspace_id: &str, cols: u16, rows: u16) -> Result<Req, ApiError> {
    Req::json(Method::Post, terminal_route(workspace_id, None, ""), &json!({ "cols": cols, "rows": rows }))
}

/// Native-only linked-computer selection. No command, shell, or environment is caller-controlled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTerminalTarget { pub computer: String, pub cwd: String, pub client_request_id: Option<String> }

pub fn terminal_create_remote(workspace_id: &str, cols: u16, rows: u16, target: &RemoteTerminalTarget) -> Result<Req, ApiError> {
    Req::json(Method::Post, terminal_route(workspace_id, None, ""), &json!({
        "cols": cols, "rows": rows, "computer": target.computer, "computerCwd": target.cwd,
        "clientRequestId": target.client_request_id,
    }))
}

/// One terminal's ordered user input. No command, shell or environment is accepted by this route.
pub fn terminal_write(workspace_id: &str, terminal_id: &str, data: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, terminal_route(workspace_id, Some(terminal_id), "/write"), &json!({ "data": data }))
}

pub fn terminal_resize(workspace_id: &str, terminal_id: &str, cols: u16, rows: u16) -> Result<Req, ApiError> {
    Req::json(Method::Post, terminal_route(workspace_id, Some(terminal_id), "/resize"), &json!({ "cols": cols, "rows": rows }))
}

/// Terminal output is SSE, not WebSocket, on both current server implementations.
pub fn terminal_events(workspace_id: &str, terminal_id: &str) -> Req { Req::get(terminal_route(workspace_id, Some(terminal_id), "/events")) }

pub fn terminal_close(workspace_id: &str, terminal_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Delete, terminal_route(workspace_id, Some(terminal_id), ""), &json!({}))
}


#[cfg(test)]
#[path = "stack_tests.rs"]
mod stack_tests;
#[cfg(test)]
#[path = "endpoints_search_tests.rs"]
mod search_tests;
#[cfg(test)]
#[path = "endpoints_file_tests.rs"]
mod file_tests;

#[cfg(test)]
#[path = "pr_tests.rs"]
mod pr_tests;
#[cfg(test)]
#[path = "compare_tests.rs"]
mod compare_tests;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearby_routes_escape_fingerprints_and_keep_decision_ids() {
        assert_get_without_body(&nearby_computers(), "/api/computers/nearby");
        let request = request_nearby_link("fingerprint/one?#").unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.path, "/api/computers/nearby/fingerprint%2Fone%3F%23/link");
        assert_eq!(request.body.as_deref(), Some("{}"));
        for (request, suffix) in [(approve_link_request(7).unwrap(), "approve"), (reject_link_request(7).unwrap(), "decline")] {
            assert_eq!(request.method, Method::Post);
            assert_eq!(request.path, format!("/api/computers/requests/7/{suffix}"));
            assert_eq!(request.body.as_deref(), Some("{}"));
        }
    }

    #[test]
    fn github_routes_escape_workspace_ids_and_keep_action_bodies() {
        let id = "proj/one?#";
        let escaped = "proj%2Fone%3F%23";
        for (request, suffix) in [
            (github_status(id), "github"),
            (github_checks(id), "github/checks"),
            (github_pr(id), "github/pr"),
            (github_push(id).unwrap(), "github/push"),
        ] {
            assert_eq!(request.path, format!("/api/workspaces/{escaped}/{suffix}"));
        }
        assert_eq!(github_push(id).unwrap().method, Method::Post);
        assert_eq!(github_push(id).unwrap().body.as_deref(), Some("{}"));
        let request = github_create_pr(id, &PrCreateRequest { title: "Fix CI".into(), base: "main".into(), body: "Tested locally".into() }).unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.path, format!("/api/workspaces/{escaped}/github/pr"));
        assert_eq!(serde_json::from_str::<Value>(&request.body.unwrap()).unwrap(), json!({"title":"Fix CI","base":"main","body":"Tested locally"}));
    }
    fn assert_get_without_body(request: &Req, path: &str) {
        assert_eq!(request.method, Method::Get);
        assert_eq!(request.path, path);
        assert!(request.body.is_none());
    }

    #[test]
    fn chat_tasks_read_the_escaped_parents_tasks_route() {
        assert_get_without_body(&chat_tasks("chat/one?#"), "/api/chats/chat%2Fone%3F%23/tasks");
    }

    #[test]
    fn side_chats_read_the_escaped_parents_side_route() {
        assert_get_without_body(&side_chats("chat/one?#"), "/api/chats/chat%2Fone%3F%23/side");
    }

    #[test]
    fn model_catalog_and_limit_queries_are_explicit_and_escaped() {
        let request = harness_models("fake/one?#", "workspace with spaces", false);
        assert_eq!(request.path, "/api/harnesses/fake%2Fone%3F%23/models");
        assert_eq!(request.query, [("workspaceId".into(), "workspace with spaces".into())]);
        assert_get_without_body(&limits(), "/api/limits");
    }
    #[test]
    fn side_handoff_restore_and_handover_routes_escape_opaque_ids() {
        let id = "chat/one?#";
        let escaped = "chat%2Fone%3F%23";
        assert_eq!(side_thread(id, &json!({"question":"why?","turn":2})).unwrap().path, format!("/api/chats/{escaped}/side"));
        assert_eq!(handoff(id, &json!({"harness":"claude","how":"summary"})).unwrap().path, format!("/api/chats/{escaped}/handoff"));
        assert_eq!(handoff_stop(id).path, format!("/api/chats/{escaped}/handoff"));
        assert_eq!(checkpoint_compare(id, "2", "now").query, [("from".into(), "2".into()), ("to".into(), "now".into())]);
        let fork = fork_chat(id, 2).unwrap();
        assert_eq!(fork.path, format!("/api/chats/{escaped}/fork"));
        assert_eq!(fork.body.as_deref(), Some(r#"{"through":2}"#));
        let retry = rewind(id, 2, "try again", &[json!({"mimeType":"image/png","data":"image data"})]).unwrap();
        assert_eq!(retry.path, format!("/api/chats/{escaped}/rewind"));
        let body: Value = serde_json::from_str(&retry.body.unwrap()).unwrap();
        assert_eq!(body["turn"], 2);
        assert_eq!(body["text"], "try again");
        assert_eq!(body["images"][0]["data"], "image data");
        assert_eq!(resume_command("pi", "project", "pi:session").query, [("harnessId".into(), "pi".into()), ("workspaceId".into(), "project".into()), ("sessionId".into(), "pi:session".into())]);
        assert_eq!(session_action("reclaim", "pi", "project", "pi:session").unwrap().path, "/api/sessions/reclaim");
        assert_eq!(side_discard(id).method, Method::Delete);
    }

    #[test]
    fn continue_on_and_bring_back_escape_both_ids_and_carry_their_bodies() {
        let chat = "chat/one?#";
        let computer = "desk/1?#";
        let escaped = "chat%2Fone%3F%23";
        let escaped_computer = "desk%2F1%3F%23";
        let continue_on = continue_on(chat, computer, &json!({"how":"copy","whole":true,"targetRepo":"/home/desk/demo"})).unwrap();
        assert_eq!(continue_on.path, format!("/api/chats/{escaped}/computers/{escaped_computer}/continue"));
        assert_eq!(continue_on.method, Method::Post);
        let body: Value = serde_json::from_str(&continue_on.body.unwrap()).unwrap();
        assert_eq!(body["how"], "copy");
        assert_eq!(body["whole"], true);
        assert_eq!(body["targetRepo"], "/home/desk/demo");
        let bring = bring_back(chat, &json!({})).unwrap();
        assert_eq!(bring.path, format!("/api/chats/{escaped}/bring-back"));
        assert_eq!(bring.method, Method::Post);
    }

    #[test]
    fn races_read_the_project_wide_collection_without_a_query_or_body() {
        assert_get_without_body(&races(), "/api/races");
    }

    #[test]
    fn second_opinions_read_the_escaped_chats_opinion_route() {
        assert_get_without_body(&second_opinions("chat/one?#"), "/api/chats/chat%2Fone%3F%23/second-opinion");
    }

    #[test]
    fn asking_a_second_opinion_posts_the_turn_and_harness_and_omits_an_empty_question() {
        let asked = second_opinion("chat/one?#", 3, "claude", "  ").expect("request");
        assert_eq!(asked.method, Method::Post);
        assert_eq!(asked.path, "/api/chats/chat%2Fone%3F%23/second-opinion");
        assert_eq!(asked.body.as_deref(), Some(r#"{"turn":3,"harness":"claude"}"#));
        let with_ask = second_opinion("chat", 3, "claude", " and? ").expect("request");
        assert_eq!(with_ask.body.as_deref(), Some(r#"{"turn":3,"harness":"claude","ask":"and?"}"#));
    }

    #[test]
    fn review_threads_read_the_escaped_chats_review_route() {
        assert_get_without_body(&review_threads("chat/one?#"), "/api/chats/chat%2Fone%3F%23/review-threads");
    }

    #[test]
    fn race_member_diff_reads_the_escaped_members_diff_route_with_the_file_query() {
        let request = race_member_diff("proj/one?#", "chat/one?#", "src/a.ts");
        assert_eq!(request.method, Method::Get);
        assert_eq!(request.path, "/api/races/proj%2Fone%3F%23/members/chat%2Fone%3F%23/diff");
        assert_eq!(request.query, [("path".into(), "src/a.ts".into())]);
        assert!(request.body.is_none());
    }
    #[test]
    fn terminal_routes_escape_ids_and_keep_the_verified_http_contract() {
        let create = terminal_create("project/one", 100, 30).unwrap();
        assert_eq!(create.path, "/api/workspaces/project%2Fone/terminal");
        assert_eq!(create.body.as_deref(), Some(r#"{"cols":100,"rows":30}"#));
        let write = terminal_write("project/one", "term/id", "echo hello\n").unwrap();
        assert_eq!(write.path, "/api/workspaces/project%2Fone/terminal/term%2Fid/write");
        assert_eq!(write.body.as_deref(), Some(r#"{"data":"echo hello\n"}"#));
        assert_eq!(terminal_resize("w", "t", 120, 40).unwrap().path, "/api/workspaces/w/terminal/t/resize");
        assert_eq!(terminal_events("w", "t").path, "/api/workspaces/w/terminal/t/events");
        assert_eq!(terminal_close("w", "t").unwrap().method, Method::Delete);
    }

    #[test]
    fn code_run_posts_an_escaped_one_line_command() {
        let request = run_command("chat/one?#", "sh", "printf 'hello world'").unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.path, "/api/chats/chat%2Fone%3F%23/run");
        let body: Value = serde_json::from_str(&request.body.unwrap()).unwrap();
        assert_eq!(body, json!({"command":"printf 'hello world'","shell":"sh"}));
    }

    #[test]
    fn chat_models_refresh_posts_an_empty_body_to_the_chat() {
        let request = chat_models_refresh("chat/one?#").unwrap();
        assert_eq!((request.method, request.path.as_str(), request.body.as_deref()), (Method::Post, "/api/chats/chat%2Fone%3F%23/models/refresh", Some("{}")));
    }

    #[test]
    fn a_send_carries_mode_images_attachments_and_compact_first_only_when_set() {
        let plain = send_message("c", "hello").unwrap();
        let value: Value = serde_json::from_str(&plain.body.unwrap()).unwrap();
        assert_eq!(value, json!({"text":"hello"}));
        let images = [OutgoingImage { mime_type: "image/png".into(), data: "abc".into() }];
        let attachments = ["pasteid_12345".to_string()];
        let body = SendBody { text: "wait", mode: "steer", images: &images, attachments: &attachments, compact_first: true };
        let request = send_message_body("chat/one?#", &body).unwrap();
        assert_eq!(request.path, "/api/chats/chat%2Fone%3F%23/messages");
        let value: Value = serde_json::from_str(&request.body.unwrap()).unwrap();
        assert_eq!(value["mode"], "steer");
        assert_eq!(value["compactFirst"], true);
        assert_eq!(value["images"][0]["mimeType"], "image/png");
        assert_eq!(value["images"][0]["data"], "abc");
        assert_eq!(value["attachments"][0], "pasteid_12345");
        // The default normal mode never spells itself out, so an older server sees no difference.
        let normal = SendBody { text: "hi", mode: "normal", images: &[], attachments: &[], compact_first: false };
        let plain_again: Value = serde_json::from_str(&send_message_body("c", &normal).unwrap().body.unwrap()).unwrap();
        assert_eq!(plain_again, json!({"text":"hi"}));
    }

    #[test]
    fn paste_upload_and_delete_and_prompt_routes() {
        let create = create_paste("chat/1", "big").unwrap();
        assert_eq!(create.path, "/api/chats/chat%2F1/pastes");
        assert_eq!(create.body.as_deref(), Some(r#"{"text":"big"}"#));
        assert_get_without_body(&saved_prompts(), "/api/prompts");
        let save = save_prompt(&json!({"name":"review","text":"Review {{file}}"})).unwrap();
        assert_eq!((save.method, save.path.as_str(), save.body.as_deref()), (Method::Post, "/api/prompts", Some(r#"{"name":"review","text":"Review {{file}}"}"#)));
        let save_existing = save_prompt(&json!({"id":"p1","name":"review","text":"again"})).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&save_existing.body.unwrap()).unwrap(), json!({"id":"p1","name":"review","text":"again"}));
        assert_eq!(delete_prompt("prompt/one").path, "/api/prompts/prompt%2Fone");
        assert_eq!(delete_prompt("prompt/one").method, Method::Delete);
        assert_eq!(delete_paste("c", "paste_1").path, "/api/chats/c/pastes/paste_1");
        assert_eq!(delete_paste("c", "paste_1").method, Method::Delete);
    }

    #[test]
    fn guest_link_routes() {
        // Ids are harness-scoped and may carry separators: every segment is escaped.
        assert_get_without_body(&guest_links("pi", "native/one"), "/api/guests/pi/native%2Fone");
        let create = create_guest_link("pi", "native/one", "ws-1").unwrap();
        assert_eq!((create.method, create.path.as_str()), (Method::Post, "/api/guests/pi/native%2Fone"));
        assert_eq!(serde_json::from_str::<Value>(create.body.as_deref().unwrap()).unwrap(), json!({"workspaceId":"ws-1"}));
        let revoke = revoke_guest_link("g/1");
        assert_eq!((revoke.method, revoke.path.as_str()), (Method::Delete, "/api/guests/g%2F1"));
        let send = send_guest_message("g1", "m/2").unwrap();
        assert_eq!((send.method, send.path.as_str(), send.body.as_deref()), (Method::Post, "/api/guests/g1/messages/m%2F2/send", Some("{}")));
        let dismiss = dismiss_guest_message("g1", "m2").unwrap();
        assert_eq!((dismiss.method, dismiss.path.as_str()), (Method::Post, "/api/guests/g1/messages/m2/dismiss"));
        let page = create_page_guest_link("bot", "owner/1", "a".repeat(32).as_str()).unwrap();
        assert_eq!(page.path, format!("/api/pages/bot/owner%2F1/{}/guests", "a".repeat(32)));
        assert_eq!(page.body.as_deref(), Some("{}"));
        let page_revoke = revoke_page_guest_link("room", "r1", "b".repeat(32).as_str(), "g9");
        assert_eq!((page_revoke.method, page_revoke.path.as_str()), (Method::Delete, format!("/api/pages/room/r1/{}/guests/g9", "b".repeat(32)).as_str()));
    }

    #[test]
    fn chain_replace_puts_the_whole_chain_to_the_chat() {
        let body = json!({"steps":[{"kind":"send","text":"later"}],"resume":true});
        let request = replace_chain("chat/1", &body).unwrap();
        assert_eq!((request.method, request.path.as_str()), (Method::Put, "/api/chats/chat%2F1/chain"));
        assert_eq!(serde_json::from_str::<Value>(request.body.as_deref().unwrap()).unwrap(), body);
    }

    #[test]
    fn compact_posts_to_the_chat_with_optional_instructions() {
        let plain = compact("chat/1", None).unwrap();
        assert_eq!((plain.method, plain.path.as_str(), plain.body.as_deref()), (Method::Post, "/api/chats/chat%2F1/compact", Some("{}")));
        assert_eq!(compact("c", Some("  ")).unwrap().body.as_deref(), Some("{}"));
        assert_eq!(compact("c", Some("keep the plan")).unwrap().body.as_deref(), Some(r#"{"instructions":"keep the plan"}"#));
    }

    #[test]
    fn settings_uses_get_and_put_with_only_the_given_patch() {
        assert_eq!(settings_get().method, Method::Get);
        assert_eq!(settings_get().path, "/api/settings");
        assert!(settings_get().body.is_none());
        let request = settings_save(&json!({"normalizerEnabled": true, "harnessesOff": ["grok"]})).unwrap();
        assert_eq!(request.method, Method::Put);
        assert_eq!(request.path, "/api/settings");
        assert_eq!(serde_json::from_str::<Value>(&request.body.unwrap()).unwrap(), json!({"normalizerEnabled":true,"harnessesOff":["grok"]}));
    }

    #[test]
    fn agents_routes_keep_their_verbs_paths_and_bodies() {
        let check = harness_check("fake/b").unwrap();
        assert_eq!((check.method, check.path.as_str()), (Method::Post, "/api/harnesses/fake%2Fb/check"));
        assert_eq!(check.body.as_deref(), Some("{}"));
        assert_eq!((setup(false).path.as_str(), setup(true).path.as_str()), ("/api/setup", "/api/setup?fresh=1"));
        assert_eq!(setup_save("skipped").unwrap().body.as_deref(), Some(r#"{"status":"skipped"}"#));
        let (start, stop) = (setup_sign_in("codex", true).unwrap(), setup_sign_in("codex", false).unwrap());
        assert_eq!((start.method, start.path.as_str()), (Method::Post, "/api/setup/agents/codex/sign-in"));
        assert_eq!((stop.method, stop.path.as_str()), (Method::Delete, "/api/setup/agents/codex/sign-in"));
        assert_eq!((awui_settings_get().method, awui_settings_get().path.as_str()), (Method::Get, "/api/awui/settings"));
        let save = awui_settings_save(&json!({"providers":{"litellm":{"baseUrl":"http://h:1/v1","api":"openai-completions","apiKey":"k"}}})).unwrap();
        assert_eq!((save.method, save.path.as_str()), (Method::Put, "/api/awui/settings"));
        assert_eq!(serde_json::from_str::<Value>(&save.body.unwrap()).unwrap()["providers"]["litellm"]["api"], "openai-completions");
        let registry = acp_registry();
        assert_eq!((registry.method, registry.path.as_str()), (Method::Get, "/api/settings/acp/registry"));
        let detect = acp_detect(&["gemini".to_string(), "claude-agent-acp".to_string()]).unwrap();
        assert_eq!((detect.method, detect.path.as_str()), (Method::Post, "/api/settings/acp/detect"));
        assert_eq!(serde_json::from_str::<Value>(&detect.body.unwrap()).unwrap(), json!({"commands":["gemini","claude-agent-acp"]}));
        let test = acp_test("gemini").unwrap();
        assert_eq!((test.method, test.path.as_str()), (Method::Post, "/api/settings/acp/test"));
        assert_eq!(serde_json::from_str::<Value>(&test.body.unwrap()).unwrap(), json!({"id":"gemini"}));
    }
}
