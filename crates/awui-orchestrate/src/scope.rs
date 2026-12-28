//! The delegated worker's write-scope guard: project-relative globs, a private scratch
//! directory, and repository moves. The chat boundary judges before answering an approval;
//! settled calls use the same functions so its wording and counts cannot disagree. Filesystem
//! reads only resolve symlinks; this module never writes or executes anything.

use std::{collections::BTreeSet, env, path::{Component, Path, PathBuf}};
use serde::Serialize;
use serde_json::Value;

use crate::TaskScope;

pub const MAX_WRITE_SCOPE_GLOBS: usize = 8;
pub const MAX_GLOB_CHARS: usize = 128;
pub const MAX_SCOPE_RECENT: usize = 8;
const MAX_PATH_BYTES: usize = 4096;
const MAX_REQUEST_PATHS: usize = 8;
const REPO_MOVE_WHY: &str = "repo moves (git commit/push/branch) are not part of this task's scope";
pub const ENVELOPE_BEGIN: &str = "<<<AWUI_BOARD_CONTROL";
pub const ENVELOPE_END: &str = "AWUI_BOARD_CONTROL";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCategory { Read, Edit, Write, Command, Search, Web, Agent, Other }

#[derive(Debug, Clone)]
pub struct ScopeGuard {
    pub scope: TaskScope,
    pub workspace_path: PathBuf,
    /// The harness permits pre-emptive answers; otherwise observations are detect-only.
    pub prevent: bool,
    pub detect: bool,
}
pub fn make_guard(scope: Option<TaskScope>, workspace_path: impl Into<PathBuf>, prevent: bool, detect: bool) -> Option<ScopeGuard> {
    scope.map(|scope| ScopeGuard { scope, workspace_path: workspace_path.into(), prevent, detect })
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max { return text.into(); }
    format!("{}…", text.chars().take(max.saturating_sub(1)).collect::<String>())
}

/// Trim and deduplicate assignment globs. The Zod argument schema owns the count and size;
/// normalization only rejects `..`, which could never match a normalized real path.
pub fn normalize_scope(globs: Option<&[String]>) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for glob in globs.unwrap_or_default() {
        let trimmed = glob.trim();
        if trimmed.is_empty() { continue; }
        if trimmed.contains("..") { return Err(format!("writeScope pattern \"{}\" holds \"..\"; name paths inside the project", clip(trimmed, 64))); }
        if !out.iter().any(|existing| existing == trimmed) { out.push(trimmed.into()); }
    }
    Ok(out)
}

pub fn scratch_dir_for(workspace_path: impl AsRef<Path>, task_id: &str) -> PathBuf {
    absolute(&workspace_path.as_ref().join(".awui").join("scratch").join(task_id))
}

/// Lexical equivalent of node:path.resolve for paths used by this guard.
fn absolute(path: &Path) -> PathBuf {
    let source = if path.is_absolute() { path.to_path_buf() } else { env::current_dir().unwrap_or_else(|_| PathBuf::from("/")).join(path) };
    let mut out = PathBuf::new();
    for component in source.components() {
        match component {
            Component::RootDir | Component::Prefix(_) => out.push(component.as_os_str()),
            Component::CurDir => {},
            Component::ParentDir => { out.pop(); },
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

/// Resolve the deepest existing ancestor and append the missing suffix. A symlink outside the
/// workspace therefore fails even when a new child path does not exist yet.
fn real_path(path: &str, workspace: &Path) -> PathBuf {
    let input = Path::new(path);
    let joined;
    let abs = absolute(if input.is_absolute() { input } else { joined = workspace.join(input); &joined });
    let mut at = abs.clone();
    let mut rest = Vec::new();
    loop {
        match dunce::canonicalize(&at) {
            Ok(real) => {
                let mut out = real;
                for component in rest.iter().rev() { out.push(component); }
                return out;
            },
            Err(_) => {
                let Some(parent) = at.parent() else { return abs; };
                if parent == at { return abs; }
                if let Some(name) = at.file_name() { rest.push(name.to_os_string()); }
                at = parent.to_path_buf();
            },
        }
    }
}
pub fn relative_to_workspace(path: &str, workspace_path: impl AsRef<Path>) -> Option<String> {
    if path.len() > MAX_PATH_BYTES { return None; }
    let input = Path::new(path);
    let workspace = workspace_path.as_ref();
    let joined;
    let abs = absolute(if input.is_absolute() { input } else { joined = workspace.join(input); &joined });
    let base = absolute(workspace);
    if abs == base { return Some(String::new()); }
    abs.strip_prefix(base).ok().map(|relative| relative.to_string_lossy().replace('\\', "/"))
}
fn real_relative(path: &str, workspace: &Path) -> Option<String> {
    relative_to_workspace(&real_path(path, workspace).to_string_lossy(), workspace)
}
fn inside_dir(path: &str, dir: &Path, workspace: &Path) -> bool {
    if path.len() > MAX_PATH_BYTES { return false; }
    let abs = real_path(path, workspace);
    let base = real_path(&dir.to_string_lossy(), workspace);
    abs == base || abs.starts_with(base)
}

pub fn scope_words(scope: &TaskScope) -> String {
    let words;
    clip(if scope.globs.is_empty() { "the whole project" } else { words = scope.globs.join(", "); &words }, 160)
}

/// The shared TypeScript matcher treats `**` as ordinary stars unless it is immediately followed
/// by `/`. `src/**` therefore matches exactly direct children of src, not arbitrary descendants.
#[derive(Clone, Debug)]
enum GlobToken { Star, Any, Literal(char), OptionalPath }
fn glob_tokens(glob: &str) -> Vec<GlobToken> {
    let mut pattern = glob.trim().strip_prefix("./").unwrap_or(glob.trim()).to_string();
    if pattern.ends_with('/') { pattern.push_str("**"); }
    let chars = pattern.chars().collect::<Vec<_>>();
    let mut at = 0;
    let mut tokens = Vec::new();
    while at < chars.len() {
        match chars[at] {
            '*' if chars.get(at + 1) == Some(&'*') && chars.get(at + 2) == Some(&'/') => { tokens.push(GlobToken::OptionalPath); at += 3; },
            '*' if chars.get(at + 1) == Some(&'*') => { tokens.extend([GlobToken::Star, GlobToken::Star]); at += 2; },
            '*' => { tokens.push(GlobToken::Star); at += 1; },
            '?' => { tokens.push(GlobToken::Any); at += 1; },
            c => { tokens.push(GlobToken::Literal(c)); at += 1; },
        }
    }
    tokens
}
fn glob_match(tokens: &[GlobToken], text: &[char]) -> bool {
    if tokens.is_empty() { return text.is_empty(); }
    match &tokens[0] {
        GlobToken::Literal(expected) => text.first() == Some(expected) && glob_match(&tokens[1..], &text[1..]),
        GlobToken::Any => text.first().is_some_and(|c| *c != '/') && glob_match(&tokens[1..], &text[1..]),
        GlobToken::Star => glob_match(&tokens[1..], text) || (0..text.len()).take_while(|at| text[*at] != '/').any(|at| glob_match(&tokens[1..], &text[at + 1..])),
        GlobToken::OptionalPath => {
            glob_match(&tokens[1..], text) || text.iter().enumerate().filter(|(_, c)| **c == '/').any(|(at, _)| glob_match(&tokens[1..], &text[at + 1..]))
        },
    }
}
pub fn matches_glob(path: &str, glob: &str) -> bool {
    glob_match(&glob_tokens(glob), &path.chars().collect::<Vec<_>>())
}

pub fn judge_path(path: &str, guard: &ScopeGuard) -> Result<(), ScopeViolationData> {
    let Some(relative) = real_relative(path, &guard.workspace_path) else {
        return Err(ScopeViolationData { path: clip(path, 200), why: "it resolves outside this task's project".into() });
    };
    if guard.scope.scratch_dir.as_ref().is_some_and(|scratch| inside_dir(path, Path::new(scratch), &guard.workspace_path)) { return Ok(()); }
    if guard.scope.globs.is_empty() || guard.scope.globs.iter().any(|glob| matches_glob(&relative, glob)) { return Ok(()); }
    Err(ScopeViolationData { path: relative, why: format!("it is outside this task's write scope ({})", scope_words(&guard.scope)) })
}

/// Match the names, not guessed command contents, using the harness adapter's coarse categories.
pub fn tool_category(name: &str) -> ToolCategory {
    let n = name.to_lowercase();
    if n.contains("todo") { return ToolCategory::Other; }
    if n == "write_stdin" { return ToolCategory::Command; }
    if is_agent_tool(name) { return ToolCategory::Agent; }
    if ["web", "fetch", "browse", "url", "http"].iter().any(|word| n.contains(word)) { return ToolCategory::Web; }
    if n.contains("notebook_edit") || n.contains("notebookedit") { return ToolCategory::Edit; }
    if n.contains("notebook_read") || n.contains("notebookread") { return ToolCategory::Read; }
    if has_delimited(&n, &["edit", "ast_edit", "apply_patch", "patch", "diff", "multi_edit", "multiedit", "str_replace", "replace", "delete", "move", "rename"]) { return ToolCategory::Edit; }
    if has_delimited(&n, &["write", "create", "new_file", "save"]) { return ToolCategory::Write; }
    if ["grep", "glob", "find", "search", "list", "lsp"].iter().any(|word| n.contains(word)) || has_delimited(&n, &["ls"]) { return ToolCategory::Search; }
    if has_delimited(&n, &["read", "view", "cat", "open"]) { return ToolCategory::Read; }
    if ["bash", "shell", "exec", "run", "eval", "terminal", "command", "pwsh", "python", "ssh"].iter().any(|word| n.contains(word)) { return ToolCategory::Command; }
    ToolCategory::Other
}
fn is_agent_tool(name: &str) -> bool { matches!(name, "Agent" | "Task" | "task" | "delegate" | "delegate_task" | "spawn_agent" | "subagent") }
fn has_delimited(name: &str, words: &[&str]) -> bool {
    words.iter().any(|word| {
        name.match_indices(word).any(|(at, _)| {
            let end = at + word.len();
            (at == 0 || name.as_bytes()[at - 1] == b'_') && (end == name.len() || name.as_bytes()[end] == b'_')
        })
    })
}
const PATH_KEYS: &[&str] = &["path", "file_path", "filePath", "file", "filename", "target", "target_file", "target_directory", "notebook_path"];
pub fn tool_paths(args: &Value) -> Vec<String> {
    let Some(object) = args.as_object() else { return Vec::new(); };
    let mut out = Vec::new();
    for key in PATH_KEYS {
        let Some(Value::String(value)) = object.get(*key) else { continue; };
        if *key == "target" && !value.contains(['/', '.']) { continue; }
        if !value.is_empty() && value.len() < 1024 { out.push(value.clone()); }
    }
    if let Some(Value::String(input)) = object.get("input") && let Some(path) = patch_path(input) { out.push(path); }
    for key in ["paths", "files", "edits"] {
        let Some(Value::Array(entries)) = object.get(key) else { continue; };
        for entry in entries.iter().take(50) {
            match entry {
                Value::String(path) if path.len() < 1024 => out.push(path.clone()),
                Value::Object(object) => {
                    let path = ["path", "file_path", "file"].iter().find_map(|key| object.get(*key)).and_then(|value| value.as_str());
                    if let Some(path) = path.filter(|path| path.len() < 1024) { out.push(path.into()); }
                },
                _ => {},
            }
        }
    }
    let mut seen = BTreeSet::new();
    out.into_iter().filter(|path| !uri_like(path) && seen.insert(path.clone())).collect()
}
fn uri_like(value: &str) -> bool {
    let Some((scheme, _)) = value.split_once("://") else { return false; };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}
fn patch_path(args_text: &str) -> Option<String> {
    for line in args_text.lines() {
        let rest = line.strip_prefix('[')?;
        let end = rest.find(']')?;
        let (path, hash) = rest[..end].rsplit_once('#')?;
        if !path.is_empty() && !hash.is_empty() && hash.chars().all(|c| c.is_alphanumeric() || c == '_') { return Some(path.into()); }
    }
    None
}

fn words(command: &str) -> Vec<&str> { command.split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>')).filter(|word| !word.is_empty()).collect() }
pub fn is_repo_move(command: &str) -> bool {
    let words = words(command);
    for (i, word) in words.iter().enumerate() {
        let filename = word.rsplit('/').next().unwrap_or(word);
        let program = filename.strip_suffix(".exe").or_else(|| filename.strip_suffix(".EXE")).unwrap_or(filename);
        if program == "git" {
            let mut at = i + 1;
            while let Some(next) = words.get(at) {
                if !next.starts_with('-') { break; }
                at += if GIT_OPTION_VALUE.contains(next) { 2 } else { 1 };
            }
            if words.get(at).is_some_and(|command| GIT_MOVES.contains(command)) { return true; }
        }
        if program == "gh" && words.get(i + 1) == Some(&"pr") && words.get(i + 2).is_some_and(|move_name| GH_PR_MOVES.contains(move_name)) { return true; }
    }
    false
}
const GIT_OPTION_VALUE: &[&str] = &["-c", "-C", "--config-env", "--exec-path", "--git-dir", "--work-tree", "--namespace", "--super-prefix", "--attr-source"];
const GIT_MOVES: &[&str] = &["commit", "push", "pull", "fetch", "merge", "rebase", "revert", "branch", "checkout", "switch", "tag", "cherry-pick", "reset", "restore", "clean", "stash", "am", "apply", "rm", "mv", "update-ref", "symbolic-ref", "worktree", "remote", "submodule", "filter-branch", "filter-repo"];
const GH_PR_MOVES: &[&str] = &["create", "merge", "close", "reopen", "ready", "edit"];
fn first_line(text: &str, max: usize) -> String { clip(text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or(text), max) }
fn command_of(args: &Value) -> Option<&str> {
    args.as_object().and_then(|object| ["command", "cmd", "script"].iter().find_map(|key| object.get(*key)).and_then(Value::as_str).filter(|command| !command.trim().is_empty()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeViolationData { pub path: String, pub why: String }
pub fn judge_call(name: &str, args: &Value, guard: &ScopeGuard) -> Result<(), ScopeViolationData> {
    match tool_category(name) {
        ToolCategory::Edit | ToolCategory::Write => {
            for path in tool_paths(args) { judge_path(&path, guard)?; }
            Ok(())
        },
        ToolCategory::Command => match command_of(args) {
            Some(command) if is_repo_move(command) => Err(ScopeViolationData { path: first_line(command, 200), why: REPO_MOVE_WHY.into() }),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

pub fn judge_settled(name: &str, args_text: &str, guard: &ScopeGuard) -> Result<(), ScopeViolationData> {
    let category = tool_category(name);
    let parsed = serde_json::from_str::<Value>(args_text).ok();
    if !matches!(category, ToolCategory::Edit | ToolCategory::Write) {
        let command = parsed.as_ref().and_then(command_of);
        return if category == ToolCategory::Command && command.is_some_and(is_repo_move) {
            Err(ScopeViolationData { path: first_line(command.unwrap_or(""), 200), why: REPO_MOVE_WHY.into() })
        } else { Ok(()) };
    }
    let paths = parsed.as_ref().map(tool_paths).unwrap_or_else(|| patch_path(args_text).into_iter().collect());
    for path in paths { judge_path(&path, guard)?; }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionRequest {
    pub kind: InteractionKind,
    pub title: String,
    pub message: Option<String>,
    pub options: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionKind { Confirm, Select, Input, Editor, Form }
pub fn is_approval(request: &InteractionRequest) -> bool {
    request.kind == InteractionKind::Confirm || (request.kind == InteractionKind::Select && request.options.len() == 2 && request.options.iter().any(|option| option.eq_ignore_ascii_case("approve")) && request.options.iter().any(|option| option.eq_ignore_ascii_case("deny")))
}
fn request_paths(title: &str, message: &str) -> Vec<String> {
    let text = format!("{title}\n{message}");
    let mut out: Vec<String> = Vec::new();
    for token in text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '/' | ':' | '-'))) {
        if token.len() < 3 || token.len() > 512 || (!token.contains('/') && !file_name(token)) { continue; }
        if !out.iter().any(|existing| existing == token) { out.push(token.into()); }
        if out.len() >= MAX_REQUEST_PATHS { break; }
    }
    out
}
fn file_name(token: &str) -> bool { token.rsplit_once('.').is_some_and(|(_, extension)| !extension.is_empty() && extension.chars().all(|c| c.is_ascii_alphanumeric())) }
fn named_tool(title: &str) -> Option<&str> {
    lowercase_tool_in_title(title)
}
fn lowercase_tool_in_title(title: &str) -> Option<&str> {
    let lower = title.to_ascii_lowercase();
    for keyword in ["allow", "approve", "run", "execute"] {
        let mut offset = 0;
        while let Some(at) = lower[offset..].find(keyword) {
            let begin = offset + at;
            let end = begin + keyword.len();
            let rest = &lower[end..];
            // Keyword must be its own word, followed by whitespace and `tool` plus one delimiter.
            let before_ok = begin == 0 || !lower.as_bytes()[begin - 1].is_ascii_alphanumeric();
            let suffix = rest.trim_start_matches([' ', '\t']);
            let tool = suffix.strip_prefix("tool")?;
            if !before_ok || tool.is_empty() || !matches!(tool.as_bytes()[0], b':' | b' ' | b'\t') { offset = end; continue; }
            let name = tool[1..].trim_start_matches([' ', '\t']);
            let name_in_title = &title[title.len() - name.len()..];
            let end_name = name_in_title.char_indices().find_map(|(at, c)| (!(c.is_ascii_alphabetic() || c == '_' || (at > 0 && (c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-'))))).then_some(at)).unwrap_or(name_in_title.len());
            if end_name > 0 { return Some(&name_in_title[..end_name]); }
            offset = end;
        }
    }
    None
}

pub fn judge_request(request: &InteractionRequest, guard: &ScopeGuard) -> Result<(), ScopeViolationData> {
    if !is_approval(request) { return Ok(()); }
    let message = request.message.as_deref().unwrap_or("");
    let text = format!("{}\n{message}", request.title);
    let category = named_tool(&request.title).map(tool_category);
    if category.is_some_and(|category| !matches!(category, ToolCategory::Edit | ToolCategory::Write | ToolCategory::Command)) { return Ok(()); }
    if category == Some(ToolCategory::Command) {
        return if is_repo_move(&text) { Err(ScopeViolationData { path: first_line(if message.is_empty() { &request.title } else { message }, 200), why: REPO_MOVE_WHY.into() }) } else { Ok(()) };
    }
    if category.is_none() && !is_repo_move(&text) { return Ok(()); }
    for path in request_paths(&request.title, message) { judge_path(&path, guard)?; }
    if category.is_none() { return Err(ScopeViolationData { path: first_line(if message.is_empty() { &request.title } else { message }, 200), why: REPO_MOVE_WHY.into() }); }
    Ok(())
}
pub fn would_refuse(request: &InteractionRequest, guard: Option<&ScopeGuard>) -> bool {
    guard.is_some_and(|guard| guard.prevent && judge_request(request, guard).is_err() && is_approval(request))
}

pub fn blocked_notice(path: &str, why: &str) -> String { format!("Write blocked outside this task's scope: {path} — {why}") }
pub fn landed_notice(path: &str, why: &str) -> String { format!("Write landed outside this task's scope (reported, not blocked): {path} — {why}") }

/// Text somebody else wrote, with any contract marker in it quoted, so it cannot pass for one.
pub fn escape_markers(text: &str) -> String {
    text.replace(ENVELOPE_BEGIN, "<<<AWUI_BOARD_ CONTROL (quoted)").replace(ENVELOPE_END, "AWUI_BOARD_ CONTROL (quoted)")
}
/// The scope travels in the one machine-readable control envelope; pretty JSON matches
/// `JSON.stringify(payload, null, 2)` so existing briefs need no migration.
pub fn assignment_envelope(scope: &TaskScope) -> String {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Assignment<'a> { version: u32, action: &'static str, write_scope: &'a [String], scratch_dir: &'a Option<String>, forbid_repo_moves: bool }
    let payload = Assignment { version: 1, action: "assignment", write_scope: &scope.globs, scratch_dir: &scope.scratch_dir, forbid_repo_moves: true };
    format!("{ENVELOPE_BEGIN}\n{}\n{ENVELOPE_END}", serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into()))
}
pub fn scope_note(scope: Option<&TaskScope>) -> Option<String> {
    let scope = scope?;
    if scope.globs.is_empty() && scope.attempted == 0 { return None; }
    let note = format!("write scope: {}", scope_words(scope));
    if scope.attempted == 0 { return Some(note); }
    Some(format!("{note} · {} out-of-scope write{} ({} blocked, {} landed)", scope.attempted, if scope.attempted == 1 { "" } else { "s" }, scope.blocked, scope.landed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink, path::{Path, PathBuf}};
    const WORKSPACE: &str = "/tmp/awui-scope-test/proj";
    fn scope(globs: &[&str]) -> TaskScope { TaskScope { globs: globs.iter().map(|glob| (*glob).into()).collect(), scratch_dir: Some(scratch_dir_for(WORKSPACE, "beef").to_string_lossy().into()), ..Default::default() } }
    fn guard(globs: &[&str]) -> ScopeGuard { make_guard(Some(scope(globs)), WORKSPACE, true, true).unwrap() }
    fn request(message: &str) -> InteractionRequest { InteractionRequest { kind: InteractionKind::Confirm, title: "Allow tool: write".into(), message: Some(message.into()), options: Vec::new() } }
    fn refusal(result: Result<(), ScopeViolationData>) -> ScopeViolationData { result.expect_err("write should be refused") }
    fn repo_move(command: &str) -> bool { judge_settled("bash", &serde_json::json!({"command": command}).to_string(), &guard(&[])).is_err() }

    /// The shell a harness offers on Windows moves the repository just as well as bash does.
    #[test]
    fn a_repo_move_through_powershell_is_refused_too() {
        for tool in ["bash", "pwsh", "powershell"] {
            assert!(judge_settled(tool, r#"{"command":"git push origin main"}"#, &guard(&[])).is_err(), "{tool}");
            assert!(judge_settled(tool, r#"{"command":"git status"}"#, &guard(&[])).is_ok(), "{tool}");
        }
    }

    #[test]
    fn normalizes_scope_and_reserves_each_task_its_own_scratch_dir() {
        assert_eq!(normalize_scope(None).unwrap(), Vec::<String>::new());
        assert_eq!(normalize_scope(Some(&[" src/** ".into(), "src/**".into(), "".into()])).unwrap(), ["src/**"]);
        let error = normalize_scope(Some(&["../outside/**".into()])).unwrap_err();
        assert!(error.contains("..") && error.contains("../outside/**"));
        assert_eq!(scratch_dir_for(WORKSPACE, "beef"), Path::new("/tmp/awui-scope-test/proj/.awui/scratch/beef"));
        assert_ne!(scratch_dir_for(WORKSPACE, "beef"), scratch_dir_for(WORKSPACE, "cafe"));
        assert_eq!(MAX_WRITE_SCOPE_GLOBS, 8);
        assert_eq!(normalize_scope(Some(&(0..9).map(|n| format!("dir{n}/**")).collect::<Vec<_>>())).unwrap().len(), 9);
    }

    #[test]
    fn judges_paths_scopes_traversal_and_scratch_directories() {
        assert!(judge_path("src/app.ts", &guard(&["src/**"])).is_ok());
        let outside = refusal(judge_path("notes/todo.md", &guard(&["src/**"])));
        assert_eq!(outside.path, "notes/todo.md");
        assert!(outside.why.contains("src/**"));
        assert!(refusal(judge_path("/etc/passwd", &guard(&[]))).why.contains("outside this task's project"));
        assert_eq!(refusal(judge_path("src/../notes/todo.md", &guard(&["src/**"]))).path, "notes/todo.md");
        assert!(judge_path(".awui/scratch/beef/notes.txt", &guard(&["src/**"])).is_ok());
        assert!(judge_path(".awui/scratch/beef/a/b/c.txt", &guard(&["src/**"])).is_ok());
        assert!(judge_path(".awui/scratch/cafe/notes.txt", &guard(&["src/**"])).is_err());
        assert!(judge_path("notes/todo.md", &guard(&[])).is_ok());
        assert!(judge_path("../outside.txt", &guard(&[])).is_err());
    }

    #[test]
    fn glob_rules_match_the_shared_breakdown_globs() {
        for (path, glob, matched) in [
            ("src/app.ts", "src/**", true), ("src/parser/app.ts", "src/**", false), ("src/parser/app.ts", "src/**/*", true),
            ("package-lock.json", "**/*-lock.json", true), ("nested/package-lock.json", "**/*-lock.json", true),
            ("src/a.ts", "./src/*.ts", true), ("src/nested/a.ts", "./src/*.ts", false),
            ("src/a.ts", "src/???", false), ("src/a.ts", "src/?.ts", true),
            ("a/b.ts", "a/", true), ("x[ab].ts", "x[ab].ts", true),
        ] { assert_eq!(matches_glob(path, glob), matched, "{path} vs {glob}"); }
    }

    #[test]
    fn judges_settled_writes_patch_headers_commands_and_no_command_text() {
        assert!(judge_settled("write", &serde_json::json!({"path": "src/app.ts", "content": "x"}).to_string(), &guard(&["src/**"])).is_ok());
        assert!(judge_settled("write", &serde_json::json!({"path": "notes/todo.md", "content": "x"}).to_string(), &guard(&["src/**"])).is_err());
        assert_eq!(refusal(judge_settled("edit", "[notes/todo.md#abc123]\n@@ notes/todo.md\n-old\n+new", &guard(&["src/**"]))).path, "notes/todo.md");
        assert!(refusal(judge_settled("bash", r#"{"command":"git commit -m 'ship it'"}"#, &guard(&[]))).why.contains("repo moves"));
        assert!(judge_settled("bash", r#"{"command":"npm test"}"#, &guard(&[])).is_ok());
        assert!(judge_settled("bash", r#"{"command":"ls -l"}"#, &guard(&[])).is_ok());
    }

    #[test]
    fn permission_requests_only_judge_named_writes_and_repo_moves() {
        assert!(would_refuse(&request("The fake agent wants to write notes/todo.md"), Some(&guard(&["src/**"]))));
        assert!(!would_refuse(&request("The fake agent wants to write src/app.ts"), Some(&guard(&["src/**"]))));
        assert!(would_refuse(&InteractionRequest { title: "Allow tool: bash".into(), ..request("git push origin main") }, Some(&guard(&[]))));
        assert!(!would_refuse(&InteractionRequest { title: "Allow tool: bash".into(), ..request("npm test") }, Some(&guard(&[]))));
        assert!(!would_refuse(&InteractionRequest { title: "Allow tool: read".into(), ..request("/etc/passwd") }, Some(&guard(&["src/**"]))));
        assert!(!would_refuse(&InteractionRequest { title: "Allow tool: grep".into(), ..request("src") }, Some(&guard(&["src/**"]))));
        let incapable = make_guard(Some(scope(&["src/**"])), WORKSPACE, false, true);
        assert!(!would_refuse(&request("The fake agent wants to write notes/todo.md"), incapable.as_ref()));
    }

    #[test]
    fn finds_repository_moves_behind_git_options_and_ignores_reads() {
        for command in ["git -C . commit -m 'ship it'", "git -C /somewhere/else push origin main", "git -c user.name=x commit -m 'ship it'", "git -cuser.name=x commit -m 'ship it'", "git --git-dir=.git push", "git --git-dir .git push origin main", "git --work-tree=/tmp push", "/usr/bin/git commit -m x"] { assert!(repo_move(command), "{command}"); }
        for command in ["git update-ref refs/heads/main HEAD", "git stash", "git am < body.patch", "git worktree add ../elsewhere HEAD", "git reset --hard HEAD~1", "git fetch origin", "gh pr merge 12 --merge", "gh pr close 12"] { assert!(repo_move(command), "{command}"); }
        for command in ["git status --porcelain", "git diff HEAD", "git log -3 --oneline", "git rev-parse HEAD", "git add -A", "git show HEAD:src/app.ts", "gh pr view 12", "gh pr checks 12", "npm test"] { assert!(!repo_move(command), "{command}"); }
        assert!(would_refuse(&InteractionRequest { title: "Allow tool: bash".into(), ..request("git -C . commit -am wip") }, Some(&guard(&[]))));
        assert!(would_refuse(&InteractionRequest { title: "Allow tool: bash".into(), ..request("gh pr merge 12") }, Some(&guard(&[]))));
        assert!(!would_refuse(&InteractionRequest { title: "Allow tool: bash".into(), ..request("git status") }, Some(&guard(&[]))));
    }

    #[test]
    fn wording_and_assignment_envelope_keep_the_typescript_contract() {
        assert!(blocked_notice("notes/todo.md", "x").contains("blocked"));
        assert!(blocked_notice("notes/todo.md", "x").contains("notes/todo.md"));
        assert!(landed_notice("notes/todo.md", "x").contains("reported, not blocked"));
        assert_eq!(scope_note(None), None);
        let mut counts = scope(&[]);
        assert_eq!(scope_note(Some(&counts)), None);
        counts.globs = vec!["src/**".into()];
        assert_eq!(scope_note(Some(&counts)).as_deref(), Some("write scope: src/**"));
        counts.attempted = 3; counts.blocked = 2; counts.landed = 1;
        assert!(scope_note(Some(&counts)).unwrap().contains("3 out-of-scope writes (2 blocked, 1 landed)"));
        counts.attempted = 1; counts.blocked = 1; counts.landed = 0;
        assert!(scope_note(Some(&counts)).unwrap().contains("1 out-of-scope write (1 blocked, 0 landed)"));
        let envelope = assignment_envelope(&TaskScope { globs: vec!["src/**".into()], scratch_dir: Some("/tmp/s".into()), ..Default::default() });
        assert!(envelope.starts_with(ENVELOPE_BEGIN));
        assert!(envelope.trim_end().ends_with(ENVELOPE_END));
        for fragment in [r#""action": "assignment""#, r#""writeScope": ["#, r#""src/**""#, r#""forbidRepoMoves": true"#] { assert!(envelope.contains(fragment)); }
    }

    struct TempTree(PathBuf);
    impl TempTree {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!("awui-rust-scope-{}-{}", label, std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("src/real")).unwrap();
            Self(path)
        }
    }
    impl Drop for TempTree { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn symlink_targets_decide_whether_a_write_is_in_scope() {
        let project = TempTree::new("symlink");
        symlink(std::env::temp_dir(), project.0.join("src/out")).unwrap();
        let mut at_scope = scope(&["src/**"]); at_scope.scratch_dir = None;
        let guard = make_guard(Some(at_scope.clone()), &project.0, true, true).unwrap();
        assert!(refusal(judge_path("src/out/escape.txt", &guard)).why.contains("outside this task's project"));
        symlink(project.0.join("src/real"), project.0.join("src/link")).unwrap();
        at_scope.globs = vec!["src/**/*".into()];
        let guard = make_guard(Some(at_scope.clone()), &project.0, true, true).unwrap();
        assert!(judge_path("src/link/a.ts", &guard).is_ok());
        let scratch = project.0.join(".awui/scratch/beef");
        fs::create_dir_all(&scratch).unwrap();
        symlink(std::env::temp_dir(), scratch.join("out")).unwrap();
        at_scope.scratch_dir = Some(scratch.to_string_lossy().into());
        assert!(judge_path(&scratch.join("out/escape.txt").to_string_lossy(), &make_guard(Some(at_scope), &project.0, true, true).unwrap()).is_err());
    }

    #[test]
    fn malformed_arguments_and_unnamed_asks_are_not_guesses() {
        assert!(judge_settled("write", "not a patch", &guard(&["src/**"])).is_ok());
        assert!(judge_request(&InteractionRequest { kind: InteractionKind::Input, ..request("outside.ts") }, &guard(&["src/**"])).is_ok());
        let quiet = InteractionRequest { title: "Ask".into(), message: Some("Continue?".into()), ..request("") };
        assert!(!would_refuse(&quiet, Some(&guard(&["src/**"]))), "an unnamed approval without a path or repo move is not silently refused");
    }
}
