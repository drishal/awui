//! Stacked pull requests (`src/server/stacks.ts`). The ordered layers live in the
//! state folder. Merges run bottom-up with gh's merge-commit mode only, after a fresh
//! PR read, against the exact head commit that read reported, and never after a refusal.

use sha2::Digest;
use crate::workspaces::WorkspaceInfo;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAX_STACKS: usize = 50;
pub const MAX_LAYERS: usize = 12;
const CHECKS_TTL: Duration = Duration::from_secs(15);

/// One layer, newest first in a stack. The optional checkout belongs to this record;
/// the layer never names a project path itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    pub pr: u32,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default = "unknown_state")]
    pub state: String,
    pub base_branch: String,
    pub head_branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_id: Option<String>,
    #[serde(default)]
    pub checks: Vec<crate::github::Check>,
}

fn unknown_state() -> String { "UNKNOWN".to_string() }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stack {
    pub id: String,
    pub workspace_id: String,
    #[serde(default)]
    pub workspace_name: String,
    pub created_at: i64,
    pub base: String,
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_through: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refusal { pub pr: u32, pub message: String }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedLayer { pub stack: Stack, pub layer: Layer }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeResult {
    pub stack: Stack,
    pub merged_through: Option<u32>,
    pub refusal: Option<Refusal>,
    pub archive_refusals: Vec<Refusal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error { pub status: u16, pub code: &'static str, pub message: String }

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) }
}
impl std::error::Error for Error {}

fn error(status: u16, code: &'static str, message: impl Into<String>) -> Error { Error { status, code, message: message.into() } }
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }
fn internal() -> Error { error(500, "internal", "Internal error") }

/// Stack records in the state folder, behind one store-level mutation lock.
#[derive(Clone)]
pub struct PrStacks {
    tools: crate::github::Runner,
    file: PathBuf,
    records: Arc<Mutex<Vec<Stack>>>,
    mutations: Arc<tokio::sync::Mutex<()>>,
    busy: Arc<Mutex<HashSet<String>>>,
    checks_at: Arc<Mutex<HashMap<u32, Instant>>>,
}

impl PrStacks {
    pub fn open(tools: crate::github::Runner, file: &Path) -> Self {
        let records = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()).map(|raw| clean_records(&raw)).unwrap_or_default();
        Self { tools, file: file.to_path_buf(), records: Arc::new(Mutex::new(records)), mutations: Arc::new(tokio::sync::Mutex::new(())), busy: Arc::new(Mutex::new(HashSet::new())), checks_at: Arc::new(Mutex::new(HashMap::new())) }
    }

    pub fn in_memory(tools: crate::github::Runner) -> Self {
        Self { tools, file: PathBuf::new(), records: Arc::new(Mutex::new(Vec::new())), mutations: Arc::new(tokio::sync::Mutex::new(())), busy: Arc::new(Mutex::new(HashSet::new())), checks_at: Arc::new(Mutex::new(HashMap::new())) }
    }

    pub fn list(&self, workspace_id: &str) -> Vec<Stack> { self.records.lock().map(|records| records.iter().filter(|s| s.workspace_id == workspace_id).cloned().collect()).unwrap_or_default() }

    fn required(&self, id: &str) -> Result<Stack, Error> {
        self.records.lock().map_err(|_| internal())?.iter().find(|stack| stack.id == id).cloned()
            .ok_or_else(|| error(404, "no_stack", "No such pull-request stack; it may have been pruned"))
    }

    async fn write(&self, records: &[Stack]) -> Result<(), Error> { if self.file.as_os_str().is_empty() { return Ok(()); } crate::state::write_json(&self.file, records).await.map_err(|_| internal()) }

    /// A new stack has no layers yet. Only completed stacks are pruned for capacity.
    async fn create(&self, ws: &WorkspaceInfo, base: &str) -> Result<Stack, Error> {
        // add_layer holds the store mutation guard across creation and insertion.
        let stack = Stack { id: crate::worktrees::random_id(16, true), workspace_id: ws.id.clone(), workspace_name: ws.name.clone(), created_at: now_ms(), base: base.to_string(), layers: Vec::new(), merged_through: None, merged_at: None };
        let mut records = self.records.lock().map_err(|_| internal())?.clone();
        records.insert(0, stack.clone());
        while records.len() > MAX_STACKS {
            if let Some(at) = (0..records.len()).rev().find(|&at| !records[at].layers.iter().any(|l| matches!(l.state.as_str(), "OPEN" | "DRAFT"))) { records.remove(at); } else { break; }
        }
        self.write(&records).await?;
        *self.records.lock().map_err(|_| internal())? = records;
        Ok(stack)
    }

    /// Live titles, base branches and checks are read fresh for the panel. State saved
    /// earlier may be stale, but a failed detail read never changes or invents it.
    pub async fn view(&self, ws: &WorkspaceInfo, stack: &Stack) -> Result<Stack, Error> {
        let _held = self.mutations.lock().await;
        let mut stack = self.required(&stack.id)?;
        let mut changed = false;
        for layer in &mut stack.layers {
            if let Some(detail) = self.tools.detail(ws, layer.pr).await {
                if layer.state != detail.state { layer.state = detail.state; changed = true; }
                if !detail.title.is_empty() && detail.title != layer.title { layer.title = detail.title; changed = true; }
                if layer.base_branch != detail.base_ref_name { layer.base_branch = detail.base_ref_name; changed = true; }
                let recent = self.checks_at.lock().map_err(|_| internal())?.get(&layer.pr).is_some_and(|at| at.elapsed() < CHECKS_TTL);
                if !recent || layer.checks.is_empty() {
                    layer.checks = self.tools.checks_for(ws, layer.pr).await;
                    self.checks_at.lock().map_err(|_| internal())?.insert(layer.pr, Instant::now());
                }
            }
        }
        if changed { self.replace(stack.clone()).await?; }
        Ok(stack)
    }

    async fn replace(&self, stack: Stack) -> Result<(), Error> {
        let mut records = self.records.lock().map_err(|_| internal())?.clone();
        let at = records.iter().position(|s| s.id == stack.id).ok_or_else(|| error(404, "no_stack", "No such pull-request stack; it may have been pruned"))?;
        records[at] = stack;
        self.write(&records).await?;
        *self.records.lock().map_err(|_| internal())? = records;
        Ok(())
    }

    /// Select the project's current stack, creating its empty record only when needed.
    pub async fn add_layer(&self, ws: &WorkspaceInfo, first_stack: Option<Stack>, above: Option<u32>, base: Option<&str>, title: &str, body: &str, push: bool) -> Result<CreatedLayer, Error> {
        let _held = self.mutations.lock().await;
        let stack = match first_stack { Some(stack) => stack, None => self.create(ws, base.unwrap_or("main")).await? };
        // Re-read after the lock: concurrent starts must not select the same virtual stack.
        let mut stack = self.required(&stack.id)?;
        let status = self.tools.status(ws).await.map_err(|e| error(e.status, e.code, e.message))?;
        if !status.available { return Err(error(409, "github_unavailable", status.reason.unwrap_or_else(|| "gh is not logged in here".to_string()))); }
        let Some(head) = status.branch else { return Err(error(409, "detached_head", "Check out a branch before opening a stacked pull request")); };
        let target = match above {
            Some(pr) => {
                let detail = self.tools.detail(ws, pr).await.ok_or_else(|| error(404, "no_pr", format!("GitHub has no pull request #{pr} in this repository")))?;
                if detail.head_ref_name == head { return Err(error(409, "same_branch", format!("#{pr}'s head branch `{}` is checked out; stack its changes on another branch", detail.head_ref_name))); }
                detail.head_ref_name
            }
            None => {
                if base.unwrap_or(&stack.base) == head { return Err(error(409, "same_branch", format!("`{}` is checked out; a pull request needs another branch checked out", base.unwrap_or(&stack.base)))); }
                base.map(str::to_string).unwrap_or_else(|| stack.base.clone())
            }
        };
        if push { self.tools.push(ws).await.map_err(|e| error(e.status, e.code, e.message))?; }
        let created = self.tools.create(ws, &target, title, body, false).await.map_err(|e| error(e.status, e.code, e.message))?;
        let Some(pr) = pr_from_url(&created.url) else { return Err(error(502, "github_failed", "GitHub created no PR number in its URL; inspect the result with gh")); };
        let head = self.tools.git_read(Path::new(&ws.path), &["symbolic-ref", "--quiet", "--short", "HEAD"], &[]).await.ok().map(|name| name.trim().to_string()).filter(|name| !name.is_empty()).unwrap_or_default();
        let layer = Layer { pr, url: created.url, title: created.title, state: "OPEN".to_string(), base_branch: target, head_branch: head, worktree_id: None, checks: Vec::new() };

        stack.layers.insert(0, layer.clone());
        stack.layers.truncate(MAX_LAYERS);
        self.replace(stack.clone()).await?;
        Ok(CreatedLayer { stack, layer })
    }

    /// Merge through the oldest open layer first. A refusal becomes a result, not a
    /// thrown-away partial merge. Freshly merged elsewhere counts through without merging again.
    /// The optional archive runs only after a successful gh merge; its failure is isolated.
    pub async fn merge(&self, ws: &WorkspaceInfo, id: &str, archive: Option<&crate::worktrees::ManagedWorktrees>) -> Result<MergeResult, Error> {
        {
            let mut busy = self.busy.lock().map_err(|_| internal())?;
            if !busy.insert(ws.id.clone()) { return Err(error(409, "busy", "This project is already merging a stack; try again in a moment")); }
        }
        let result = self.merge_held(ws, id, archive).await;
        self.busy.lock().map_err(|_| internal())?.remove(&ws.id);
        result
    }

    async fn merge_held(&self, ws: &WorkspaceInfo, id: &str, archive: Option<&crate::worktrees::ManagedWorktrees>) -> Result<MergeResult, Error> {
        let _held = self.mutations.lock().await;
        let project = crate::project_operation_lock(crate::workspace_lock_name(&sha2::Sha256::digest(ws.path.as_bytes())));
        let _project_held = if archive.is_some() { Some(project.lock().await) } else { None };
        let mut stack = self.required(id)?;
        let mut merged_through = None;
        let mut refusal = None;
        let mut archive_refusals = Vec::new();
        let open: Vec<(usize, u32)> = stack.layers.iter().enumerate().filter(|(_, layer)| archive.is_some() || matches!(layer.state.as_str(), "OPEN"|"DRAFT")).map(|(at, layer)| (at, layer.pr)).rev().collect();
        for (at, pr) in open {
            let Some(fresh) = self.tools.detail(ws, pr).await else {
                refusal = Some(Refusal { pr, message: format!("GitHub has no pull request #{pr} any more") });
                break;
            };
            if fresh.state == "CLOSED" {
                refusal = Some(Refusal { pr, message: format!("#{pr} is CLOSED, so it cannot merge; nothing after it was touched") });
                break;
            }
            if fresh.state != "MERGED" && (fresh.base_ref_name != stack.base || fresh.head_ref_oid.len() != 40 || !fresh.head_ref_oid.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
                let message = if fresh.base_ref_name != stack.base { format!("#{pr} targets `{}`, not the stack's base `{}`; retarget it (`gh pr edit {pr} --base {}`) and merge the stack again, or merge it by hand", fresh.base_ref_name, stack.base, stack.base) } else { format!("GitHub has no valid head commit for #{pr}; nothing after it was touched") };
                refusal = Some(Refusal { pr, message });
                break;
            }
            if fresh.state != "MERGED" {
                if let Err(message) = self.tools.merge_at(ws, pr, &fresh.head_ref_oid).await {
                    refusal = Some(Refusal { pr, message });
                    break;
                }
            }
            let Some(layer) = stack.layers.get_mut(at) else { return Err(internal()); };
            layer.base_branch = fresh.base_ref_name;
            layer.state = "MERGED".to_string();
            merged_through = Some(pr);
            self.replace(stack.clone()).await?;
            let worktree_id = stack.layers[at].worktree_id.clone();
            if let (Some(trees), Some(worktree_id)) = (archive, worktree_id) {
                if let Err(problem) = trees.archive_merged_now(ws, &worktree_id, pr).await {
                    archive_refusals.push(Refusal { pr, message: problem.message });
                }
            }
        }
        if merged_through.is_some() {
            stack.merged_through = merged_through;
            stack.merged_at = Some(now_ms());
            self.replace(stack.clone()).await?;
        }
        Ok(MergeResult { stack, merged_through, refusal, archive_refusals })
    }

    pub async fn forget(&self, id: &str) -> Result<(), Error> {
        let _held = self.mutations.lock().await;
        self.required(id)?;
        let mut records = self.records.lock().map_err(|_| internal())?.clone();
        records.retain(|stack| stack.id != id);
        self.write(&records).await?;
        *self.records.lock().map_err(|_| internal())? = records;
        Ok(())
    }
}

fn pr_from_url(url: &str) -> Option<u32> {
    let (_, prefix) = url.rsplit_once("/pull/")?;
    let digits: String = prefix.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() { None } else { digits.parse().ok() }
}

/// One malformed hand-edited row loses only itself. Checks are normalized through
/// the same parser as live gh output, so saved rows cannot introduce unsafe links.
fn clean_records(raw: &serde_json::Value) -> Vec<Stack> {
    let mut stacks: Vec<Stack> = raw.as_array().into_iter().flatten().take(MAX_STACKS * 2).filter_map(|raw| {
        // A bad layer must not fail the stack's header before its own cleaner runs.
        let mut stack: Stack = serde_json::from_value({ let mut header = raw.clone(); header["layers"] = serde_json::Value::Array(Vec::new()); header }).ok()?;
        if stack.workspace_name.is_empty() { stack.workspace_name = raw.get("workspaceName").and_then(serde_json::Value::as_str).unwrap_or("").to_string(); }
        if stack.id.is_empty() || stack.workspace_id.is_empty() || stack.base.is_empty() { return None; }
        // Each layer drops out alone; a malformed sibling never discards its stack.
        let array = raw.get("layers").and_then(serde_json::Value::as_array); stack.layers = array.into_iter().flatten().take(MAX_LAYERS).filter_map(clean_layer).collect();
        Some(stack)
    }).collect();
    stacks.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    stacks.truncate(MAX_STACKS);
    let mut ids = std::collections::HashSet::new(); stacks.retain(|stack| ids.insert(stack.id.clone()));
    stacks
}

fn clean_layer(raw: &serde_json::Value) -> Option<Layer> {
    let mut layer: Layer = serde_json::from_value(raw.clone()).ok()?;
    if layer.pr < 1 || layer.base_branch.is_empty() || layer.head_branch.is_empty() || !crate::github::parse_detail(&serde_json::json!({
        "url": layer.url, "baseRefName": layer.base_branch, "headRefName": layer.head_branch, "headRefOid": "0000000000000000000000000000000000000000",
    }).to_string()).is_some_and(|detail| detail.url == layer.url) { return None; }
    if layer.worktree_id.as_deref().is_some_and(str::is_empty) { layer.worktree_id = None; }
    layer.checks = crate::github::parse_checks(&serde_json::to_string(&layer.checks).ok()?);

    Some(layer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistence_drops_only_malformed_rows_and_clips_checks_and_layers() {
        let raw = serde_json::json!([
            { "id":"s", "workspaceId":"w", "createdAt":2, "base":"main", "layers":[
                { "pr":2, "url":"https://github.com/o/r/pull/2", "baseBranch":"main", "headBranch":"a", "checks":[{"name":"tests","state":"pass","link":"file:///bad"}] },
                null, { "pr":0, "url":"https://github.com/o/r/pull/0", "baseBranch":"main", "headBranch":"a" }
            ] },
            { "id":"bad", "workspaceId":"w", "createdAt":3, "base":"main", "layers":[{"pr":1,"url":"file:///unsafe","baseBranch":"main","headBranch":"a"}] },
            null
        ]);
        let stacks = clean_records(&raw);
        assert!(clean_layer(&raw[0]["layers"][0]).is_some());
        assert_eq!(stacks.len(), 2, "{stacks:?}");
        assert_eq!(stacks[0].id, "bad");
        assert!(stacks[0].layers.is_empty());
        assert_eq!(stacks[1].layers[0].checks[0].link, None);
        assert_eq!(pr_from_url("https://github.com/o/r/pull/42"), Some(42));
        assert_eq!(pr_from_url("https://github.com/o/r/else/42"), None);
    }
}
