//! Bounded GitHub workflows using the machine's own `gh` authentication and
//! the repository's actual remote (`src/server/github.ts`). Credentials are
//! never read, stored or returned. The runner takes both program paths so an
//! HTTP test can use its own stand-in without changing the process's PATH.

use crate::workspaces::WorkspaceInfo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The branch, upstream and remote as git reports them, with gh's availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u64,
    #[serde(rename = "remoteUrl")]
    pub remote_url: Option<String>,
}

/// One check state as `gh pr checks --json` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub state: String,
    pub link: Option<String>,
}

/// The branch's current PR, or no PR rather than a transport-level failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PullRequest {
    pub url: String,
    pub title: String,
    pub state: String,
    #[serde(rename = "isDraft")]
    pub is_draft: bool,
}
/// One PR's live branches and head commit, as the checkout and stack flows act on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PullRequestDetail {
    pub url: String,
    pub title: String,
    pub state: String,
    #[serde(rename = "isDraft")]
    pub is_draft: bool,
    #[serde(rename = "baseRefName")]
    pub base_ref_name: String,
    #[serde(rename = "headRefName")]
    pub head_ref_name: String,
    #[serde(rename = "headRefOid")]
    pub head_ref_oid: String,
}

/// The confirmation a successful `gh pr create` returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreatedPullRequest {
    pub url: String,
    pub title: String,
    pub base: String,
}

/// A refusal with the status and code the TypeScript route sends. Other process
/// errors become a generic 500, not a document that could disclose credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl Error {
    fn new(status: u16, code: &'static str, message: &str) -> Self {
        Self { status, code, message: message.to_string() }
    }
}

fn internal(error: impl std::fmt::Display) -> Error {
    // Do not copy a tool's diagnostics into a log here. The caller gets the same
    // generic failure the TypeScript error middleware gives a non-ChatError.
    let _ = error;
    Error::new(500, "internal", "Internal error")
}

fn conflict(code: &'static str, message: &str) -> Error {
    Error::new(409, code, message)
}

/// Explicit executable paths: `gh` and `git` normally resolve through PATH;
/// tests may instead supply one stand-in for each command.
#[derive(Debug, Clone)]
pub struct Runner {
    pub gh: PathBuf,
    pub git: PathBuf,
}

impl Default for Runner {
    fn default() -> Self {
        Self { gh: PathBuf::from("gh"), git: PathBuf::from("git") }
    }
}

impl Runner {
    pub fn new(gh: impl Into<PathBuf>, git: impl Into<PathBuf>) -> Self {
        Self { gh: gh.into(), git: git.into() }
    }

    /// Run gh without prompting, within 30 seconds and a 4 MiB output bound.
    /// Exit 8 from `pr checks` means no reported checks, not a credential fault.
    pub async fn gh(&self, cwd: &Path, args: &[&str]) -> Result<String, crate::git::Error> {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        let output = crate::git::run_gh(
            &self.gh,
            cwd,
            &args,
            crate::git::Options { timeout: Duration::from_secs(30), ok_exit: &[8], max_output: 4 * 1024 * 1024, input: None, index_file: None},
        )
        .await?;
        Ok(crate::git::text(&output))
    }

    pub async fn git(&self, cwd: &Path, args: &[&str], options: crate::git::Options<'_>) -> Result<String, crate::git::Error> {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        crate::git::run(&self.git, cwd, &args, options).await.map(|output| crate::git::text(&output))
    }

    pub(crate) async fn git_read(&self, cwd: &Path, args: &[&str], ok_exit: &[i32]) -> Result<String, crate::git::Error> {
        self.git(cwd, args, crate::git::Options { timeout: Duration::from_secs(5), ok_exit, ..Default::default() }).await
    }

    /// A detached HEAD is a valid reading: gh still decides whether it can push.
    pub async fn status(&self, workspace: &WorkspaceInfo) -> Result<Status, Error> {
        let path = Path::new(&workspace.path);
        let branch = self.git_read(path, &["symbolic-ref", "--quiet", "--short", "HEAD"], &[]).await.ok()
            .map(|out| out.trim().to_string()).filter(|name| !name.is_empty());
        let upstream = non_empty(self.git_read(path, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"], &[1, 128]).await.map_err(internal)?);
        let ahead = if upstream.is_some() {
            self.git_read(path, &["rev-list", "--count", "@{upstream}..HEAD"], &[1]).await.map_err(internal)?.trim().parse().unwrap_or(0)
        } else {
            0
        };
        // Exit 2 names a missing origin; that is a project without a remote, not a failure.
        let remote_url = non_empty(self.git_read(path, &["remote", "get-url", "origin"], &[1, 2]).await.map_err(internal)?);
        match self.gh(path, &["auth", "status"]).await {
            Ok(_) => Ok(Status { available: true, reason: None, branch, upstream, ahead, remote_url }),
            Err(error) => Ok(Status { available: false, reason: Some(error.message), branch, upstream, ahead, remote_url }),
        }
    }

    /// Push only the checked-out local branch. Never guess another repository or branch.
    pub async fn push(&self, workspace: &WorkspaceInfo) -> Result<Value, Error> {
        let status = self.status(workspace).await?;
        require_available(&status)?;
        let Some(branch) = status.branch.as_deref() else {
            return Err(conflict("detached_head", "Check out a branch before pushing it"));
        };
        if status.upstream.is_none() && status.remote_url.is_none() {
            return Err(conflict("no_remote", "This repository has no origin remote to push to"));
        }
        let path = Path::new(&workspace.path);
        let args = if status.upstream.is_some() { vec!["push"] } else { vec!["push", "--set-upstream", "origin", branch] };
        self.git(path, &args, crate::git::Options { timeout: Duration::from_secs(60), ..Default::default() }).await.map_err(internal)?;
        let upstream = non_empty(self.git_read(path, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"], &[1, 128]).await.map_err(internal)?);
        let remote = status.upstream.clone().unwrap_or_else(|| format!("origin/{branch}"));
        let mut answer = serde_json::to_value(status).map_err(internal)?;
        answer["upstream"] = json!(upstream);
        answer["ahead"] = json!(0);
        answer["remote"] = json!(remote);
        Ok(answer)
    }

    /// Let gh use its own signed-in repository; no account or URL heuristic here.
    pub async fn create(&self, workspace: &WorkspaceInfo, base: &str, title: &str, body: &str, draft: bool) -> Result<CreatedPullRequest, Error> {
        if base.is_empty() || title.is_empty() || title.encode_utf16().count() > 200 || body.encode_utf16().count() > 20_000 {
            return Err(Error::new(400, "invalid_request", "A PR needs a base branch, a title up to 200 characters, and a bounded description"));
        }
        let status = self.status(workspace).await?;
        require_available(&status)?;
        let Some(branch) = status.branch.as_deref() else {
            return Err(conflict("detached_head", "Check out a branch before creating a PR"));
        };
        // Draft is explicit: the panel's ordinary create does not request it.
        let mut args = vec!["pr", "create", "--base", base, "--title", title, "--body", body, "--head", branch];
        if draft {
            args.push("--draft");
        }
        let output = self.gh(Path::new(&workspace.path), &args).await.map_err(internal)?;
        let url = output.trim().lines().rev().find(|line| https(line)).map(str::to_string)
            .ok_or_else(|| Error::new(502, "github_failed", "GitHub created no PR URL; inspect the result with gh"))?;
        Ok(CreatedPullRequest { url, title: title.to_string(), base: base.to_string() })
    }

    /// The current PR, or null for no PR, a malformed answer, or gh refusing.
    pub async fn current(&self, workspace: &WorkspaceInfo) -> Option<PullRequest> {
        let output = self.gh(Path::new(&workspace.path), &["pr", "view", "--json", "url,title,state,isDraft"]).await.ok()?;
        parse_current(&output)
    }

    /// One numbered PR, not the checkout's possibly different branch. A missing or
    /// malformed answer is no PR: an archive or merge must never guess its identity.
    pub async fn detail(&self, workspace: &WorkspaceInfo, pr: u32) -> Option<PullRequestDetail> {
        let number = pr.to_string();
        let output = self.gh(Path::new(&workspace.path), &["pr", "view", &number, "--json", "url,title,state,isDraft,baseRefName,headRefName,headRefOid"]).await.ok()?;
        parse_detail(&output)
    }

    /// A numbered PR's checks. No reported checks is an empty list, not an invented state.
    pub async fn checks_for(&self, workspace: &WorkspaceInfo, pr: u32) -> Vec<Check> {
        let number = pr.to_string();
        self.gh(Path::new(&workspace.path), &["pr", "checks", &number, "--json", "name,state,link,bucket"])
            .await.map(|raw| parse_checks(&raw)).unwrap_or_default()
    }

    /// gh's merge command, naming the exact head just read. Never squash, rebase,
    /// delete a branch, or let a later unseen commit join the reviewed merge.
    pub async fn merge_at(&self, workspace: &WorkspaceInfo, pr: u32, head: &str) -> Result<(), String> {
        let number = pr.to_string();
        self.gh(Path::new(&workspace.path), &["pr", "merge", &number, "--merge", "--match-head-commit", head]).await.map(|_| ()).map_err(|error| error.message)
    }

    /// Checks of the checked-out branch's PR. Absence is an empty list, while a
    /// remote outside GitHub is the refusal the panel turns into explanatory text.
    pub async fn checks(&self, workspace: &WorkspaceInfo) -> Result<Vec<Check>, Error> {
        let path = Path::new(&workspace.path);
        let result = self.gh(path, &["pr", "checks", "--json", "name,state,link,bucket"]).await;
        let raw = match result {
            Ok(raw) => raw,
            Err(error) if no_pull_request(&error.message) => "[]".to_string(),
            Err(error) if no_github_remote(&error.message) => return Err(no_remote_error()),
            Err(error) => return Err(internal(error)),
        };
        Ok(parse_checks(&raw))
    }
    /// A failing workflow run's real log, bounded by the ordinary gh process cap.
    pub async fn run_log(&self, ws: &WorkspaceInfo, run_id: &str) -> Result<String, crate::git::Error> {
        self.gh(Path::new(&ws.path), &["run", "view", run_id, "--log-failed"]).await
    }
}

fn non_empty(output: String) -> Option<String> {
    let trimmed = output.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn require_available(status: &Status) -> Result<(), Error> {
    if status.available {
        Ok(())
    } else {
        Err(conflict("github_unavailable", status.reason.as_deref().unwrap_or("gh is not logged in here")))
    }
}

fn https(text: &str) -> bool {
    text.get(..8).is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
}

/// Only an HTTPS URL from gh's JSON names a PR; defaulting every other field
/// preserves the reference's useful partial-answer behaviour.
pub fn parse_current(raw: &str) -> Option<PullRequest> {
    let doc: Value = serde_json::from_str(raw).ok()?;
    let url = doc.get("url")?.as_str().filter(|url| https(url))?;
    Some(PullRequest {
        url: url.to_string(),
        title: doc.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
        state: doc.get("state").and_then(Value::as_str).unwrap_or("UNKNOWN").to_string(),
        is_draft: doc.get("isDraft").and_then(Value::as_bool) == Some(true),
    })
}

/// Keep the exact commit alongside the branch names. Losing the commit would leave
/// checkout-pr unable to distinguish a fork's same-named branch from the PR itself.
pub fn parse_detail(raw: &str) -> Option<PullRequestDetail> {
    let doc: Value = serde_json::from_str(raw).ok()?;
    let url = doc.get("url")?.as_str().filter(|url| https(url))?;
    let base = doc.get("baseRefName")?.as_str()?;
    let head = doc.get("headRefName")?.as_str()?;
    let oid = doc.get("headRefOid")?.as_str()?;
    if oid.len() != 40 || !oid.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
        return None;
    }
    Some(PullRequestDetail {
        url: url.to_string(),
        title: doc.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
        state: doc.get("state").and_then(Value::as_str).unwrap_or("UNKNOWN").to_string(),
        is_draft: doc.get("isDraft").and_then(Value::as_bool) == Some(true),
        base_ref_name: base.to_string(),
        head_ref_name: head.to_string(),
        head_ref_oid: oid.to_string(),
    })
}
/// Normalize both gh's recent `bucket` and its older `state` spelling. Never
/// invent a name or a link; names are clipped to the same 120 UTF-16 code units.
pub fn parse_checks(raw: &str) -> Vec<Check> {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(raw) else { return Vec::new() };
    entries
        .iter()
        .filter_map(|entry| {
            let entry = entry.as_object()?;
            let name = entry.get("name").and_then(Value::as_str).filter(|name| !name.is_empty())?;
            let state = entry.get("bucket").and_then(Value::as_str)
                .or_else(|| entry.get("state").and_then(Value::as_str)).unwrap_or("unknown").to_string();
            let link = entry.get("link").and_then(Value::as_str).filter(|link| https(link)).map(str::to_string);
            Some(Check { name: utf16_prefix(name, 120), state, link })
        })
        .collect()
}

fn utf16_prefix(text: &str, cap: usize) -> String {
    let mut out = String::new();
    let mut units = 0;
    for ch in text.chars() {
        units += ch.len_utf16();
        if units > cap {
            break;
        }
        out.push(ch);
    }
    out
}

fn no_pull_request(message: &str) -> bool {
    let text = message.to_ascii_lowercase();
    text.contains("no pull requests found") || text.contains("not found")
}

fn no_github_remote(message: &str) -> bool {
    let text = message.to_ascii_lowercase();
    ["no git remotes found", "none of the git remotes", "known github host"].iter().any(|needle| text.contains(needle))
}

fn no_remote_error() -> Error {
    conflict("no_github_remote", "This project has no GitHub remote, so there is no pull request or check to show")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_accept_gh_buckets_without_inventing_fields() {
        let checks = parse_checks(r#"[{"name":"unit","bucket":"pass","link":"https://github.com/o/r/runs/1"},{"name":"lint","state":"FAILURE"},{"name":"unknown","link":"file:///tmp/out"},{"name":""},null,{"name":"é😀","bucket":"pending"}]"#);
        assert_eq!(checks, vec![
            Check { name: "unit".into(), state: "pass".into(), link: Some("https://github.com/o/r/runs/1".into()) },
            Check { name: "lint".into(), state: "FAILURE".into(), link: None },
            Check { name: "unknown".into(), state: "unknown".into(), link: None },
            Check { name: "é😀".into(), state: "pending".into(), link: None },
        ]);
        assert!(parse_checks("not JSON").is_empty());
        assert!(parse_checks("{}").is_empty());
    }

    #[test]
    fn a_check_name_is_clipped_in_utf16_units_without_splitting_a_character() {
        let name = format!("{}😀", "a".repeat(119));
        let checks = parse_checks(&serde_json::to_string(&json!([{ "name": name, "state": "pass" }])).unwrap());
        // A pair split at 120 cannot be a Rust string: stop before it, never emit a lone surrogate.
        assert_eq!(checks[0].name.encode_utf16().count(), 119);
        assert_eq!(checks[0].name.chars().count(), 119);
    }

    #[test]
    fn a_pr_requires_https_and_has_the_references_defaults() {
        assert_eq!(parse_current(r#"{"url":"https://github.com/o/r/pull/2"}"#).unwrap(), PullRequest { url: "https://github.com/o/r/pull/2".into(), title: String::new(), state: "UNKNOWN".into(), is_draft: false });
        assert!(parse_current(r#"{"url":"git@github.com:o/r/pull/2"}"#).is_none());
        assert!(parse_current("null").is_none());
        assert!(parse_current("{").is_none());
    }
}
