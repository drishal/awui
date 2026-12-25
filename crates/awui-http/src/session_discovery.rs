//! Native session discovery: the four routes that answer from harnesses' own stores rather
//! than only from this process's live chats.
//!
//! `harness_sessions` lists one project's saved sessions (plus live chats not saved yet);
//! `sessions_search` and `sessions_browse` walk every project the sidebar can list and read a
//! closed session's transcript through its adapter, never starting a harness just to search;
//! `sessions_preview` is the hover card's last exchange, live or from the harness's file.
//!
//! The reference (`src/server/chat-search.ts`, `app.ts`'s four handlers) is the contract:
//! native rows are hidden for Board rooms, routines and side chats, live chats win over their
//! saved copy, a harness with no transcript reader says so (`contentAvailable: false`,
//! `titularOnly`), and every response keeps the same shape, bounds and filters. Reads that walk
//! a store run on a blocking worker so a large history never occupies an async worker.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use awui_core::usage_report::{Coverage, SessionCalls, UsageEntry};
use axum::extract::{Path as AxumPath, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use awui_core::chat_search::{query_words, search_entries, session_hits, SearchEntry, MAX_RESULTS};
use awui_core::workspaces::WorkspaceInfo;
use awui_harness::chats::Chat;
use awui_harness::types::Adapter;

use crate::app::{
    error_response, query_param, require_grant, trusted_of, workspace_refusal,
    AppState,
};
use crate::boards::RoomRecord;
use crate::routines::RoutineRuns;

/// The newest sessions of each harness the sidebar sees across projects (the reference's
/// `RECENT_SESSIONS_PER_HARNESS`).
const RECENT_SESSIONS_PER_HARNESS: usize = 200;
/// How many the usage report adds up per harness: a month of work is often more than the sidebar lists.
const USAGE_SESSIONS_PER_HARNESS: usize = 1000;
/// The report's reads: this many at once, and none begun after this long.
const USAGE_READERS: usize = 6;
const USAGE_BUDGET: std::time::Duration = std::time::Duration::from_secs(6);
/// Hits a search shows per session; the rest are counted in `more`.
const HITS_SHOWN: usize = 3;
/// A search's wall clock, matching `ChatSearcher`'s budget.
const SEARCH_BUDGET_MS: u128 = 3_000;
/// `A message's text past this is not searched` and the session total live in `awui-core`.
const METADATA_QUERY: &str = "\0metadata";

/// Why a native session is not an ordinary chat: the same three kinds the reference's
/// `hiddenKind` names, plus the server's own writer/internal sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HiddenKind {
    Board,
    Routine,
    Side,
    Internal,
}

fn hidden_text(kind: HiddenKind) -> &'static str {
    match kind {
        HiddenKind::Board => "That session belongs to a Board room",
        HiddenKind::Routine => "That session belongs to a routine's run",
        HiddenKind::Side => "That session belongs to a side chat",
        HiddenKind::Internal => "That session belongs to an internal awui session",
    }
}

/// One request's snapshot of the durable hidden-session ownership, so a list does not lock
/// the routine store once per row. Board rooms and side chats keep their own stores.
struct HiddenRules {
    rooms: Vec<RoomRecord>,
    routines: RoutineRuns,
}

impl HiddenRules {
    fn load(state: &AppState) -> Self {
        Self {
            rooms: state.boards().rooms(),
            routines: RoutineRuns::read(state.config().state_dir.as_path()),
        }
    }

    /// The reference's one check before listing, previewing or resuming a native session.
    /// `adapter` is passed so the adapter's own hidden writer sessions count too.
    fn kind(&self, state: &AppState, adapter: &dyn Adapter, harness_id: &str, native_id: &str) -> Option<HiddenKind> {
        let session_id = format!("{harness_id}:{native_id}");
        let owned_by_room = |room: &RoomRecord| {
            room.members.iter().any(|member| {
                member
                    .native_session
                    .as_ref()
                    .is_some_and(|native| native.harness_id == harness_id && native.native_id == native_id)
            }) || room
                .tombstones
                .iter()
                .any(|native| native.harness_id == harness_id && native.native_id == native_id)
        };
        if self.rooms.iter().any(owned_by_room) {
            return Some(HiddenKind::Board);
        }
        if self.routines.is_hidden(&session_id) {
            return Some(HiddenKind::Routine);
        }
        if state.side_chats().owns_session(&session_id) {
            return Some(HiddenKind::Side);
        }
        if adapter.hidden_session_ids().contains(native_id) {
            return Some(HiddenKind::Internal);
        }
        // A live chat the server made for itself is internal; a delegated child is hidden to
        // ordinary routes but carries its lineage, and is an ordinary listed session.
        if let Some(chat) = state.chats().live_for(harness_id, native_id)
            && (chat.side_meta().is_some()
                || (chat.is_hidden() && chat.lineage().is_none()))
        {
            return Some(HiddenKind::Internal);
        }
        None
    }
}

/// One harness's own session row, as the adapter listed it.
fn iso_or_null(at: Option<i64>) -> Value {
    at.filter(|at| *at > 0)
        .map(|at| json!(awui_harness::chats::iso_of(at)))
        .unwrap_or(Value::Null)
}

/// The reference's `latest`: the saved session's own last activity, or a live chat's newer
/// conversation here.
fn latest_iso(saved: Option<i64>, live_talked_at: Option<i64>) -> Value {
    iso_or_null(Some(saved.unwrap_or(0).max(live_talked_at.unwrap_or(0))))
}

/// The model behind a session's latest reply, only when the transcript itself names one.
fn assistant_model(items: &[Value]) -> Option<String> {
    items.iter().rev().find_map(|item| {
        (item.get("kind").and_then(Value::as_str) == Some("assistant"))
            .then(|| item.get("model").and_then(Value::as_str))
            .flatten()
            .filter(|model| !model.is_empty())
            .map(str::to_string)
    })
}

/// The harness's own workspace refusal, when it has one. Today only omp refuses a folder: it
/// switches to a temp dir when asked to work in the home directory itself.
fn workspace_problem(state: &AppState, adapter: &dyn Adapter, path: &str) -> Option<String> {
    let base = awui_core::user_config::instance_base_of(adapter.id()).unwrap_or_else(|| adapter.id());
    if base == "omp" && same_folder(Path::new(path), &state.config().home) {
        return Some(
            "omp refuses to work in the home directory itself (it would switch to a temp dir). Pick a project folder.".to_string(),
        );
    }
    None
}

fn same_folder(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn status_available(state: &AppState, id: &str) -> bool {
    state.harnesses().into_iter().any(|status| status.id == id && status.available)
}

/// The adapter a route may use: the harness must exist, and it must be available now. A
/// harness that is installed but blocked is a 422 carrying the reason, as the reference says.
fn available_adapter(state: &AppState, id: &str) -> Result<Arc<dyn Adapter>, Response> {
    let Some(status) = state.harnesses().into_iter().find(|status| status.id == id) else {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "No such harness",
            None,
        ));
    };
    let Some(adapter) = state.adapter_for(id) else {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "unknown_harness",
            "No such harness",
            None,
        ));
    };
    if !status.available {
        let reason = status
            .reason
            .as_deref()
            .map(|reason| format!(": {reason}"))
            .unwrap_or_default();
        return Err(error_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            "harness_unavailable",
            &format!("{} is unavailable{reason}", status.display_name),
            None,
        ));
    }
    Ok(adapter)
}

/// A workspace opened for one row, cached per folder so a native listing does not resolve the
/// same project once per session (the reference caches its `workspaceFor` the same way).
pub(crate) async fn workspace_for(
    state: &AppState,
    cache: &mut HashMap<String, Option<WorkspaceInfo>>,
    cwd: &str,
) -> Option<WorkspaceInfo> {
    if let Some(hit) = cache.get(cwd) {
        return hit.clone();
    }
    let opened = state.workspaces().open(cwd).await.ok();
    cache.insert(cwd.to_string(), opened.clone());
    opened
}

fn remember_project(projects: &mut Vec<WorkspaceInfo>, workspace: &WorkspaceInfo) {
    if !projects.iter().any(|project| project.id == workspace.id) {
        projects.push(workspace.clone());
    }
}

/// One row the search, browse or per-harness routes list, with what reading it needs.
struct SessionRowView {
    value: Value,
    id: String,
    harness_id: String,
    workspace_id: String,
    workspace_name: String,
    display_name: String,
    live: Option<Arc<Chat>>,
    adapter: Option<Arc<dyn Adapter>>,
    cwd: String,
    native_id: String,
    /// No transcript reader without starting the harness: only a title can be searched.
    unreadable: bool,
}

impl SessionRowView {
    fn summarize(&self) -> String {
        let title = self.value.get("title").and_then(Value::as_str).unwrap_or("");
        let model = self.value.get("model").and_then(Value::as_str).unwrap_or("");
        format!("{title} {} {} {model}", self.workspace_name, self.display_name)
    }
}

/// Build one coherent list: each available harness's newest saved sessions across projects,
/// then this process's ordinary live chats. Native rows outside the configured roots and
/// hidden/internal sessions never enter it; a live chat's row wins over its saved copy.
///
/// `for_usage` lists as many sessions as the report reads, a routine's own runs among them: their
/// tokens were spent, though the session is not the user's chat.
async fn roster(state: &AppState, for_usage: bool) -> (Vec<WorkspaceInfo>, Vec<SessionRowView>) {
    let hidden = HiddenRules::load(state);
    let mut projects: Vec<WorkspaceInfo> = Vec::new();
    let mut rows: Vec<SessionRowView> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut workspaces: HashMap<String, Option<WorkspaceInfo>> = HashMap::new();

    let roots: Vec<PathBuf> = state.canonical_workspace_roots().to_vec();
    let adapters: Vec<Arc<dyn Adapter>> = state
        .adapters()
        .into_iter()
        .filter(|adapter| status_available(state, adapter.id()))
        .collect();
    // A cold listing parses independent large stores. Keep blocking IO and parsing off async
    // workers, and do not make one harness's history wait for another's.
    let mut listings = tokio::task::JoinSet::new();
    for adapter in adapters {
        let roots = roots.clone();
        listings.spawn_blocking(move || {
            let rows = adapter.recent_sessions(&roots, if for_usage { USAGE_SESSIONS_PER_HARNESS } else { RECENT_SESSIONS_PER_HARNESS });
            (adapter, rows)
        });
    }
    while let Some(result) = listings.join_next().await {
        let Ok((adapter, listed)) = result else { continue };
        let harness_id = adapter.id().to_string();
        let display_name = adapter.display_name().to_string();
        for session in listed {
            let id = format!("{harness_id}:{}", session.native_id);
            if seen.contains(&id) {
                continue;
            }
            match hidden.kind(state, adapter.as_ref(), &harness_id, &session.native_id) {
                Some(HiddenKind::Routine) if for_usage => {}
                Some(_) => continue,
                None => {}
            }
            let Some(cwd) = session.cwd.as_deref() else { continue };
            let Some(workspace) = workspace_for(state, &mut workspaces, cwd).await else { continue };
            if workspace_problem(state, adapter.as_ref(), &workspace.path).is_some() {
                continue;
            }
            let live = state
                .chats()
                .live_for(&harness_id, &session.native_id);
            let mut value = json!({
                "id": id,
                "harnessId": harness_id,
                "title": awui_core::envelope::title_without_memory(&session.title),
                "updatedAt": latest_iso(session.updated_at, live.as_ref().and_then(|chat| chat.talked_at())),
                "workspaceId": workspace.id,
            });
            if let Some(chat) = &live {
                apply_live_summary(&mut value, chat);
            }
            remember_project(&mut projects, &workspace);
            seen.insert(id.clone());
            rows.push(SessionRowView {
                value,
                id,
                harness_id: harness_id.clone(),
                workspace_id: workspace.id.clone(),
                workspace_name: workspace.name.clone(),
                display_name: display_name.clone(),
                live,
                adapter: Some(adapter.clone()),
                cwd: workspace.path.clone(),
                native_id: session.native_id,
                unreadable: adapter.is_acp(),
            });
        }
    }

    // Live chats whose session the harness has not persisted yet, and the same-row rule for
    // every other live chat: a delegated child keeps its lineage, everything the server made
    // for itself stays out.
    for chat in state.chats().list() {
        if chat.side_meta().is_some() {
            continue;
        }
        if chat.is_hidden() && chat.lineage().is_none() {
            continue;
        }
        if chat.status().as_str() == "disposed" {
            continue;
        }
        let meta = chat.session_meta();
        let id = meta.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() || seen.contains(&id) {
            continue;
        }
        let mut value = meta;
        value["workspaceId"] = json!(chat.workspace.id);
        remember_project(&mut projects, &chat.workspace);
        let native_id = id
            .strip_prefix(&format!("{}:", chat.harness_id))
            .unwrap_or("")
            .to_string();
        let adapter = state.adapter_for(&chat.harness_id);
        let display_name = adapter
            .as_ref()
            .map(|adapter| adapter.display_name().to_string())
            .unwrap_or_else(|| chat.harness_id.clone());
        seen.insert(id.clone());
        rows.push(SessionRowView {
            value,
            id,
            harness_id: chat.harness_id.clone(),
            workspace_id: chat.workspace.id.clone(),
            workspace_name: chat.workspace.name.clone(),
            display_name,
            cwd: chat.workspace.path.clone(),
            live: Some(chat),
            unreadable: false,
            adapter,
            native_id,
        });
    }

    // Marks, herdr, handovers, how a session began, and the line its own agent set: metadata
    // only, drawn from the same stores the ordinary list uses.
    let herdr = match state.herdr() {
        Some(herdr) => herdr.by_session().await,
        None => HashMap::new(),
    };
    let status_lines: HashMap<String, Value> = state
        .orchestration()
        .map(|service| service.status_lines())
        .unwrap_or_default()
        .into_iter()
        .collect();
    // Sync every changed line in memory and write the file at most once per roster.
    let mut changed_lines: HashMap<String, Value> = HashMap::new();
    for row in rows.iter_mut() {
        if let Some(marks) = state.session_marks().json_of(&row.id)
            && let (Some(value), Some(marks)) = (row.value.as_object_mut(), marks.as_object())
        {
            for (key, mark) in marks {
                value.insert(key.clone(), mark.clone());
            }
        }
        if row.value.get("origin").is_none()
            && state.orchestration().is_some_and(|service| service.owned_session(&row.id))
        {
            row.value["origin"] = json!("agent");
        }
        if let Some(line) = status_lines.get(&row.id) {
            changed_lines.insert(row.id.clone(), line.clone());
        }
        let stored = state.agent_statuses().get(&row.id);
        if let Some(line) = status_lines.get(&row.id).or(stored.as_ref()) {
            row.value["agentStatus"] = line.clone();
        }
        if let Some(pane) = herdr.get(&row.id) {
            row.value["herdr"] = json!({ "paneId": pane.pane_id, "status": pane.status });
        }
        if row.value.get("liveChatId").is_none() && state.handovers().has(&row.id) {
            row.value["handover"] = json!(true);
            if let Some(command) = state.handovers().get(&row.id) {
                row.value["handoverCommand"] = json!(command);
            }
        }
    }
    if state.agent_statuses().update_many(&changed_lines) {
        state.agent_statuses().persist();
    }
    rows.sort_by(|left, right| {
        right.value["updatedAt"]
            .as_str()
            .unwrap_or("")
            .cmp(left.value["updatedAt"].as_str().unwrap_or(""))
    });
    (projects, rows)
}

/// The fields a live chat adds to its saved session's row (`toSession`).
fn apply_live_summary(value: &mut Value, chat: &Arc<Chat>) {
    value["liveChatId"] = json!(chat.chat_id);
    value["status"] = json!(chat.status().as_str());
    let meta = chat.session_meta();
    for key in ["asking", "lineage", "delegatedCount"] {
        if let Some(field) = meta.get(key) {
            value[key] = field.clone();
        }
    }
    if let Some(usage) = chat.usage_meta().and_then(|meta| meta.get("usage").cloned()) {
        value["usage"] = usage;
    }
}

/// A saved session's searchable text, kept under the version (`updatedAt`) it was read at, as the
/// reference's searcher does: the text is what a search needs, a small part of a parsed transcript.
#[derive(Default)]
pub struct SearchTexts(std::sync::Mutex<HeldTexts>);

/// The kept texts, with their total size and the next insert's number beside them: a cold search stores thousands,
/// and counting the whole map for each one adds up.
#[derive(Default)]
struct HeldTexts {
    texts: HashMap<String, SearchText>,
    bytes: usize,
    next: u64,
}

/// Every listed session's model calls for the usage report, read from the harnesses' own files. A
/// session last active before `since` made none in the range and is not read; an open chat whose
/// harness kept no file yet counts by its own running total.
pub(crate) async fn usage_calls(state: &AppState, since: i64) -> (Vec<WorkspaceInfo>, Vec<SessionCalls>, Coverage) {
    let (projects, mut rows) = roster(state, true).await;
    rows.retain(|row| awui_harness::claude_sessions::timestamp_ms(&row.value["updatedAt"]).is_none_or(|at| at >= since));
    let rows = Arc::new(rows);
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let started = Instant::now();
    let mut readers = tokio::task::JoinSet::new();
    for _ in 0..USAGE_READERS.min(rows.len()) {
        let (rows, next) = (rows.clone(), next.clone());
        readers.spawn_blocking(move || {
            let mut read = Vec::new();
            while started.elapsed() < USAGE_BUDGET {
                let Some(row) = rows.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) else { break };
                read.push(SessionCalls { session_id: row.id.clone(), session: row.value.clone(), harness_id: row.harness_id.clone(), entries: calls_of(row) });
            }
            read
        });
    }
    let mut calls = Vec::with_capacity(rows.len());
    while let Some(read) = readers.join_next().await {
        calls.extend(read.unwrap_or_default());
    }
    let coverage = Coverage { scanned: calls.len(), total: rows.len(), truncated: calls.len() < rows.len() };
    calls.retain(|session| !session.entries.is_empty());
    (projects, calls, coverage)
}

fn calls_of(row: &SessionRowView) -> Vec<UsageEntry> {
    let saved = match &row.adapter {
        Some(adapter) if !row.native_id.is_empty() => adapter.native_usage(Path::new(&row.cwd), &row.native_id),
        _ => Vec::new(),
    };
    if !saved.is_empty() {
        return saved.into_iter().map(|call| UsageEntry { at: call.at, input: call.input, cached_input: call.cached_input, cache_write: call.cache_write, output: call.output, cost: call.cost, model: call.model }).collect();
    }
    let Some(meta) = row.live.as_ref().and_then(|chat| chat.usage_meta()) else { return Vec::new() };
    let count = |key: &str| meta["usage"][key].as_i64().unwrap_or(0);
    vec![UsageEntry {
        at: meta["talkedAt"].as_i64().unwrap_or(0),
        input: count("input"),
        cached_input: count("cachedInput"),
        cache_write: count("cacheWrite"),
        output: count("output"),
        cost: meta["usage"]["cost"].as_f64(),
        model: meta["model"].as_str().map(str::to_string),
    }]
}

#[derive(Clone)]
struct SearchText {
    version: String,
    entries: Arc<Vec<SearchEntry>>,
    model: Option<String>,
    size: usize,
    stored: u64,
}

const SEARCH_TEXT_BYTES: usize = 60_000_000;
const SEARCH_TEXT_SESSIONS: usize = 5000;

impl SearchTexts {
    fn get(&self, id: &str, version: &str) -> Option<SearchText> {
        self.0.lock().ok()?.texts.get(id).filter(|text| text.version == version).cloned()
    }

    fn put(&self, id: &str, version: String, entries: Arc<Vec<SearchEntry>>, model: Option<String>) {
        let Ok(mut held) = self.0.lock() else { return };
        let size = entries.iter().map(|entry| entry.text.len()).sum();
        let stored = held.next;
        held.next += 1;
        held.bytes += size;
        if let Some(old) = held.texts.insert(id.to_string(), SearchText { version, entries, model, size, stored }) { held.bytes -= old.size; }
        while held.texts.len() > 1 && (held.texts.len() > SEARCH_TEXT_SESSIONS || held.bytes > SEARCH_TEXT_BYTES) {
            let Some(oldest) = held.texts.iter().min_by_key(|(_, text)| text.stored).map(|(id, _)| id.clone()) else { break };
            if let Some(gone) = held.texts.remove(&oldest) { held.bytes -= gone.size; }
        }
    }
}

/// Read one target's searchable entries and the model its transcript names. A live chat is
/// read from memory; a saved one from the adapter's own store on a blocking worker. `None`
/// entries mean there was no reader (or it failed); the title is still searchable.
async fn entries_of(texts: &SearchTexts, row: &SessionRowView) -> (Option<Arc<Vec<SearchEntry>>>, Option<String>, bool) {
    if let Some(chat) = &row.live {
        let mut model = None;
        let entries = chat.with_items(|items| {
            model = assistant_model(items);
            search_entries(items)
        });
        return (Some(Arc::new(entries)), model, false);
    }
    let Some(adapter) = row.adapter.clone().filter(|_| !row.unreadable) else {
        return (None, None, false);
    };
    let cwd = PathBuf::from(&row.cwd);
    let native_id = row.native_id.clone();
    // A session with no known time has no version to keep its text under.
    let version = row.value["updatedAt"].as_str().map(str::to_string);
    if let Some(text) = version.as_deref().and_then(|version| texts.get(&row.id, version)) {
        return (Some(text.entries), text.model, false);
    }
    // The cached transcript is shared; the search only borrows it and never deep-clones.
    match tokio::task::spawn_blocking(move || adapter.search_shared(&cwd, &native_id)).await {
        Ok(Some(items)) => {
            let items = awui_core::envelope::visible_shared(items);
            let model = assistant_model(&items);
            let entries = Arc::new(search_entries(&items));
            // A read that failed looks like an empty session, so nothing is kept for one.
            if let Some(version) = version.filter(|_| !items.is_empty()) {
                texts.put(&row.id, version, entries.clone(), model.clone());
            }
            (Some(entries), model, false)
        }
        Ok(None) => (Some(Arc::default()), None, false),
        Err(_) => (None, None, true),
    }
}

/// The reference's `ChatSearcher::search`: every request reads what `texts` does not hold and keeps the same bounds, ordering, counts and honest content claims.
async fn search_rows(texts: &SearchTexts, rows: &[SessionRowView], workspaces: &[WorkspaceInfo], query: &str) -> Value {
    let metadata = query.starts_with(METADATA_QUERY);
    let words_query = if metadata { &query[METADATA_QUERY.len()..] } else { query };
    let words = query_words(words_query);
    let started = Instant::now();
    let mut results: Vec<Value> = Vec::new();
    let mut scanned = 0usize;
    let mut count = 0usize;
    let mut failed = 0usize;
    let mut out_of_time = false;
    let titular_only = rows.iter().filter(|row| row.unreadable).count();
    for row in rows {
        if started.elapsed().as_millis() > SEARCH_BUDGET_MS {
            out_of_time = true;
            break;
        }
        if count >= MAX_RESULTS {
            break;
        }
        scanned += 1;
        let hit_without_content = metadata || row.unreadable;
        let (entries, model, read_failed) = if hit_without_content {
            (None, None, false)
        } else {
            entries_of(texts, row).await
        };
        if read_failed {
            failed += 1;
        }
        let summary = row.summarize();
        let hits = if metadata && words_query.trim().is_empty() {
            vec![json!({ "kind": "title", "turn": null, "snippet": summary, "ranges": [] })]
        } else {
            session_hits(&summary, entries.as_ref().map_or(&[], |entries| entries.as_slice()), &words)
        };
        if hits.is_empty() {
            continue;
        }
        // The model is evidence only when this query read a real transcript; Browse never
        // guesses one from a harness's default.
        let mut session = row.value.clone();
        if let Some(model) = model.filter(|model| !model.is_empty()) {
            session["model"] = json!(model);
        }
        results.push(json!({
            "session": session,
            "hits": hits.iter().take(HITS_SHOWN).cloned().collect::<Vec<_>>(),
            "more": hits.len().saturating_sub(HITS_SHOWN),
            "contentAvailable": !row.unreadable,
        }));
        count += 1;
    }
    let used: HashSet<&str> = results
        .iter()
        .filter_map(|result| result["session"]["workspaceId"].as_str())
        .collect();
    let workspaces: Vec<WorkspaceInfo> = workspaces
        .iter()
        .filter(|workspace| used.contains(workspace.id.as_str()))
        .cloned()
        .collect();
    json!({
        "results": results,
        "workspaces": workspaces,
        "scanned": scanned,
        "total": rows.len(),
        "truncated": out_of_time || count >= MAX_RESULTS,
        "titularOnly": titular_only,
        "failed": failed,
        "content": rows.len().saturating_sub(titular_only),
    })
}

/// `GET /api/harnesses/:id/sessions?workspaceId=`: one project's saved native sessions, with
/// the live chat's row where this process already holds one, and live chats the harness has
/// not persisted yet.
pub async fn harness_sessions(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    req: Request,
) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let adapter = match available_adapter(&state, &id) {
        Ok(adapter) => adapter,
        Err(response) => return response,
    };
    let workspace_id = query_param(&req, "workspaceId").unwrap_or_default();
    let workspace = match state.workspaces().get(&workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    if let Some(problem) = workspace_problem(&state, adapter.as_ref(), &workspace.path) {
        return error_response(StatusCode::UNPROCESSABLE_ENTITY, "workspace_unsupported", &problem, None);
    }
    // The adapter's list is workspace-scoped; adapters may scope more widely than one exact
    // folder (a root's subtree), so the row's own cwd is checked before it enters the answer.
    let root = PathBuf::from(&workspace.path);
    let reader = adapter.clone();
    let listed = match tokio::task::spawn_blocking(move || reader.recent_sessions(std::slice::from_ref(&root), RECENT_SESSIONS_PER_HARNESS)).await {
        Ok(listed) => listed,
        Err(_) => Vec::new(),
    };
    let hidden = HiddenRules::load(&state);
    let mut sessions: Vec<Value> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for session in listed {
        let Some(cwd) = session.cwd.as_deref() else { continue };
        if !same_folder(Path::new(cwd), Path::new(&workspace.path)) {
            continue;
        }
        if hidden.kind(&state, adapter.as_ref(), adapter.id(), &session.native_id).is_some() {
            continue;
        }
        seen.insert(session.native_id.clone());
        let live = state
            .chats()
            .live_for(adapter.id(), &session.native_id);
        let mut row = json!({
            "id": format!("{}:{}", adapter.id(), session.native_id),
            "harnessId": adapter.id(),
            "title": awui_core::envelope::title_without_memory(&session.title),
            "updatedAt": latest_iso(session.updated_at, live.as_ref().and_then(|chat| chat.talked_at())),
        });
        if let Some(chat) = &live {
            apply_live_summary(&mut row, chat);
        }
        sessions.push(row);
    }
    // Live chats whose session the harness has not persisted yet. These are the only rows a
    // project could show before the adapter names a saved session; they go first, as the
    // reference's `unshift` does.
    let mut unsaved: Vec<Value> = Vec::new();
    for chat in state.chats().list() {
        if chat.side_meta().is_some()
            || (chat.is_hidden() && chat.lineage().is_none())
            || chat.harness_id != adapter.id()
            || chat.workspace.id != workspace.id
            || chat.status().as_str() == "disposed"
        {
            continue;
        }
        let native = chat
            .session_id()
            .and_then(|session| session.strip_prefix(&format!("{}:", adapter.id())).map(str::to_string))
            .filter(|native| !native.is_empty());
        if native.as_ref().is_some_and(|native| seen.contains(native)) {
            continue;
        }
        let id = chat
            .session_id()
            .unwrap_or_else(|| format!("{}:live-{}", adapter.id(), chat.chat_id));
        unsaved.push(json!({
            "id": id,
            "harnessId": adapter.id(),
            "title": if chat.title().is_empty() { "New chat".to_string() } else { chat.title() },
            "updatedAt": iso_or_null(Some(chat.last_activity())),
            "liveChatId": chat.chat_id,
            "status": chat.status().as_str(),
        }));
    }
    unsaved.reverse();
    unsaved.extend(sessions);
    Json(json!({ "sessions": unsaved })).into_response()
}

/// `GET /api/sessions/search?q=&harnessId=`: every session the sidebar lists, searched in its
/// prompts, answers and tool targets, from the live chat or the harness's own file. Never
/// starts a harness: a harness with no transcript reader is counted in `titularOnly`, not
/// silently searched as if it had content.
pub async fn sessions_search(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let Some(raw) = query_param(&req, "q") else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "q: 2-200 characters are required", None);
    };
    let q = raw.trim().to_string();
    if q.chars().count() < 2 || q.chars().count() > 200 {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "q: 2-200 characters are required", None);
    }
    let harness = match query_param(&req, "harnessId") {
        Some(harness) if harness.is_empty() || harness.chars().count() > 64 => {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harnessId: 1-64 characters", None)
        }
        other => other,
    };
    let (projects, rows) = roster(&state, false).await;
    let targets: Vec<SessionRowView> = rows
        .into_iter()
        .filter(|row| harness.as_deref().is_none_or(|harness| row.harness_id == harness))
        .collect();
    Json(search_rows(state.search_texts(), &targets, &projects, &q).await).into_response()
}

/// `GET /api/sessions/browse?q=&harnessId=&workspaceId=&status=&age=`: native rows and their
/// honest transcript availability, filtered by metadata only. Browse never reads a transcript
/// and never guesses a model; its words match the title, project, harness and model it knows.
pub async fn sessions_browse(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let q = match query_param(&req, "q") {
        Some(q) => {
            let trimmed = q.trim().to_string();
            if trimmed.chars().count() > 200 {
                return error_response(StatusCode::BAD_REQUEST, "invalid_request", "q: at most 200 characters", None);
            }
            trimmed
        }
        None => String::new(),
    };
    let harness = match query_param(&req, "harnessId") {
        Some(harness) if harness.is_empty() || harness.chars().count() > 64 => {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harnessId: 1-64 characters", None)
        }
        other => other,
    };
    let workspace = match query_param(&req, "workspaceId") {
        Some(workspace) if workspace.is_empty() || workspace.chars().count() > 128 => {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", "workspaceId: 1-128 characters", None)
        }
        other => other,
    };
    let status = match query_param(&req, "status").as_deref() {
        None => None,
        Some(value @ ("all" | "needs" | "working" | "settled" | "snoozed" | "archived")) => Some(value.to_string()),
        Some(_) => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "status: must be all, needs, working, settled, snoozed or archived", None),
    };
    let age = match query_param(&req, "age").as_deref() {
        None => None,
        Some(value @ ("all" | "today" | "week" | "month" | "older")) => Some(value.to_string()),
        Some(_) => return error_response(StatusCode::BAD_REQUEST, "invalid_request", "age: must be all, today, week, month or older", None),
    };
    let (projects, rows) = roster(&state, false).await;
    let now = now_ms();
    let today = local_midnight_ms();
    let targets: Vec<SessionRowView> = rows
        .into_iter()
        .filter(|row| harness.as_deref().is_none_or(|harness| row.harness_id == harness))
        .filter(|row| workspace.as_deref().is_none_or(|workspace| row.workspace_id == workspace))
        .filter(|row| status.as_deref().is_none_or(|status| keep_status(&row.value, status, now)))
        .filter(|row| age.as_deref().is_none_or(|age| keep_age(&row.value, age, now, today)))
        .collect();
    Json(search_rows(state.search_texts(), &targets, &projects, &format!("{METADATA_QUERY}{q}")).await).into_response()
}

fn keep_status(session: &Value, status: &str, now: i64) -> bool {
    let asking = session.get("asking").and_then(Value::as_bool) == Some(true);
    let archived = session.get("archived").and_then(Value::as_bool) == Some(true);
    let settled = session.get("settled").and_then(Value::as_bool) == Some(true);
    let snoozed = session.get("snoozedUntil").and_then(Value::as_i64).unwrap_or(0);
    match status {
        "all" => true,
        "needs" => asking && !archived && !settled && snoozed <= now,
        "working" => {
            session
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(|status| status != "idle" && status != "error")
                && !asking
                && !archived
                && !settled
                && snoozed <= now
        }
        "snoozed" => snoozed > now,
        other => session.get(other).and_then(Value::as_bool) == Some(true),
    }
}

fn keep_age(session: &Value, age: &str, now: i64, today: i64) -> bool {
    let at = session
        .get("updatedAt")
        .and_then(Value::as_str)
        .and_then(parse_epoch_ms)
        .unwrap_or(0);
    match age {
        "all" => true,
        "today" => at >= today,
        "week" => now.saturating_sub(at) <= 7 * 86_400_000,
        "month" => now.saturating_sub(at) <= 30 * 86_400_000,
        "older" => at < today,
        _ => false,
    }
}

fn parse_epoch_ms(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.timestamp_millis())
}

fn local_midnight_ms() -> i64 {
    let now = chrono::Local::now();
    now.date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|at| at.and_local_timezone(chrono::Local).earliest())
        .map(|at| at.timestamp_millis())
        .unwrap_or(now.timestamp_millis())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// `GET /api/sessions/preview?harnessId=&workspaceId=&sessionId=`: the last prompt and answer
/// of a live chat, else of the harness's own file, cut to a preview. Read only; the harness is
/// never started. A session with no reader, or one that is not the person's own, is refused.
pub async fn sessions_preview(State(state): State<AppState>, req: Request) -> Response {
    if let Some(refusal) = require_grant(&state, trusted_of(&req).as_ref(), "chat.read") {
        return refusal;
    }
    let (Some(harness_id), Some(workspace_id), Some(session_id)) = (
        query_param(&req, "harnessId"),
        query_param(&req, "workspaceId"),
        query_param(&req, "sessionId"),
    ) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harnessId, workspaceId and sessionId are required", None);
    };
    if harness_id.is_empty()
        || harness_id.chars().count() > 64
        || workspace_id.is_empty()
        || workspace_id.chars().count() > 128
        || session_id.is_empty()
        || session_id.chars().count() > 512
    {
        return error_response(StatusCode::BAD_REQUEST, "invalid_request", "harnessId, workspaceId and sessionId must be bounded", None);
    }
    let Some(adapter) = state.adapter_for(&harness_id) else {
        return error_response(StatusCode::NOT_FOUND, "unknown_harness", "No such harness", None);
    };
    let prefix = format!("{}:", adapter.id());
    let Some(native_id) = session_id.strip_prefix(&prefix) else {
        return error_response(StatusCode::BAD_REQUEST, "wrong_harness", "Session belongs to another harness", None);
    };
    let hidden = HiddenRules::load(&state);
    if let Some(kind) = hidden.kind(&state, adapter.as_ref(), adapter.id(), native_id) {
        return error_response(StatusCode::NOT_FOUND, "no_preview", hidden_text(kind), None);
    }
    let workspace = match state.workspaces().get(&workspace_id).await {
        Ok(workspace) => workspace,
        Err(error) => return workspace_refusal(error),
    };
    let live = state
        .chats()
        .live_for(adapter.id(), native_id);
    let items: Option<std::sync::Arc<Vec<Value>>> = if let Some(chat) = &live {
        Some(std::sync::Arc::new(chat.items()))
    } else if adapter.is_acp() {
        None
    } else {
        let reader = adapter.clone();
        let cwd = PathBuf::from(&workspace.path);
        let native = native_id.to_string();
        tokio::task::spawn_blocking(move || reader.transcript_shared(&cwd, &native))
            .await
            .ok()
            .flatten()
            .map(awui_core::envelope::visible_shared)
    };
    let Some(items) = items else {
        return error_response(StatusCode::NOT_FOUND, "no_preview", "That session cannot be read without opening it", None);
    };
    if items.is_empty() {
        return error_response(StatusCode::NOT_FOUND, "no_preview", "That session cannot be read without opening it", None);
    }
    Json(session_preview(&items, &workspace.path)).into_response()
}

/// The preview itself, with the reference's exact cuts: prompts without commands, the answer
/// after the last prompt, the model of the latest assistant record, and the files the last
/// edits or writes touched (relative to the project, newest last, at most eight).
fn session_preview(items: &[Value], cwd: &str) -> Value {
    let cut = |text: &str, limit: usize| {
        let text = text.trim();
        if text.chars().count() <= limit {
            text.to_string()
        } else {
            format!("{}…", text.chars().take(limit - 1).collect::<String>().trim_end())
        }
    };
    let prompts: Vec<usize> = items
        .iter()
        .enumerate()
        .filter_map(|(at, item)| {
            (item.get("kind").and_then(Value::as_str) == Some("user")
                && item.get("command").and_then(Value::as_bool) != Some(true))
            .then_some(at)
        })
        .collect();
    let last = prompts.last().copied();
    let tail = last.map_or(items, |at| &items[at + 1..]);
    let answer = tail.iter().rev().find(|item| {
        item.get("kind").and_then(Value::as_str) == Some("assistant")
            && item.get("text").and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty())
    });
    let model = items.iter().rev().find(|item| {
        item.get("kind").and_then(Value::as_str) == Some("assistant")
            && item.get("model").and_then(Value::as_str).is_some_and(|model| !model.is_empty())
    });
    let root = Path::new(cwd);
    let mut files: Vec<String> = Vec::new();
    for item in items.iter().filter(|item| {
        item.get("kind").and_then(Value::as_str) == Some("tool")
            && item.get("status").and_then(Value::as_str) != Some("error")
            && matches!(item.get("category").and_then(Value::as_str), Some("edit" | "write"))
    }) {
        for raw in item.get("paths").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let path = Path::new(raw);
            let file = if path.is_absolute() {
                match path.strip_prefix(root) {
                    Ok(relative) => relative.to_path_buf(),
                    Err(_) => continue,
                }
            } else {
                path.to_path_buf()
            };
            let file = file.to_string_lossy().to_string();
            if file.is_empty() || file == "." || file.starts_with("..") {
                continue;
            }
            files.retain(|other| other != &file);
            files.push(file);
        }
    }
    json!({
        "prompt": last
            .and_then(|at| items[at].get("text"))
            .and_then(Value::as_str)
            .map(|text| cut(text, 400)),
        "answer": answer
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .map(|text| cut(text, 1500)),
        "turns": prompts.len(),
        "model": model.and_then(|item| item.get("model")).cloned().unwrap_or(Value::Null),
        "files": files.iter().rev().take(8).rev().collect::<Vec<_>>(),
    })
}
