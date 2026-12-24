//! The `memory` tool every awui harness gets (src/server/book/tool.ts): pi-book's own tool,
//! action for action and word for word, over the same book, so a model reads and writes one
//! memory whichever harness it runs in. The project is the calling chat's, never an argument.
use awui_orchestrate::lifecycle::OrchestrationError;

use super::archive::Archive;
use super::book::Scope;
use super::privacy::looks_secret;
use super::recall::{find_appendices, read_units, slice_utf16, utf16_len, ReadOptions};
use super::store::{BookStore, StoreError};
use super::text::{Applied, MAX_APPENDIX, MAX_FACT, MAX_SUMMARY};

pub const MEMORY_ACTIONS: [&str; 8] = ["search", "read", "write", "update", "delete", "appendix", "history", "move"];
pub fn memory_writes(action: &str) -> bool {
    matches!(action, "write" | "update" | "delete" | "appendix" | "move")
}

const DEFAULT_BUDGET: usize = 800;
const MIN_BUDGET: usize = 100;
pub const MAX_BUDGET: usize = 4000;
const SEARCH_APPENDICES: usize = 4;
const DEFAULT_HISTORY: usize = 4;
pub const MAX_HISTORY: usize = 10;
/// A chapter as one tool result: the store reads up to 64 KB, more than a model should be handed at once.
const MAX_READ_CHARS: usize = 32 * 1024;
/// How long a history search may read session files; what it found by then is the answer.
const HISTORY_MS: u64 = 5_000;

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryArgs {
    pub action: String,
    pub query: Option<String>,
    pub path: Option<String>,
    pub scope: Option<Scope>,
    pub chapter: Option<String>,
    pub section: Option<String>,
    pub text: Option<String>,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub old: Option<String>,
    pub to: Option<String>,
    pub budget: Option<f64>,
    pub all_projects: Option<bool>,
    pub k: Option<f64>,
}

fn invalid(message: impl Into<String>) -> OrchestrationError {
    OrchestrationError::new("invalid_request", message)
}

fn string_field(object: &serde_json::Map<String, serde_json::Value>, key: &str, max: usize) -> Result<Option<String>, OrchestrationError> {
    match object.get(key) {
        None => Ok(None),
        Some(serde_json::Value::String(text)) => {
            if utf16_len(text) > max {
                Err(invalid(format!("Too big: expected string to have <= {max} characters, {key}")))
            } else {
                Ok(Some(text.clone()))
            }
        }
        Some(_) => Err(invalid(format!("Invalid input: expected string, received {key}"))),
    }
}

fn number_field(object: &serde_json::Map<String, serde_json::Value>, key: &str) -> Result<Option<f64>, OrchestrationError> {
    match object.get(key) {
        None => Ok(None),
        Some(serde_json::Value::Number(number)) => number.as_f64().filter(|value| value.is_finite()).map(Some).ok_or_else(|| invalid(format!("Invalid input: expected number, received {key}"))),
        Some(_) => Err(invalid(format!("Invalid input: expected number, received {key}"))),
    }
}

/// Decode and bound one `memory` call's arguments as the catalogue states them (`memorySchema`).
pub fn parse(value: serde_json::Value) -> Result<MemoryArgs, OrchestrationError> {
    let object = match value {
        serde_json::Value::Object(object) => object,
        _ => return Err(invalid("Invalid input: expected object, received value")),
    };
    let allowed = ["action", "query", "path", "scope", "chapter", "section", "text", "title", "summary", "old", "to", "budget", "allProjects", "k"];
    if let Some(extra) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid(format!("Unrecognized key: {extra}")));
    }
    let action = match object.get("action") {
        Some(serde_json::Value::String(action)) if MEMORY_ACTIONS.contains(&action.as_str()) => action.clone(),
        Some(serde_json::Value::String(_)) => return Err(invalid("Invalid option: expected one of \"search\"|\"read\"|\"write\"|\"update\"|\"delete\"|\"appendix\"|\"history\"|\"move\"")),
        Some(_) => return Err(invalid("Invalid input: expected string, received action")),
        None => return Err(invalid("Invalid input: expected string, received undefined")),
    };
    let scope = match object.get("scope") {
        None => None,
        Some(serde_json::Value::String(text)) => Some(Scope::parse(text).ok_or_else(|| invalid("Invalid option: expected one of \"user\"|\"project\""))?),
        Some(_) => return Err(invalid("Invalid input: expected string, received scope")),
    };
    let all_projects = match object.get("allProjects") {
        None => None,
        Some(serde_json::Value::Bool(flag)) => Some(*flag),
        Some(_) => return Err(invalid("Invalid input: expected boolean, received allProjects")),
    };
    Ok(MemoryArgs {
        action,
        query: string_field(&object, "query", 2_000)?,
        path: string_field(&object, "path", 300)?,
        scope,
        chapter: string_field(&object, "chapter", 120)?,
        section: string_field(&object, "section", 200)?,
        text: string_field(&object, "text", MAX_APPENDIX * 2)?,
        title: string_field(&object, "title", 300)?,
        summary: string_field(&object, "summary", MAX_SUMMARY * 4)?,
        old: string_field(&object, "old", MAX_FACT * 4)?,
        to: string_field(&object, "to", 120)?,
        budget: number_field(&object, "budget")?,
        all_projects,
        k: number_field(&object, "k")?,
    })
}

/// The serialized shape the orchestrator checks for known secrets (`Object.values(args).join("\n")`).
pub fn joined_values(args: &MemoryArgs) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(args.action.clone());
    for value in [&args.query, &args.path, &args.chapter, &args.section, &args.text, &args.title, &args.summary, &args.old, &args.to] {
        if let Some(text) = value {
            parts.push(text.clone());
        }
    }
    if let Some(scope) = args.scope {
        parts.push(scope.as_str().to_string());
    }
    if let Some(budget) = args.budget {
        parts.push(format!("{budget}"));
    }
    if let Some(flag) = args.all_projects {
        parts.push(flag.to_string());
    }
    if let Some(k) = args.k {
        parts.push(format!("{k}"));
    }
    parts.join("\n")
}

fn clamp(value: Option<f64>, fallback: usize, min: usize, max: usize) -> usize {
    let chosen = value.unwrap_or(fallback as f64);
    (chosen.min(max as f64).max(min as f64)).round() as usize
}

pub struct MemoryToolContext<'a> {
    pub store: &'a mut BookStore,
    pub archive: &'a Archive,
    /// The calling chat's project id; "" in a temp folder, which has none.
    pub project: &'a str,
    /// The calling chat's own Pi session, left out of its history search: that text is already in front of it.
    pub native_id: Option<&'a str>,
}

/// Run one memory call. Every answer is a sentence or the notes themselves; a refusal of the note
/// rules is one too.
pub fn run_memory_tool(args: &MemoryArgs, ctx: &mut MemoryToolContext<'_>) -> Result<String, StoreError> {
    let text = answer(args, ctx)?;
    Ok(if looks_secret(&text) { "Memory output withheld: credential-shaped text.".to_string() } else { text })
}

fn note(applied: &Applied, done: &str) -> String {
    if applied.ok {
        format!("{done}: {}", applied.note)
    } else {
        format!("Not changed — {}", applied.note)
    }
}

/// The notes about the person, or the calling chat's own project.
fn in_scope(rel: &str, project: &str) -> bool {
    !rel.contains("..") && (rel.starts_with("user/") || (!project.is_empty() && rel.starts_with(&format!("projects/{project}/"))))
}

fn strip_leading_slashes(text: &str) -> &str {
    text.trim_start_matches('/')
}

fn valid_appendix_rel(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    match parts.as_slice() {
        ["user", "appendix", file] => is_md_file(file),
        ["projects", project, "appendix", file] => !project.is_empty() && is_md_file(file),
        _ => false,
    }
}
fn is_md_file(file: &str) -> bool {
    !file.is_empty() && file.ends_with(".md") && !file.contains('/')
}

fn valid_move_rel(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts.len() == 3 && parts[0] == "projects" && !parts[1].is_empty() && is_md_file(parts[2])
}

fn valid_project_id(to: &str) -> bool {
    let bytes = to.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 48
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

fn answer(args: &MemoryArgs, ctx: &mut MemoryToolContext<'_>) -> Result<String, StoreError> {
    let project = ctx.project;
    let has = ctx.store.root().exists();
    let native_id = ctx.native_id;
    match args.action.as_str() {
        "search" => {
            let query = args.query.as_deref().unwrap_or("");
            if query.is_empty() {
                return Ok("search needs a query".into());
            }
            let projects: Option<Vec<String>> = if args.all_projects == Some(true) { None } else if project.is_empty() { Some(Vec::new()) } else { Some(vec![project.to_string()]) };
            let budget = clamp(args.budget, DEFAULT_BUDGET, MIN_BUDGET, MAX_BUDGET);
            let found = read_units(&ctx.store.book, query, projects.as_deref(), &ReadOptions { budget_tokens: budget, unit: "bullet", skip: Vec::new(), neighbors: 0 });
            let appendices = find_appendices(&ctx.store.book, query, projects.as_deref(), SEARCH_APPENDICES);
            if found.groups.is_empty() && appendices.is_empty() {
                if args.all_projects == Some(true) {
                    return Ok("No matching notes in any project.".into());
                }
                let mut others: Vec<String> = Vec::new();
                for c in ctx.store.book.chapters(None) {
                    if c.scope == Scope::Project
                        && let Some(id) = c.project
                        && id != project
                        && !others.contains(&id)
                    {
                        others.push(id);
                    }
                }
                others.truncate(30);
                return Ok(if others.is_empty() {
                    "No matching notes in this project. No other projects in the book yet.".into()
                } else {
                    format!("No matching notes in this project. Other projects in the book: {} — search all with allProjects: true.", others.join(", "))
                });
            }
            let mut body: Vec<String> = found.groups.iter().map(|g| format!("[{} › {}]\n{}", g.section.rel, g.section.heading, g.lines.join("\n"))).collect();
            if !appendices.is_empty() {
                let lines: Vec<String> = appendices.iter().map(|a| format!("- {} — {}", a.rel, a.summary)).collect();
                body.push(format!("Appendices (read the path for the full text):\n{}", lines.join("\n")));
            }
            let suffix = if args.all_projects == Some(true) { "\n\n(searched across all projects)" } else { "" };
            Ok(format!("{}{suffix}", body.join("\n\n")))
        }
        "history" => {
            let query = args.query.as_deref().unwrap_or("");
            if query.is_empty() {
                return Ok("history needs a query".into());
            }
            if project.is_empty() {
                return Ok("No project here (temp directory): past sessions are searched per project.".into());
            }
            let k = clamp(args.k, DEFAULT_HISTORY, 1, MAX_HISTORY);
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(HISTORY_MS);
            let hits = ctx.archive.search(query, project, k, native_id, Some(deadline));
            if hits.is_empty() {
                return Ok("No past session matches.".into());
            }
            Ok(hits.iter().map(|h| format!("[{} · {}]\n{}", h.date, h.file, h.text)).collect::<Vec<_>>().join("\n\n---\n\n"))
        }
        "read" => {
            let raw = args.path.as_deref().unwrap_or("INDEX");
            let without_slashes = strip_leading_slashes(raw);
            let rel = match without_slashes.find('#') {
                Some(at) => &without_slashes[..at],
                None => without_slashes,
            };
            let index = rel == "INDEX" || rel == "INDEX.md";
            if !index && !in_scope(rel, project) {
                return Ok(format!("{rel} is not a chapter in scope (user/…{})", if project.is_empty() { String::new() } else { format!(" or projects/{project}/…") }));
            }
            let file = if has { ctx.store.read_chapter(if index { "INDEX.md" } else { rel })? } else { None };
            let Some((text, _)) = file else {
                return Ok(if index { "The book is empty.".into() } else { format!("No chapter {rel}. Read \"INDEX\" for the list.") });
            };
            if utf16_len(&text) > MAX_READ_CHARS {
                return Ok(format!("{}\n\n(cut at {} KB: search finds the rest)", slice_utf16(&text, MAX_READ_CHARS), MAX_READ_CHARS / 1024));
            }
            Ok(text)
        }
        "appendix" => {
            let saved = ctx.store.save_appendix(args.scope.unwrap_or(Scope::Project), project, args.title.as_deref().unwrap_or(""), args.summary.as_deref().unwrap_or(""), args.text.as_deref().unwrap_or(""))?;
            Ok(if saved.0 { format!("Appendix {}", saved.1) } else { format!("Not saved — {}", saved.1) })
        }
        "move" => {
            let rel = strip_leading_slashes(args.path.as_deref().unwrap_or(""));
            let to_raw = args.to.as_deref().unwrap_or("").trim();
            let to = to_raw.strip_prefix("projects/").unwrap_or(to_raw);
            if rel.is_empty() || to.is_empty() {
                return Ok("move needs path (e.g. \"projects/shadow-50f3b0/system-state.md\") and to (\"machine\" or a project id)".into());
            }
            if !valid_move_rel(rel) {
                return Ok(format!("{rel} is not a project chapter (expected projects/<id>/<chapter>.md)"));
            }
            if project.is_empty() || !in_scope(rel, project) {
                return Ok(format!("{rel} is another project's: a chapter is moved from its own project{}", if project.is_empty() { String::new() } else { format!(" (projects/{project}/…)") }));
            }
            if !valid_project_id(to) {
                return Ok(format!("{to} is not a project id (lowercase letters, digits, \"-\")"));
            }
            if to == project {
                return Ok(format!("Already in {rel}."));
            }
            let moved = ctx.store.move_chapter(rel, to)?;
            Ok(if moved.is_empty() { "Not moved: chapter missing, target occupied, or bad path".into() } else { format!("Moved {rel} → {moved}") })
        }
        "delete" => {
            if let Some(path) = args.path.as_deref() {
                let rel = strip_leading_slashes(path);
                if !valid_appendix_rel(rel) || !in_scope(rel, project) {
                    return Ok(format!("{rel} is not an appendix in scope"));
                }
                let (ok, _note, _change) = ctx.store.remove_appendix(rel)?;
                return Ok(if ok { format!("Deleted {rel} (previous text kept in .history/)") } else { format!("No appendix {rel}") });
            }
            let (applied, _, _) = ctx.store.apply_note("delete", None, project, None, None, None, Some(args.old.as_deref().unwrap_or("")), None)?;
            Ok(note(&applied, "Deleted"))
        }
        "update" => {
            let (applied, _, _) = ctx.store.apply_note("update", None, project, None, None, None, Some(args.old.as_deref().unwrap_or("")), Some(args.text.as_deref().unwrap_or("")))?;
            Ok(note(&applied, "Updated"))
        }
        "write" => {
            let scope = args.scope.unwrap_or(Scope::Project);
            let chapter = args.chapter.as_deref().unwrap_or("notes");
            let section = args.section.as_deref().unwrap_or("Notes");
            let text = args.text.as_deref().unwrap_or("");
            let (applied, _, _) = ctx.store.apply_note("add", Some(scope), project, Some(chapter), None, Some(section), None, Some(text))?;
            Ok(note(&applied, "Recorded"))
        }
        _ => Ok("Not changed — refused: unknown action".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_accepts_the_catalogue_shape_and_refuses_bad_args() {
        let args = parse(json!({"action": "search", "query": "zebra", "allProjects": true, "budget": 500})).unwrap();
        assert_eq!(args.action, "search");
        assert_eq!(args.all_projects, Some(true));
        assert_eq!(args.budget, Some(500.0));
        assert_eq!(parse(json!({"action": "nonsense"})).unwrap_err().code, "invalid_request");
        assert_eq!(parse(json!({"action": "read", "extra": 1})).unwrap_err().message, "Unrecognized key: extra");
        assert_eq!(parse(json!({})).unwrap_err().code, "invalid_request");
        assert!(memory_writes("write") && memory_writes("move") && !memory_writes("read") && !memory_writes("search"));
        let joined = joined_values(&args);
        assert!(joined.contains("search") && joined.contains("zebra") && joined.contains("true"));
    }
}
