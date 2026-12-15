//! Managed Git worktrees and a project's own `awui.yml`, as the worktree picker reads them
//! (`src/shared/protocol.ts`'s `WorktreeInfo`, `WorktreeCreated`, `ProjectConfigStatus`, `RunResult`, and `worktrees.ts`'
//! routes). A worktree path is always server-owned: the client names a task name, a base, or a pull request number, and
//! the server resolves the rest. The setup command runs only after a person has trusted that exact file version.
use crate::http::{ApiError, Method, Req, path_segment};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

/// One managed checkout: its opaque id, the server-owned path, the branch it holds, and its fork point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub id: String,
    pub path: String,
    pub branch: String,
    pub base: String,
    /// Epoch milliseconds, a JavaScript number.
    pub created_at: f64,
    /// The pull request this checkout tracks (a checkout-pr tree); absent for a task checkout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u32>,
}

/// One entry the project's `.worktreeinclude` named but did not seed, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedSkip {
    pub path: String,
    pub reason: String,
}

/// What a new managed worktree was seeded with (`WorktreeSeedReport`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeSeedReport {
    /// Gitignored files and small folders copied into the new tree.
    pub copied: Vec<String>,
    /// Large gitignored folders symlinked into the new tree.
    pub linked: Vec<String>,
    /// Entries the file listed that were not seeded, each with why.
    pub skipped: Vec<SeedSkip>,
    /// Skipped entries past the report's cap that are not listed.
    pub more: f64,
}

/// One created worktree together with what was seeded into it, and the setup run when one was asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeCreated {
    #[serde(flatten)]
    pub info: WorktreeInfo,
    #[serde(default)]
    pub seeded: WorktreeSeedReport,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<RunResult>,
}

/// `GET /api/workspaces/:id/worktrees`'s answer: the project's own records, only while each folder still exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeList {
    pub worktrees: Vec<WorktreeInfo>,
}

/// One shell command's bounded result (`RunResult`). A null exit code means the shell never started or a signal ended it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub exit_code: Option<i32>,
    pub output: String,
    pub truncated: bool,
    pub timed_out: bool,
    pub duration_ms: f64,
}

/// The settings `awui.yml` may name (`ProjectConfigStatus.config`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectConfigSettings {
    /// The base ref a new worktree starts from unless the person picks another.
    pub base: Option<String>,
    /// Project-relative gitignored folders and files symlinked into a new worktree.
    pub shared: Option<Vec<String>>,
    /// One command the picker can run in a worktree, by hand, once the file is trusted.
    pub setup: Option<String>,
    /// Named prompt skills (text only) this file declares.
    pub skills: Option<BTreeMap<String, String>>,
}

/// A project's own `awui.yml` as the picker shows it: the version's hash, what it asks for, and whether this
/// exact version is trusted. Its `setup` command runs only from an explicit request after that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfigStatus {
    /// Always `awui.yml`: the filename is fixed, so a repository cannot point awui elsewhere.
    pub file: String,
    /// The file's sha256, cut short: the version trust is keyed on.
    pub hash: String,
    pub trusted: bool,
    pub config: ProjectConfigSettings,
    /// Why the file's settings cannot be used (bad YAML, an unknown key, a path that leaves the project).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// `GET /api/workspaces/:id/project-config`'s answer; null when the project has no file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfigReply {
    #[serde(default)]
    pub config: Option<ProjectConfigStatus>,
}

/// The project's managed checkouts. Worktree paths stay server-owned.
pub fn worktrees(workspace_id: &str) -> Req { Req::get(format!("/api/workspaces/{}/worktrees", path_segment(workspace_id))) }

/// Create one managed checkout at `base`; `setup` asks the server to run the project's trusted setup command there.
pub fn create_worktree(workspace_id: &str, name: &str, base: &str, setup: bool) -> Result<Req, ApiError> {
    let mut body = json!({ "name": name, "base": base });
    if setup { body["setup"] = json!(true); }
    Req::json(Method::Post, format!("/api/workspaces/{}/worktrees", path_segment(workspace_id)), &body)
}

/// Run the trusted `awui.yml` setup command in one of this project's own checkouts.
pub fn setup_worktree(workspace_id: &str, tree_id: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/worktrees/{}/setup", path_segment(workspace_id), path_segment(tree_id)), &json!({}))
}

/// Remove one managed checkout; the server refuses a dirty tree.
pub fn prune_worktree(workspace_id: &str, tree_id: &str) -> Req { Req::delete(format!("/api/workspaces/{}/worktrees/{}", path_segment(workspace_id), path_segment(tree_id))) }

/// Check out an existing pull request's head into a new managed tree; the head is looked up server-side.
pub fn checkout_pr(workspace_id: &str, pr: u32, name: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/worktrees/checkout-pr", path_segment(workspace_id)), &json!({ "pr": pr, "name": name }))
}

/// The project's checked-in `awui.yml` status, or null when it has none.
pub fn project_config(workspace_id: &str) -> Req { Req::get(format!("/api/workspaces/{}/project-config", path_segment(workspace_id))) }

/// Trust one exact version of the project's `awui.yml`, named by the hash the picker was shown.
pub fn trust_project_config(workspace_id: &str, hash: &str) -> Result<Req, ApiError> {
    Req::json(Method::Post, format!("/api/workspaces/{}/project-config/trust", path_segment(workspace_id)), &json!({ "hash": hash }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_create_answer_with_its_seed_report_and_setup_run() {
        let created: WorktreeCreated = serde_json::from_value(json!({
            "id": "w1", "path": "/p/.awui/worktrees/fix-1a2b3c4d", "branch": "fix", "base": "main", "createdAt": 1_700_000_000_000u64,
            "workspace": { "id": "ws2", "path": "/p/.awui/worktrees/fix-1a2b3c4d", "name": "p-fix" },
            "seeded": { "copied": [".env"], "linked": ["node_modules"], "skipped": [{ "path": "../x", "reason": "outside the project" }], "more": 2 },
            "setup": { "exitCode": 0, "output": "done", "truncated": false, "timedOut": false, "durationMs": 12.5 }
        })).unwrap();
        assert_eq!(created.info.branch, "fix");
        assert_eq!(created.info.pr, None);
        assert_eq!(created.seeded.linked, vec!["node_modules".to_string()]);
        assert_eq!(created.seeded.skipped[0].reason, "outside the project");
        assert_eq!(created.setup.as_ref().map(|run| run.exit_code), Some(Some(0)));
    }

    #[test]
    fn reads_a_checkout_pr_row_and_a_null_project_config() {
        let list: WorktreeList = serde_json::from_value(json!({ "worktrees": [{ "id": "w2", "path": "/p/.awui/worktrees/pr-42", "branch": "pr-42", "base": "abc", "createdAt": 2, "pr": 42 }] })).unwrap();
        assert_eq!(list.worktrees[0].pr, Some(42));
        let reply: ProjectConfigReply = serde_json::from_value(json!({ "config": null })).unwrap();
        assert_eq!(reply.config, None);
        let status: ProjectConfigStatus = serde_json::from_value(json!({
            "file": "awui.yml", "hash": "0123456789abcdef", "trusted": true,
            "config": { "base": "main", "shared": ["node_modules"], "setup": "npm ci" }
        })).unwrap();
        assert_eq!(status.config.setup.as_deref(), Some("npm ci"));
        assert_eq!(status.problem, None);
    }

    #[test]
    fn names_every_route_and_its_body() {
        assert_eq!(worktrees("ws 1").path, "/api/workspaces/ws%201/worktrees");
        let create = create_worktree("ws", "fix-sidebar", "main", true).unwrap();
        assert_eq!((create.method, create.path.as_str()), (Method::Post, "/api/workspaces/ws/worktrees"));
        assert_eq!(create.body.as_deref(), Some(r#"{"name":"fix-sidebar","base":"main","setup":true}"#));
        let plain = create_worktree("ws", "fix", "HEAD", false).unwrap();
        assert_eq!(plain.body.as_deref(), Some(r#"{"name":"fix","base":"HEAD"}"#));
        assert_eq!(setup_worktree("ws", "w1").unwrap().path, "/api/workspaces/ws/worktrees/w1/setup");
        assert_eq!(prune_worktree("ws", "w1").path, "/api/workspaces/ws/worktrees/w1");
        assert_eq!(checkout_pr("ws", 42, "pr-42").unwrap().body.as_deref(), Some(r#"{"pr":42,"name":"pr-42"}"#));
        assert_eq!(project_config("ws").path, "/api/workspaces/ws/project-config");
        let trust = trust_project_config("ws", "0123456789abcdef").unwrap();
        assert_eq!((trust.method, trust.path.as_str()), (Method::Post, "/api/workspaces/ws/project-config/trust"));
        assert_eq!(trust.body.as_deref(), Some(r#"{"hash":"0123456789abcdef"}"#));
    }
}
