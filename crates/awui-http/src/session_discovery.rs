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
/// Transcript reads one search keeps in flight at once, matching the reference's pool.
const SEARCH_READERS: usize = 6;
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
pub(crate) fn workspace_problem(state: &AppState, adapter: &dyn Adapter, path: &str) -> Option<String> {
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
    match (awui_core::platform::real_path(left), awui_core::platform::real_path(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn status_available(state: &AppState, id: &str) -> bool {
    state.harnesses().into_iter().any(|status| status.id == id && status.available)
}

/// The adapter a route may use: the harness must exist, and it must be available now. A
/// harness that is installed but blocked is a 422 carrying the reason, as the reference says.
pub(crate) async fn available_adapter(state: &AppState, id: &str) -> Result<Arc<dyn Adapter>, Response> {
    let Some(status) = state.harness_now(id).await else {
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
    // A cold listing parses independent large stores. Keep blocking IO and parsing off async
    // workers, and do not make one harness's history wait for another's. The raw listing is
    // shared for two seconds; hidden rules, live chats, marks and workspaces are applied fresh
    // below on every request.
    let limit = if for_usage { USAGE_SESSIONS_PER_HARNESS } else { RECENT_SESSIONS_PER_HARNESS };
    let cache = state.sessions_cache().clone();
    let mut listings = tokio::task::JoinSet::new();
    for adapter in adapters {
        let roots = roots.clone();
        let cache = cache.clone();
        let identity = Arc::as_ptr(&adapter) as *const () as usize;
        let key = format!("{}:{limit}:{identity}:{:?}", adapter.id(), roots);
        listings.spawn(async move {
            let adapter_for_build = adapter.clone();
            let roots_for_build = roots.clone();
            let listed = cache
                .listing_or_build(&key, move || {
                    let adapter = adapter_for_build;
                    let roots = roots_for_build;
                    async move {
                        tokio::task::spawn_blocking(move || adapter.recent_sessions(&roots, limit))
                            .await
                            .unwrap_or_default()
                    }
                })
                .await;
            (adapter, listed)
        });
    }
    while let Some(result) = listings.join_next().await {
        let Ok((adapter, listed)) = result else { continue };
        let harness_id = adapter.id().to_string();
        let display_name = adapter.display_name().to_string();
        for session in listed.iter() {
            let native_id = session.native_id.clone();
            let id = format!("{harness_id}:{native_id}");
            if seen.contains(&id) {
                continue;
            }
            match hidden.kind(state, adapter.as_ref(), &harness_id, &native_id) {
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
                .live_for(&harness_id, &native_id);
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
                native_id,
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

/// A saved session's searchable text, kept under the version (`updatedAt` plus the
/// harness's source stamp when it has one) it was read at, as the reference's searcher does:
/// the text is what a search needs, a small part of a parsed transcript.
#[derive(Default, Clone)]
pub struct SearchTexts(std::sync::Arc<std::sync::Mutex<HeldTexts>>);

/// The kept texts, their total size, the next insert's number and the insertion order. The
/// order queue holds `(id, stored)` pairs so stale entries left by a replacement are skipped
/// without scanning the whole map; the oldest live `stored` is always the queue's front.
#[derive(Default)]
struct HeldTexts {
    texts: HashMap<String, SearchText>,
    bytes: usize,
    next: u64,
    order: std::collections::VecDeque<(String, u64)>,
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
    fn has(&self, id: &str) -> bool {
        self.0.lock().is_ok_and(|held| held.texts.contains_key(id))
    }

    fn put(&self, id: &str, version: String, entries: Arc<Vec<SearchEntry>>, model: Option<String>) {
        let Ok(mut held) = self.0.lock() else { return };
        held.put(id, version, entries, model, SEARCH_TEXT_SESSIONS, SEARCH_TEXT_BYTES);
    }
}

impl HeldTexts {
    fn put(&mut self, id: &str, version: String, entries: Arc<Vec<SearchEntry>>, model: Option<String>, max_sessions: usize, max_bytes: usize) {
        let size = entries.iter().map(|entry| entry.text.len()).sum();
        let stored = self.next;
        self.next += 1;
        self.bytes += size;
        if let Some(old) = self.texts.insert(id.to_string(), SearchText { version, entries, model, size, stored }) {
            self.bytes -= old.size;
        }
        self.order.push_back((id.to_string(), stored));
        while self.texts.len() > 1 && (self.texts.len() > max_sessions || self.bytes > max_bytes) {
            let Some((oldest, stored)) = self.order.pop_front() else { break };
            if self.texts.get(&oldest).is_some_and(|text| text.stored == stored)
                && let Some(gone) = self.texts.remove(&oldest)
            {
                self.bytes -= gone.size;
            }
        }
        // A repeated replacement leaves stale queue entries behind. Compact after at most one
        // extra copy of the live map, so memory stays O(live entries) with amortized O(1) work.
        let limit = self.texts.len().saturating_mul(2).max(64);
        if self.order.len() > limit {
            let texts = &self.texts;
            self.order.retain(|(id, stored)| texts.get(id).is_some_and(|text| text.stored == *stored));
        }
    }
}

/// The parts of one row a transcript read needs, owned so a prefetched read can run on its own task.
#[derive(Clone)]
struct ReadTarget {
    id: String,
    updated_at: Option<String>,
    live: Option<Arc<Chat>>,
    adapter: Option<Arc<dyn Adapter>>,
    cwd: String,
    native_id: String,
    unreadable: bool,
}

impl ReadTarget {
    fn of(row: &SessionRowView) -> Self {
        Self {
            id: row.id.clone(),
            updated_at: row.value["updatedAt"].as_str().map(str::to_string),
            live: row.live.clone(),
            adapter: row.adapter.clone(),
            cwd: row.cwd.clone(),
            native_id: row.native_id.clone(),
            unreadable: row.unreadable,
        }
    }
}

type ReadOutcome = (Option<Arc<Vec<SearchEntry>>>, Option<String>, bool, Option<awui_harness::types::SessionRow>);
type PendingRead = (usize, tokio::task::JoinHandle<ReadOutcome>);

/// A cached text version: the row's date plus the harness's cheap source stamp when it has one,
/// so an edited file misses even while the short listing cache still holds the old row date.
fn text_version(updated_at: &str, stamp: Option<&str>) -> String {
    match stamp {
        Some(stamp) => format!("{updated_at}\0{stamp}"),
        None => updated_at.to_string(),
    }
}

/// Read one target's searchable entries and the model its transcript names. A live chat is
/// read from memory; a saved one from the adapter's own store on a blocking worker. `None`
/// entries mean there was no reader (or it failed); the title is still searchable.
async fn entries_of(texts: &SearchTexts, target: ReadTarget) -> ReadOutcome {
    if let Some(chat) = &target.live {
        let mut model = None;
        let entries = chat.with_items(|items| {
            model = assistant_model(items);
            search_entries(items)
        });
        return (Some(Arc::new(entries)), model, false, None);
    }
    let Some(adapter) = target.adapter.filter(|_| !target.unreadable) else {
        return (None, None, false, None);
    };
    let updated = target.updated_at;
    // A harness without a source stamp keeps its text under the row date alone; an unchanged
    // warm row hits here without touching a blocking worker.
    if let Some(at) = updated.as_deref()
        && let Some(text) = texts.get(&target.id, at)
    {
        return (Some(text.entries), text.model, false, None);
    }
    let texts = texts.clone();
    let id = target.id;
    let cwd = target.cwd;
    let native_id = target.native_id;
    let read = tokio::task::spawn_blocking(move || {
        let cwd = Path::new(&cwd);
        let stamp = adapter.search_stamp(cwd, &native_id);
        let version = updated.as_deref().map(|at| text_version(at, stamp.as_deref()));
        if let Some(version) = version.as_deref()
            && let Some(text) = texts.get(&id, version)
        {
            return (Some(text.entries), text.model, false, None);
        }
        // An already cached session whose source stamp changed was edited on disk while the
        // short listing cache still carried its old title and date. Refresh its row too and
        // let the caller clear the listing caches after this search.
        let refreshed = if texts.has(&id) { adapter.session_row(cwd, &native_id) } else { None };
        let Some(items) = adapter.search_shared(cwd, &native_id) else {
            return (Some(Arc::default()), None, false, refreshed);
        };
        let items = awui_core::envelope::visible_shared(items);
        let model = assistant_model(&items);
        let entries = Arc::new(search_entries(&items));
        // A read that failed looks like an empty session, so nothing is kept for one.
        if let Some(version) = version.filter(|_| !items.is_empty()) {
            texts.put(&id, version, entries.clone(), model.clone());
        }
        (Some(entries), model, false, refreshed)
    });
    match read.await {
        Ok(outcome) => outcome,
        Err(_) => (None, None, true, None),
    }
}

/// The reference's `ChatSearcher::search`: every request reads what `texts` does not hold and keeps the same bounds, ordering, counts and honest content claims.
/// Transcript reads run ahead on a bounded pool; the decision loop still walks rows in order,
/// so results, counts and the wall-clock cutoff keep the sequential contract.
async fn search_rows(
    texts: &SearchTexts,
    rows: &[SessionRowView],
    workspaces: &[WorkspaceInfo],
    query: &str,
    cache: Option<&crate::sessions_cache::SessionsCache>,
) -> Value {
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
    // Prefetch up to SEARCH_READERS saved-session reads ahead of the ordered decision loop.
    // The queue holds at most one entry per in-flight row; dropped handles on an early stop
    // detach and finish the reads they already began, never more than the pool size.
    let mut pending: std::collections::VecDeque<PendingRead> = std::collections::VecDeque::new();
    let mut next_read = 0usize;
    let prefetch = |pending: &mut std::collections::VecDeque<PendingRead>, next: &mut usize| {
        if metadata {
            return;
        }
        while pending.len() < SEARCH_READERS && *next < rows.len() {
            let index = *next;
            *next += 1;
            if rows[index].unreadable {
                continue;
            }
            let target = ReadTarget::of(&rows[index]);
            let texts = texts.clone();
            pending.push_back((index, tokio::spawn(async move { entries_of(&texts, target).await })));
        }
    };
    let mut refreshed_listing = false;
    for (index, row) in rows.iter().enumerate() {
        if started.elapsed().as_millis() > SEARCH_BUDGET_MS {
            out_of_time = true;
            break;
        }
        if count >= MAX_RESULTS {
            break;
        }
        prefetch(&mut pending, &mut next_read);
        scanned += 1;
        let hit_without_content = metadata || row.unreadable;
        let (entries, model, read_failed, refreshed) = if hit_without_content {
            (None, None, false, None)
        } else {
            let front_is_row = pending.front().is_some_and(|(pending_index, _)| *pending_index == index);
            if front_is_row {
                let (_, handle) = pending.pop_front().expect("the prefetched row is at the front");
                match handle.await {
                    Ok(outcome) => outcome,
                    Err(_) => (None, None, true, None),
                }
            } else {
                // Defensive fallback: never reorder results because of a missing prefetch.
                entries_of(texts, ReadTarget::of(row)).await
            }
        };
        if read_failed {
            failed += 1;
        }
        let mut summary = row.summarize();
        let mut refreshed_session: Option<Value> = None;
        if let Some(fresh) = refreshed {
            let title = awui_core::envelope::title_without_memory(&fresh.title);
            let model = row.value.get("model").and_then(Value::as_str).unwrap_or("");
            summary = format!("{title} {} {} {model}", row.workspace_name, row.display_name);
            let mut session = row.value.clone();
            session["title"] = json!(title);
            if let Some(at) = fresh.updated_at {
                session["updatedAt"] = latest_iso(Some(at), row.live.as_ref().and_then(|chat| chat.talked_at()));
            }
            refreshed_session = Some(session);
            refreshed_listing = true;
        }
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
        let mut session = refreshed_session.unwrap_or_else(|| row.value.clone());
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
    if refreshed_listing && let Some(cache) = cache {
        cache.invalidate();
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
    let adapter = match available_adapter(&state, &id).await {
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
    Json(search_rows(state.search_texts(), &targets, &projects, &q, Some(state.sessions_cache())).await).into_response()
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
    Json(search_rows(state.search_texts(), &targets, &projects, &format!("{METADATA_QUERY}{q}"), Some(state.sessions_cache())).await).into_response()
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

#[cfg(test)]
mod tests {
    use super::*;
    use awui_core::chat_search::SearchEntry;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn small(text: &str) -> Arc<Vec<SearchEntry>> {
        Arc::new(vec![SearchEntry { kind: "prompt", turn: 1, text: text.to_string() }])
    }

    #[test]
    fn session_cap_evicts_oldest_and_a_reinserted_entry_becomes_newest() {
        let texts = SearchTexts::default();
        for index in 0..SEARCH_TEXT_SESSIONS {
            texts.put(&format!("s{index}"), "v1".into(), small("x"), None);
        }
        assert_eq!(texts.0.lock().unwrap().texts.len(), SEARCH_TEXT_SESSIONS);
        assert_eq!(texts.0.lock().unwrap().bytes, SEARCH_TEXT_SESSIONS);
        texts.put("s0", "v2".into(), small("x"), None);
        texts.put("s5000", "v1".into(), small("x"), None);
        let held = texts.0.lock().unwrap();
        assert_eq!(held.texts.len(), SEARCH_TEXT_SESSIONS);
        assert_eq!(held.bytes, SEARCH_TEXT_SESSIONS);
        assert!(held.texts.contains_key("s0") && held.texts["s0"].version == "v2", "a replacement is newest");
        assert!(!held.texts.contains_key("s1"), "the oldest live entry is evicted, not the replaced one");
        assert!(held.texts.contains_key("s5000"));
        drop(held);
        assert!(texts.get("s0", "v1").is_none());
        assert!(texts.get("s0", "v2").is_some());
    }

    #[test]
    fn byte_cap_evicts_oldest_and_keeps_a_single_oversized_entry() {
        let mut held = HeldTexts::default();
        held.put("a", "v1".into(), small("1234"), None, 10, 10);
        held.put("b", "v1".into(), small("5678"), None, 10, 10);
        assert_eq!(held.bytes, 8, "an entry at or below the byte cap is kept");
        held.put("c", "v1".into(), small("abcd"), None, 10, 10);
        assert!(!held.texts.contains_key("a"), "oldest is evicted past the byte cap");
        assert!(held.texts.contains_key("b") && held.texts.contains_key("c"));
        assert_eq!(held.bytes, 8);
        held.put("b", "v2".into(), small("wxyz"), None, 10, 10);
        held.put("d", "v1".into(), small("1234"), None, 10, 10);
        assert!(!held.texts.contains_key("c"), "replacement made b newest, so c is oldest");
        assert!(held.texts.contains_key("b") && held.texts.contains_key("d"));
        assert_eq!(held.bytes, 8);
        let mut one = HeldTexts::default();
        one.put("huge", "v1".into(), small("0123456789ab"), None, 10, 10);
        assert_eq!(one.bytes, 12);
        assert!(one.texts.contains_key("huge"), "the last entry is never evicted");
    }

    #[test]
    fn queue_eviction_matches_a_full_oldest_scan_under_mixed_caps() {
        let mut held = HeldTexts::default();
        let mut reference: HashMap<String, (usize, u64)> = HashMap::new();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = 0u64;
        for step in 0..500 {
            let mut rand = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed
            };
            let id = format!("s{}", rand() % 9);
            let text = "x".repeat((rand() % 7) as usize);
            held.put(&id, format!("v{step}"), small(&text), None, 4, 12);
            reference.insert(id, (text.len(), next));
            next += 1;
            let mut bytes: usize = reference.values().map(|(size, _)| *size).sum();
            while reference.len() > 1 && (reference.len() > 4 || bytes > 12) {
                let oldest = reference
                    .iter()
                    .min_by_key(|(_, (_, stored))| *stored)
                    .map(|(id, _)| id.clone())
                    .expect("min over a nonempty map");
                let (gone, _) = reference.remove(&oldest).expect("the selected oldest exists");
                bytes -= gone;
            }
            assert_eq!(held.bytes, bytes, "byte total at step {step}");
            assert_eq!(held.texts.len(), reference.len(), "entry count at step {step}");
            for (id, (size, stored)) in &reference {
                let kept = held.texts.get(id).unwrap_or_else(|| panic!("{id} missing at step {step}"));
                assert_eq!(kept.size, *size, "size of {id} at step {step}");
                assert_eq!(kept.stored, *stored, "order of {id} at step {step}");
            }
            assert!(held.order.len() <= held.texts.len().saturating_mul(2).max(64), "order queue stays bounded");
        }
    }

    #[test]
    fn repeated_replacements_keep_the_order_queue_bounded() {
        let texts = SearchTexts::default();
        let entry = small("x");
        for index in 0..1000 {
            texts.put("same", format!("v{index}"), entry.clone(), None);
        }
        let held = texts.0.lock().unwrap();
        assert_eq!(held.texts.len(), 1);
        assert_eq!(held.bytes, 1);
        assert!(held.order.len() <= 64, "order queue compacted to {} entries", held.order.len());
    }

    struct SlowReadAdapter {
        active: Arc<AtomicUsize>,
        peak: Arc<AtomicUsize>,
    }

    struct NoChat;
    impl awui_harness::types::LiveChat for NoChat {
        fn native_id(&self) -> String { String::new() }
        fn prompt(&self, _text: String, _source: Option<&'static str>) {}
        fn stop(&self) {}
    }

    impl Adapter for SlowReadAdapter {
        fn id(&self) -> &str { "slow-read" }
        fn display_name(&self) -> &str { "Slow read" }
        fn capabilities(&self) -> awui_harness::types::Capabilities { Default::default() }
        fn history(&self, _cwd: &Path, native_id: &str) -> Vec<Value> {
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(active, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(25));
            self.active.fetch_sub(1, Ordering::SeqCst);
            vec![json!({"kind":"user","id":"u","text":format!("needle for {native_id}")})]
        }
        fn open(&self, _resume: Option<&str>, _cwd: &Path, _options: awui_harness::types::OpenChat) -> (Box<dyn awui_harness::types::LiveChat>, tokio::sync::mpsc::UnboundedReceiver<awui_harness::types::HarnessEvent>) {
            let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
            (Box::new(NoChat), rx)
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn search_reads_transcripts_in_parallel_and_keeps_row_order() {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let adapter: Arc<dyn Adapter> = Arc::new(SlowReadAdapter { active: active.clone(), peak: peak.clone() });
        let rows: Vec<SessionRowView> = (0..10)
            .map(|index| {
                let id = format!("slow-read:row-{index}");
                SessionRowView {
                    value: json!({"id": id, "harnessId": "slow-read", "title": format!("Row {index}"), "updatedAt": "2026-01-01T00:00:00.000Z", "workspaceId": "w1"}),
                    id,
                    harness_id: "slow-read".into(),
                    workspace_id: "w1".into(),
                    workspace_name: "Project".into(),
                    display_name: "Slow read".into(),
                    live: None,
                    adapter: Some(adapter.clone()),
                    cwd: "/w".into(),
                    native_id: format!("row-{index}"),
                    unreadable: false,
                }
            })
            .collect();
        let texts = SearchTexts::default();
        let found = search_rows(&texts, &rows, &[], "needle", None).await;
        let ids: Vec<&str> = found["results"].as_array().unwrap().iter().filter_map(|result| result["session"]["id"].as_str()).collect();
        let expected: Vec<String> = (0..10).map(|index| format!("slow-read:row-{index}")).collect();
        assert_eq!(ids, expected.iter().map(String::as_str).collect::<Vec<_>>(), "results stay in row order");
        assert!(peak.load(Ordering::SeqCst) >= 2, "more than one transcript read ran at once");
        assert!(peak.load(Ordering::SeqCst) <= SEARCH_READERS, "the reader pool stayed bounded");
    }
}
