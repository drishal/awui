//! HTTP endpoint construction, shared by native and browser transports. Credentials and
//! retries are deliberately excluded: transports own transport-specific state.
use crate::http::{ApiError, Method, Req, path_segment};
use crate::types::{InteractionAnswer, ResumeOptions};
use serde_json::{Value, json};

pub fn health() -> Req { Req::get("/api/health") }
pub fn sessions() -> Req { Req::get("/api/sessions") }
pub fn bootstrap() -> Req { Req::get("/api/bootstrap") }
pub fn theme() -> Req { Req::get("/api/theme") }
pub fn open_workspace(path: &str) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/workspaces/open", &json!({ "path": path })) }
pub fn create_chat(body: &Value) -> Result<Req, ApiError> { Req::json(Method::Post, "/api/chats", body) }
pub fn resume_chat(harness_id: &str, workspace_id: &str, session_id: &str, options: &ResumeOptions) -> Result<Req, ApiError> {
    let mut body = json!({ "harnessId": harness_id, "workspaceId": workspace_id, "sessionId": session_id });
    if options.reclaim { body["reclaim"] = json!(true); }
    if options.ignore_herdr { body["ignoreHerdr"] = json!(true); }
    Req::json(Method::Post, "/api/chats/resume", &body)
}
pub fn get_chat(chat_id: &str) -> Req { Req::get(format!("/api/chats/{}", path_segment(chat_id))) }
pub fn send_message(chat_id: &str, text: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/messages", path_segment(chat_id)), &json!({ "text": text }))
}
pub fn stop(chat_id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/abort", path_segment(chat_id)), &json!({})) }
pub fn answer_request(chat_id: &str, request_id: &str, answer: &InteractionAnswer) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/chats/{}/requests/{}", path_segment(chat_id), path_segment(request_id)), &json!({ "answer": answer }))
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
pub fn close(chat_id: &str) -> Result<Req, ApiError> { Req::json(Method::Post, format!("/api/chats/{}/dispose", path_segment(chat_id)), &json!({})) }
/// Project-relative source paths for a file picker, bounded by the server's own file query.
pub fn project_files(workspace_id: &str, query: &str) -> Req { Req::get(format!("/api/workspaces/{}/files", path_segment(workspace_id))).with_query("q", query) }
/// One project-relative source file; the server resolves and confines the path inside its workspace.
pub fn project_file(workspace_id: &str, path: &str) -> Req { Req::get(format!("/api/workspaces/{}/file", path_segment(workspace_id))).with_query("path", path) }
/// Tokens and cost across sessions for the last `days` days (1-90), by day, harness, model and chat.
pub fn usage_report(days: u32) -> Req { Req::get("/api/usage").with_query("days", days.to_string()) }
