//! HTTP endpoint construction, shared by native and browser transports. Credentials and
//! retries are deliberately excluded: transports own transport-specific state.
use crate::http::{ApiError, Method, Req, path_segment};
use crate::types::{InteractionAnswer, PrCreateRequest, ResumeOptions};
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
