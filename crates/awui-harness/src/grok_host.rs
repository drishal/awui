//! Grok 2's session store, read-only. Grok 1 kept `sessions/<cwd>/<id>/updates.jsonl`; Grok 2 keeps
//! `agent-host/sessions/<id>/`: a small meta.json, usage.json, and a session.sqlite whose rows are content-addressed
//! blobs. The newest root blob names the conversation's turns (field 8, kept across a compaction, unlike the model's
//! own message list), a turn names its prompt and its steps, and a step is words, a thought or a tool call. A tool's
//! name, arguments and result are read from the model messages kept beside them as JSON, which say more than the step.
//!
//! The answer is the same `GrokFold` list updates.jsonl gives, so everything after it (items, usage, subagents, jobs)
//! is shared with a running chat. The TypeScript twin is `harness/grok-host.ts`; both are held to one golden file.
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::grok_transcript::{Child, ChildPhase, GrokFold, UsageFold, is_session_id, mcp_call, one};
use crate::types::{StepUsage, TodoItem};

const MAX_META: u64 = 64 * 1024;
const MAX_USAGE: u64 = 8 * 1024 * 1024;
/// What one read of a session may take in; past it the oldest turns are left out.
const MAX_READ: usize = 8 * 1024 * 1024;
/// One stored message larger than this is not read (a picture, a file read whole).
const MAX_BLOB: i64 = 2 * 1024 * 1024;
const SKIPPED: &str = "Earlier turns of this session are not shown: it is too long to read whole.";

#[derive(Clone, Debug)]
pub struct HostMeta {
    pub id: String,
    pub cwd: String,
    /// Grok's own title, when it wrote one.
    pub title: Option<String>,
    pub updated_at: i64,
    /// False for an archived session and for a subagent's own, which Grok leaves out of its list too.
    pub listed: bool,
}

pub fn host_root(home: &Path) -> PathBuf { home.join("agent-host").join("sessions") }

/// meta.json. None for a session nobody has prompted: Grok makes one at every start and lists none of them.
pub fn read_meta(home: &Path, id: &str) -> Option<HostMeta> {
    if !is_session_id(id) { return None }
    let raw = read_json(&host_root(home).join(id).join("meta.json"), MAX_META)?;
    if raw["sessionId"].as_str() != Some(id) { return None }
    let cwd = raw["workspacePaths"][0].as_str().filter(|cwd| !cwd.is_empty())?.to_string();
    let title = raw["title"].as_str().map(str::trim).filter(|title| !title.is_empty()).map(str::to_string);
    let child = home.join("agent-host").join("grok-task-depths").join(id).exists();
    Some(HostMeta { id: id.into(), cwd, title, updated_at: raw["updatedAtMs"].as_i64()?, listed: raw["isArchived"] != json!(true) && !child })
}

/// Every Grok 2 session Grok itself would list, newest first.
pub fn listed(home: &Path) -> Vec<HostMeta> {
    let names = host_root(home).read_dir().into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut metas = names.filter_map(|name| read_meta(home, &name)).filter(|meta| meta.listed).collect::<Vec<_>>();
    metas.sort_by_key(|meta| std::cmp::Reverse(meta.updated_at));
    metas
}

fn read_json(file: &Path, max: u64) -> Option<Value> {
    if !std::fs::metadata(file).is_ok_and(|meta| meta.is_file() && meta.len() <= max) { return None }
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

// ---- protobuf, as much of it as the blobs use ---------------------------------

enum Wire { Number(u64), Bytes(Vec<u8>) }
/// A message's fields in order: numbers for varints, bytes for everything else.
struct Fields(Vec<(u64, Wire)>);

impl Fields {
    /// None on a cut message.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let mut at = 0;
        let mut out = Vec::new();
        let varint = |at: &mut usize| -> Option<u64> {
            let mut value = 0u64;
            for shift in (0..64).step_by(7) {
                let byte = *bytes.get(*at)?;
                *at += 1;
                value |= u64::from(byte & 127) << shift;
                if byte < 128 { return Some(value) }
            }
            None
        };
        while at < bytes.len() {
            let tag = varint(&mut at)?;
            let size = match tag % 8 {
                0 => { out.push((tag / 8, Wire::Number(varint(&mut at)?))); continue }
                2 => usize::try_from(varint(&mut at)?).ok()?,
                1 => 8,
                5 => 4,
                _ => return None,
            };
            let end = at.checked_add(size)?;
            out.push((tag / 8, Wire::Bytes(bytes.get(at..end)?.to_vec())));
            at = end;
        }
        Some(Self(out))
    }
    fn all(&self, no: u64) -> impl Iterator<Item = &[u8]> { self.0.iter().filter_map(move |(field, value)| match value { Wire::Bytes(bytes) if *field == no => Some(&bytes[..]), _ => None }) }
    fn num(&self, no: u64) -> Option<i64> { self.0.iter().find_map(|(field, value)| match value { Wire::Number(number) if *field == no => i64::try_from(*number).ok(), _ => None }) }
    fn text(&self, no: u64) -> String { self.all(no).next().map(|bytes| String::from_utf8_lossy(bytes).into_owned()).unwrap_or_default() }
    fn inner(&self, no: u64) -> Option<Self> { Self::parse(self.all(no).next()?) }
}

// ---- the database -------------------------------------------------------------

struct StoredTool {
    name: String,
    args: Value,
    /// None while the call has no answer.
    output: Option<String>,
    is_error: bool,
    /// Grok's structured result, when the call worked: a subagent's id is in it.
    success: Value,
}
type Tools = HashMap<String, StoredTool>;

/// One session's database, open for the length of a read.
struct HostDb { db: rusqlite::Connection, read: Cell<usize> }

/// A column that SQLite keeps as text or as bytes, whichever Grok wrote.
fn bytes_of(row: &rusqlite::Row, at: usize) -> rusqlite::Result<Option<Vec<u8>>> {
    Ok(match row.get_ref(at)? { rusqlite::types::ValueRef::Text(bytes) | rusqlite::types::ValueRef::Blob(bytes) => Some(bytes.to_vec()), _ => None })
}

impl HostDb {
    fn open(home: &Path, id: &str) -> Option<Self> {
        if !is_session_id(id) { return None }
        let db = rusqlite::Connection::open_with_flags(host_root(home).join(id).join("session.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        db.busy_timeout(std::time::Duration::from_secs(2)).ok()?;
        Some(Self { db, read: Cell::new(0) })
    }
    /// A blob by its 32-byte id. None when it is missing, or larger than one message may be.
    fn fields(&self, id: &[u8]) -> Option<Fields> {
        let hex = id.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        self.by_hex(&hex)
    }
    fn by_hex(&self, hex: &str) -> Option<Fields> {
        let bytes = self.db.query_row("SELECT CASE WHEN length(value) <= ?1 THEN value END FROM cursorDiskKV WHERE key = ?2",
            rusqlite::params![MAX_BLOB, format!("agentKv:blob:{hex}")], |row| bytes_of(row, 0)).ok()??;
        self.read.set(self.read.get() + bytes.len());
        Fields::parse(&bytes)
    }
    /// The conversation as it stands: the blob the manifest names.
    fn root(&self) -> Option<Fields> {
        let manifest = self.db.query_row("SELECT value FROM ItemTable WHERE key = 'agentHost:sessionManifest'", [], |row| bytes_of(row, 0)).ok()??;
        self.by_hex(serde_json::from_slice::<Value>(&manifest).ok()?["latestRootBlobIdHex"].as_str()?)
    }
    /// The stored messages that call these tools or answer them, by call id.
    fn tools(&self, wanted: &HashSet<String>) -> Option<Tools> {
        let mut found = Tools::new();
        if wanted.is_empty() { return Some(found) }
        let mut query = self.db.prepare(
            "SELECT value FROM cursorDiskKV WHERE key LIKE 'agentKv:blob:%' AND length(value) <= ?1 AND CAST(substr(value, 1, 14) AS TEXT) IN ('{\"role\":\"assis', '{\"role\":\"tool\"')",
        ).ok()?;
        let mut rows = query.query([MAX_BLOB]).ok()?;
        while let Some(row) = rows.next().ok()? {
            let message = serde_json::from_slice::<Value>(&bytes_of(row, 0).ok()??).ok()?;
            for part in message["content"].as_array().into_iter().flatten() {
                let Some(id) = part["toolCallId"].as_str().filter(|id| wanted.contains(*id)) else { continue };
                let tool = found.entry(id.into()).or_insert_with(|| StoredTool {
                    name: part["toolName"].as_str().unwrap_or("tool").into(), args: json!({}), output: None, is_error: false, success: Value::Null,
                });
                match part["type"].as_str() {
                    Some("tool-call") if part["args"].is_object() => tool.args = part["args"].clone(),
                    Some("tool-result") => {
                        tool.output = Some(part["result"].as_str().map(str::to_string).unwrap_or_else(|| part["result"].to_string()));
                        let result = &message["providerOptions"]["cursor"]["highLevelToolCallResult"];
                        tool.is_error = result["isError"] == json!(true);
                        let output = if result["outputDigest"].is_object() { &result["outputDigest"] } else { &result["output"] };
                        tool.success = output["success"].clone();
                    }
                    _ => {}
                }
            }
        }
        Some(found)
    }
}

/// A prompt Grok wrote for the agent (a background task ended), not one a person sent.
fn is_own_prompt(user: &Fields) -> bool { user.num(5) == Some(1) }

/// The first thing a person asked, for a session Grok has not named.
pub fn first_prompt(home: &Path, id: &str) -> Option<String> {
    let db = HostDb::open(home, id)?;
    db.root()?.all(8).find_map(|turn| {
        let user = db.fields(db.fields(turn)?.inner(1)?.all(1).next()?)?;
        (!is_own_prompt(&user)).then(|| one(&user.text(1), 80)).filter(|prompt| !prompt.is_empty())
    })
}

/// What fills the model's window now, by Grok's own count. A turn's usage adds up every call it made, so it cannot say.
pub fn context(home: &Path, id: &str) -> Option<(f64, f64)> {
    let tokens = HostDb::open(home, id)?.root()?.inner(5)?;
    let (used, size) = (tokens.num(1)?, tokens.num(2)?);
    (used > 0 && size > 0).then_some((used as f64, size as f64))
}

/// Whether `parent` started `child` as a subagent: the parent's own record of its children.
pub fn owns_child(home: &Path, parent: &str, child: &str) -> bool {
    HostDb::open(home, parent).and_then(|db| db.root()).is_some_and(|root| root.all(16).filter_map(Fields::parse).any(|entry| entry.text(1) == child))
}

/// The stored conversation as folds, or None when this is not a Grok 2 session.
pub fn folds(home: &Path, id: &str) -> Option<Vec<GrokFold>> {
    let folds = conversation(&HostDb::open(home, id)?)?;
    let mut usage = usage(home, id).into_iter().peekable();
    // A turn's usage is its end, so it goes before the first thing said after it.
    let mut out = Vec::with_capacity(folds.len());
    for fold in folds {
        if let GrokFold::User { at, .. } | GrokFold::JobEnd { at, .. } | GrokFold::SelfPrompt { at } = &fold {
            while let Some(turn) = usage.next_if(|turn| turn.at <= *at) { out.push(GrokFold::Usage { usage: turn, turn_ended: true }); }
        }
        out.push(fold);
    }
    out.extend(usage.map(|turn| GrokFold::Usage { usage: turn, turn_ended: true }));
    Some(out)
}

/// usage.json's turns, oldest first. A subagent's spend is an entry of its own under the turn that started it.
fn usage(home: &Path, id: &str) -> Vec<UsageFold> {
    let raw = read_json(&host_root(home).join(id).join("usage.json"), MAX_USAGE).unwrap_or_default();
    let mut turns = Vec::<(Value, UsageFold)>::new();
    let count = |value: &Value| value.as_f64().filter(|value| *value > 0.0).unwrap_or(0.0) as u64;
    for entry in raw["turns"].as_array().into_iter().flatten().filter(|entry| count(&entry["modelCalls"]) > 0) {
        let Some(at) = entry["endedAt"].as_str().and_then(crate::claude_sessions::rfc3339_ms) else { continue };
        let model = entry["primaryModelId"].as_str().map(str::to_string);
        let known = turns.iter().position(|(turn, _)| *turn == entry["turnNumber"]).unwrap_or_else(|| {
            turns.push((entry["turnNumber"].clone(), UsageFold { at, model: model.clone(), step: StepUsage::default(), cost: None, steps: 0 }));
            turns.len() - 1
        });
        let turn = &mut turns[known].1;
        turn.at = turn.at.max(at);
        // Two models in one turn: no one name is right, as for a running chat.
        if turn.model != model { turn.model = None; }
        turn.step.input += count(&entry["inputTokens"]);
        turn.step.output += count(&entry["outputTokens"]);
        turn.step.cache_read += count(&entry["cachedReadTokens"]);
        turn.step.cache_write += count(&entry["cacheCreationTokens"]);
        turn.steps += count(&entry["modelCalls"]);
    }
    let mut turns = turns.into_iter().map(|(_, turn)| turn).collect::<Vec<_>>();
    turns.sort_by_key(|turn| turn.at);
    turns
}

struct Turn { user: Fields, steps: Vec<Fields>, at: i64 }

fn conversation(db: &HostDb) -> Option<Vec<GrokFold>> {
    let root = db.root()?;
    let mut ids = root.all(8).collect::<Vec<_>>();
    let mut turns = Vec::new();
    // Newest first, so a very long session keeps the part someone opens it for.
    while db.read.get() < MAX_READ && let Some(id) = ids.pop() {
        let Some(turn) = db.fields(id).and_then(|turn| turn.inner(1)) else { continue };
        let Some(user) = turn.all(1).next().and_then(|id| db.fields(id)) else { continue };
        let at = turn.inner(17).and_then(|times| times.num(3)).or(user.num(25)).unwrap_or(0);
        turns.push(Turn { steps: turn.all(2).filter_map(|id| db.fields(id)).collect(), user, at });
    }
    turns.reverse();
    let wanted = turns.iter().flat_map(|turn| &turn.steps).filter_map(|step| Some(step.inner(2)?.text(57))).collect();
    let tools = db.tools(&wanted)?;
    let mut folds = Vec::new();
    if !ids.is_empty() { folds.push(GrokFold::Notice { text: SKIPPED.into(), at: turns.first().map_or(0, |turn| turn.at) }); }
    for turn in &turns {
        prompt_folds(turn, &tools, &mut folds);
        for step in &turn.steps { step_folds(step, turn.at, &tools, &mut folds); }
    }
    let todos = root.all(3).filter_map(|id| db.fields(id)).filter(|todo| !todo.text(2).is_empty()).take(100).map(|todo| TodoItem {
        text: todo.text(2).chars().take(500).collect(),
        status: match todo.num(3) { Some(1) => "pending", Some(2) => "in_progress", Some(3) => "completed", Some(4) => "cancelled", _ => "" }.into(),
        phase: None,
    }).collect::<Vec<_>>();
    if !todos.is_empty() { folds.push(GrokFold::Todos { todos, at: turns.last().map_or(0, |turn| turn.at) }); }
    Some(folds)
}

/// The word after `lead` at the start of one of the text's lines.
fn word_after<'a>(text: &'a str, lead: &str) -> Option<&'a str> {
    let rest = text.lines().find_map(|line| line.strip_prefix(lead))?;
    rest.split(|ch: char| !ch.is_alphanumeric() && ch != '_').next().filter(|word| !word.is_empty())
}
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = &text[text.find(open)? + open.len()..];
    Some(&rest[..rest.find(close)?])
}

/// A turn's opening: a person's prompt, or Grok's own word to the agent that a background task ended.
fn prompt_folds(turn: &Turn, tools: &Tools, folds: &mut Vec<GrokFold>) {
    let (user, at) = (&turn.user, turn.at);
    let mut said = user.text(1);
    if !is_own_prompt(user) {
        if said.is_empty() && user.all(3).any(|images| !images.is_empty()) { said = "[image]".into(); }
        folds.push(GrokFold::User { text: said, at });
        return;
    }
    let task = user.inner(15).unwrap_or(Fields(Vec::new()));
    let call = task.text(8);
    let child = task.text(2);
    if let Some(shell) = user.inner(1002).filter(|_| !call.is_empty()) {
        let state = said.lines().find_map(|line| line.strip_prefix("Background task \"")).and_then(|rest| rest.split_once("\" ")).and_then(|(_, rest)| word_after(rest, "")).unwrap_or("completed");
        let command = tools.get(&call).and_then(|tool| tool.args["command"].as_str()).unwrap_or("");
        folds.push(GrokFold::JobEnd { job: crate::jobs::ended_job(&call, state, command, &shell.text(4), shell.num(1001), ""), at });
    } else if is_session_id(&child) {
        // Grok's word for how a subagent ended, as the one its live events use.
        let status = match word_after(&said, "status: ") { None | Some("success") => "completed", Some("error") => "failed", Some(word) => word };
        let output = between(&said, "\ndetail: ", "\n</task>").map(str::to_string);
        folds.push(GrokFold::Subagent(Child { output, ..child_fold(ChildPhase::Finished, child, status) }));
    }
    folds.push(GrokFold::SelfPrompt { at });
}

fn child_fold(phase: ChildPhase, id: String, status: &str) -> Child {
    Child { phase, id, agent: None, task: None, model: None, status: status.into(), error: None, tool_count: None, tokens: None, duration_ms: None, output: None }
}

fn step_folds(step: &Fields, turn_at: i64, tools: &Tools, folds: &mut Vec<GrokFold>) {
    for (field, thinking, from, to) in [(1, false, 2, 3), (3, true, 3, 4)] {
        let Some(words) = step.inner(field).filter(|words| !words.text(1).is_empty()) else { continue };
        let at = words.num(from).unwrap_or(turn_at);
        folds.push(GrokFold::Delta { thinking, delta: words.text(1), at });
        // This empty one carries when the words ended, which is when the answer did.
        folds.push(GrokFold::Delta { thinking, delta: String::new(), at: words.num(to).unwrap_or(at) });
    }
    let Some(call) = step.inner(2) else { return };
    let id = call.text(57);
    if id.is_empty() { return }
    let at = call.num(59).unwrap_or(turn_at);
    let Some(tool) = tools.get(&id) else {
        folds.push(GrokFold::ToolStart { id, name: "tool".into(), args: json!({}), at });
        return;
    };
    let (name, args) = live_call(&tool.name, &tool.args);
    folds.push(GrokFold::ToolStart { id: id.clone(), name, args, at });
    let Some(output) = &tool.output else { return };
    let arg = |key: &str| tool.args[key].as_str().unwrap_or("");
    // Around a subagent's answer the store keeps a page of instructions to the model.
    let answer = (tool.name == "Task").then(|| between(output, "<response>\n", "\n</response>")).flatten();
    if let Some(child) = tool.success["agentId"].as_str().filter(|child| tool.name == "Task" && is_session_id(child)) {
        let given = |key: &str| Some(arg(key).to_string()).filter(|value| !value.is_empty());
        folds.push(GrokFold::Subagent(Child { agent: given("subagent_type"), task: given("description"), model: given("model"), ..child_fold(ChildPhase::Spawned, child.into(), "running") }));
        // A background one ends in a prompt of Grok's own.
        if tool.success["isBackground"] != json!(true) {
            let duration_ms = tool.success["durationMs"].as_str().and_then(|text| text.parse().ok()).or(tool.success["durationMs"].as_u64()).filter(|ms| *ms > 0);
            let status = if tool.is_error { "failed" } else { "completed" };
            folds.push(GrokFold::Subagent(Child { output: answer.map(str::to_string), duration_ms, ..child_fold(ChildPhase::Finished, child.into(), status) }));
        }
    }
    let mut details = json!({});
    if tool.name == "Shell" && output.starts_with("Background command started") {
        details["backgroundJob"] = crate::jobs::ended_job(&id, "running", arg("command"), arg("description"), None, "").to_json();
    }
    let edit = match tool.name.as_str() { "StrReplace" => Some((arg("old_string"), arg("new_string"))), "Write" => Some(("", arg("contents"))), _ => None };
    if let Some((before, after)) = edit.filter(|_| tool.args["path"].is_string()) {
        details["diff"] = json!(crate::tool_diff::render_unified_diff(arg("path"), before, after));
    }
    let details = details.as_object().is_some_and(|fields| !fields.is_empty()).then_some(details);
    let facts = crate::tool_diff::result_diff_opt(details.as_ref(), output).map(|diff| json!({ "diff": diff.to_json() }));
    folds.push(GrokFold::ToolEnd { id, output: answer.unwrap_or(output).to_string(), is_error: tool.is_error, details, facts, at: call.num(60).unwrap_or(at) });
}

/// What the running chat calls each tool: the store keeps the names the model was given.
fn live_call(name: &str, args: &Value) -> (String, Value) {
    let live = match name {
        "CallMcpTool" => {
            let tool = format!("{}__{}", args["server"].as_str().unwrap_or(""), args["toolName"].as_str().unwrap_or(""));
            return mcp_call("use_tool", &json!({ "tool_name": tool, "tool_input": args["arguments"] }));
        }
        // Its pattern by the key every other search uses, which is the one a row names it by.
        "Glob" if args["glob_pattern"].is_string() => {
            let mut out = serde_json::Map::from_iter([("pattern".to_string(), args["glob_pattern"].clone())]);
            out.extend(args.as_object().into_iter().flatten().filter(|(key, _)| *key != "glob_pattern").map(|(key, value)| (key.clone(), value.clone())));
            return ("glob".into(), Value::Object(out));
        }
        "Shell" => "run_terminal_command",
        "Read" => "read_file",
        "StrReplace" => "search_replace",
        "Write" => "write",
        "Grep" => "grep",
        "TodoWrite" => "todo_write",
        "Task" => "spawn_subagent",
        "GetMcpTools" => "search_tool",
        other => other,
    };
    (live.into(), args.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grok::GrokStore;

    const TOOLS: &str = "e858c354-2da1-462c-89b2-7c6477abb868";
    const JOBS: &str = "e22d899c-c1bc-431e-b308-27996e4a3d19";
    const CHILD: &str = "0a00c5a2-fb1b-4250-9a91-aea1af0165fa";

    fn fixture(name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/grok-host").join(name)).unwrap()).unwrap()
    }
    /// The real sessions of `tests/fixtures/grok-host`, back in the files and rows they came from (tests/helpers/grok-host.ts).
    fn plant(home: &Path, project: &Path, change: impl Fn(&str, &mut Value)) {
        let mut sessions = fixture("sessions.json");
        std::fs::create_dir_all(home.join("agent-host/grok-task-depths")).unwrap();
        for (id, session) in sessions["sessions"].as_object_mut().unwrap() {
            session["meta"]["workspacePaths"] = json!([project]);
            change(id, session);
            let dir = host_root(home).join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("meta.json"), session["meta"].to_string()).unwrap();
            if session["usage"].is_object() { std::fs::write(dir.join("usage.json"), session["usage"].to_string()).unwrap(); }
            if session["child"] == json!(true) { std::fs::write(home.join("agent-host/grok-task-depths").join(id), "1").unwrap(); }
            let db = rusqlite::Connection::open(dir.join("session.sqlite")).unwrap();
            db.execute_batch("CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value BLOB); CREATE TABLE cursorDiskKV (key TEXT PRIMARY KEY, value BLOB)").unwrap();
            let manifest = json!({ "latestRootBlobIdHex": session["meta"]["latestRootBlobIdHex"] }).to_string();
            db.execute("INSERT INTO ItemTable VALUES ('agentHost:sessionManifest', ?1)", [manifest]).unwrap();
            for (hash, blob) in session["blobs"].as_object().unwrap() {
                use base64::Engine;
                let key = format!("agentKv:blob:{hash}");
                match blob["text"].as_str() {
                    Some(text) => db.execute("INSERT INTO cursorDiskKV VALUES (?1, ?2)", rusqlite::params![key, text]),
                    None => db.execute("INSERT INTO cursorDiskKV VALUES (?1, ?2)", rusqlite::params![key, base64::engine::general_purpose::STANDARD.decode(blob["b64"].as_str().unwrap()).unwrap()]),
                }.unwrap();
            }
        }
    }
    struct Home { root: crate::testing::Scratch, project: PathBuf, store: GrokStore }
    fn planted(change: impl Fn(&str, &mut Value)) -> Home {
        let root = crate::testing::Scratch::new("grok-host");
        let project = root.path.join("proj");
        std::fs::create_dir(&project).unwrap();
        plant(&root.path, &project, change);
        Home { store: GrokStore::new(root.path.clone()), project, root }
    }

    /// The golden file is the TypeScript reader's answer. A stored answer's `endedAt` and a job's place are in it too.
    #[test]
    fn reads_what_grok_2_stored_as_the_reference_server_does() {
        let home = planted(|_, _| {});
        let expected = fixture("expected.json");
        for (id, want) in expected.as_object().unwrap() {
            let (title, items) = home.store.transcript(&home.project, id).unwrap();
            assert_eq!(json!(title), want["title"], "{id}");
            for (at, (got, want)) in items.iter().zip(want["items"].as_array().unwrap()).enumerate() { assert_eq!(got, want, "{id} item {at}"); }
            assert_eq!(items.len(), want["items"].as_array().unwrap().len(), "{id}");
            assert_eq!(json!(home.store.usage_entries(&home.project, id)), want["usage"], "{id}");
            for (child, want) in want["children"].as_object().unwrap() { assert_eq!(json!(home.store.subagent_transcript(&home.project, id, child)), *want, "{child}"); }
        }
    }

    #[test]
    fn lists_what_grok_lists() {
        let home = planted(|id, session| {
            if id == TOOLS { session["meta"].as_object_mut().unwrap().remove("title"); }
            if id == JOBS { session["meta"]["isArchived"] = json!(true); }
        });
        let empty = host_root(&home.root.path).join("11111111-1111-4111-8111-111111111111");
        std::fs::create_dir(&empty).unwrap();
        std::fs::write(empty.join("meta.json"), json!({ "sessionId": "11111111-1111-4111-8111-111111111111", "createdAtMs": 1, "workspacePaths": [home.project] }).to_string()).unwrap();
        // Grok 1's copy of a session Grok 2 took over.
        let old = home.root.path.join("sessions").join(crate::grok_transcript::encoded_cwd(&home.project)).join(TOOLS);
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("summary.json"), json!({ "info": { "id": TOOLS, "cwd": home.project }, "generated_title": "the old copy" }).to_string()).unwrap();
        let titles = home.store.recent(10).into_iter().map(|row| row.title).collect::<Vec<_>>();
        assert_eq!(titles, ["Read missing-file, glob txt, delete hello, bg notes", "Do these one at a time with your tools, briefly: 1) make a todo list of the step"]);
        assert_eq!(home.store.resume_command(&home.project, TOOLS).unwrap(), ["grok", "--resume", TOOLS]);
    }

    #[test]
    fn answers_only_for_its_own_project_and_its_own_subagents() {
        let home = planted(|_, _| {});
        assert!(home.store.transcript(&home.root.path, TOOLS).is_none());
        assert!(home.store.resume_command(&home.root.path, TOOLS).is_none());
        assert!(home.store.subagent_transcript(&home.project, TOOLS, CHILD).is_some());
        assert!(home.store.subagent_transcript(&home.project, JOBS, CHILD).is_none());
        assert_eq!(context(&home.root.path, TOOLS), Some((35992.0, 256000.0)));
        std::fs::write(host_root(&home.root.path).join(TOOLS).join("session.sqlite"), "not a database").unwrap();
        assert!(home.store.transcript(&home.project, TOOLS).is_none());
    }

    /// Rows cut or changed in any way are an absent field, never a panic.
    #[test]
    fn a_cut_blob_is_not_a_message() {
        for bytes in [&[0x0a, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01][..], &[0x0a, 0x05, 1], &[0x08], &[0x0b], &[0xff; 12]] { assert!(Fields::parse(bytes).is_none()); }
    }
}
