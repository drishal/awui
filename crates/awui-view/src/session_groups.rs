//! Project grouping and calendar rows for the sidebar, ported from `src/web/session-groups.ts`.
//! The pure selectors own placement and ordering; clients supply active-row predicates. Calendar
//! calculations take milliseconds since midnight UTC for their fixed zone offset, never a clock, so
//! DST zones must supply the offset applicable at that instant rather than a timezone's annual mean.


use awui_client::{ChatStatus, SessionUsage, Workspace};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::BTreeMap;


/// An earlier version of a bot (`GET /api/bots/{id}/revisions`) and the fields it holds differently from the bot now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotRevision {
    pub revision: u64,
    pub updated_at: f64,
    pub changed: Vec<String>,
}

/// A project's place in its repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Checkout {
    pub repo: String,
    pub branch: Option<String>,
    pub primary: bool,
}
/// A reusable bot profile, limited to the fields `botOf` and its row's hover facts consume. Other
/// protocol fields remain harmless input data instead of forcing the sidebar to model Board state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BotProfile {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// Team's profile fields are optional here so the sidebar's smaller payload stays unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispatcher: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<i64>,
    /// Protocol and audit fields Team passes back to its caller unchanged.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
/// A herdr pane's live state, kept as its wire word for forward compatibility.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HerdrStatus {
    pub pane_id: String,
    pub status: String,
}

/// A delegated chat's parent, when its live chat still carries that lineage.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatLineage {
    pub kind: String,
    pub task_id: String,
    pub parent_chat_id: String,
    pub parent_title: Option<String>,
    pub depth: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// The one state an agent may publish for its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatusState {
    Working,
    Blocked,
    Review,
    Done,
}

/// An agent-published sentence and its timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatusLine {
    pub state: AgentStatusState,
    pub comment: String,
    pub at: i64,
}

/// The view's `ProjectSession`. `workspaceId` is required here, unlike the tolerant server DTO:
/// every sidebar selector needs a project identity, and missing branch/status fields become `Value`
/// only where they are not part of this view's model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectSession {
    pub id: String,
    pub harness_id: String,
    pub title: String,
    pub updated_at: Option<String>,
    pub workspace_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<SessionUsage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delegated_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_chat_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<ChatStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbox: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asking: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lineage: Option<ChatLineage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_status: Option<AgentStatusLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub herdr: Option<HerdrStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handover: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handover_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The linked computer a session lives on (`GET /api/sessions?computers=1` tags each remote row); absent for this one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<awui_client::ComputerInfo>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// A sidebar's sessions, workspaces, and optional checkout/icon metadata.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionsOverview {
    pub workspaces: Vec<Workspace>,
    pub sessions: Vec<ProjectSession>,
    pub errors: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub checkouts: BTreeMap<String, Checkout>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub orders: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub icons: BTreeMap<String, Value>,
}

/// Whether a chat is doing something, including a harness that is still starting.
pub fn is_busy(status: Option<&ChatStatus>) -> bool {
    matches!(status, Some(ChatStatus::Starting | ChatStatus::Running | ChatStatus::Stopping | ChatStatus::Compacting))
}

/// Whether a chat is on a turn. Starting a resumed harness is not work yet.
pub fn is_working(status: Option<&ChatStatus>) -> bool { status != Some(&ChatStatus::Starting) && is_busy(status) }

/// A session together with its project's grouping facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGroup {
    pub workspace: Workspace,
    pub sessions: Vec<ProjectSession>,
    pub current: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout: Option<Checkout>,
    pub shares_repo: bool,
}

/// Last activity in epoch milliseconds, or zero for a missing or invalid timestamp.
pub fn recency(session: &ProjectSession) -> f64 { session.updated_at.as_deref().and_then(parse_utc_date).unwrap_or(0.0) }

/// The repository branches that count as its default.
pub fn is_trunk_branch(branch: Option<&str>) -> bool { matches!(branch, Some("main" | "master" | "trunk" | "develop")) }

/// Inputs shared by all project lists.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GroupOptions {
    pub current_id: Option<String>,
    pub query: String,
    pub harness_id: Option<String>,
    pub show_archived: Option<bool>,
    pub show_settled: Option<bool>,
    pub show_snoozed: Option<bool>,
    pub active_ids: Option<Vec<String>>,
    pub order: Option<Vec<String>>,
    pub now: Option<f64>,
    pub week_starts_on: Option<u32>,
    /// Milliseconds east of UTC. Zero makes the golden and native calendar agree exactly.
    pub utc_offset_ms: Option<f64>,
}

/// Where one session belongs in the sidebar hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Needs,
    Working,
    Pinned,
    Project,
    Snoozed,
    Settled,
    Archived,
}

/// The open session can stay in its project while another row asks or runs above it.
pub fn place_of_with(session: &ProjectSession, opts: &GroupOptions, active: impl Fn(&ProjectSession) -> bool) -> Place {
    if session.archived == Some(true) {
        return Place::Archived;
    }
    let on_screen = active(session);
    if !on_screen && session.asking == Some(true) {
        return Place::Needs;
    }
    if !on_screen && is_working(session.status.as_ref()) {
        return Place::Working;
    }
    if session.snoozed_until.is_some_and(|at| at as f64 > opts.now.unwrap_or(f64::NEG_INFINITY)) {
        return Place::Snoozed;
    }
    if session.settled == Some(true) {
        return Place::Settled;
    }
    if session.pinned == Some(true) {
        return Place::Pinned;
    }
    Place::Project
}

/// Classify one row; `activeIds` in the options is the JSON alternative to an active callback.
pub fn place_of(session: &ProjectSession, opts: &GroupOptions) -> Place { place_of_with(session, opts, |s| is_active(s, opts)) }

fn is_active(s: &ProjectSession, opts: &GroupOptions) -> bool { opts.active_ids.as_ref().is_some_and(|ids| ids.iter().any(|id| id == &s.id)) }

/// The selected harness's title matches, with `"all"` as the explicit mixed-harness sentinel.
pub fn visible_sessions(overview: &SessionsOverview, opts: &GroupOptions) -> Vec<ProjectSession> {
    let q = opts.query.trim().to_lowercase();
    overview.sessions.iter().filter(|s| (opts.harness_id.as_deref() == Some("all") || Some(s.harness_id.as_str()) == opts.harness_id.as_deref()) && (q.is_empty() || s.title.to_lowercase().contains(&q))).cloned().collect()
}

fn group_activity(group: &ProjectGroup) -> f64 { group.sessions.iter().map(recency).fold(0.0, f64::max) }
fn tier(group: &ProjectGroup) -> u8 {
    if group.current { 0 } else if group.checkout.as_ref().is_some_and(|c| is_trunk_branch(c.branch.as_deref())) { 1 } else { 2 }
}
fn by_name(a: &ProjectGroup, b: &ProjectGroup) -> Ordering { a.workspace.name.cmp(&b.workspace.name) }

/// Group matching sessions by workspace, keep one repository's workspaces together, and order newest first.
pub fn group_by_project(overview: &SessionsOverview, opts: &GroupOptions) -> Vec<ProjectGroup> {
    let searching = !opts.query.trim().is_empty();
    let mut groups: Vec<ProjectGroup> = overview.workspaces.iter().map(|workspace| ProjectGroup { workspace: workspace.clone(), sessions: vec![], current: workspace.id == opts.current_id.as_deref().unwrap_or(""), checkout: overview.checkouts.get(&workspace.id).cloned(), shares_repo: false }).collect();
    for session in visible_sessions(overview, opts) {
        let place = place_of(&session, opts);
        let shown = searching || place == Place::Project || (place == Place::Archived && opts.show_archived == Some(true)) || (place == Place::Settled && opts.show_settled == Some(true)) || (place == Place::Snoozed && opts.show_snoozed == Some(true));
        if shown && let Some(group) = groups.iter_mut().find(|g| g.workspace.id == session.workspace_id) {
            group.sessions.push(session);
        }
    }
    groups.retain(|g| !g.sessions.is_empty() || (g.current && !searching));
    for group in &mut groups {
        group.sessions.sort_by(|a, b| recency(b).total_cmp(&recency(a)));
    }
    let mut clusters: Vec<Vec<ProjectGroup>> = Vec::new();
    for group in groups {
        let repo = group.checkout.as_ref().map(|c| c.repo.clone());
        if let Some(cluster) = repo.as_ref().and_then(|repo| clusters.iter_mut().find(|c| c[0].checkout.as_ref().is_some_and(|x| &x.repo == repo))) {
            cluster.push(group);
        } else {
            clusters.push(vec![group]);
        }
    }
    for cluster in &mut clusters {
        let shared = cluster.len() > 1;
        for group in cluster.iter_mut() {
            group.shares_repo = shared;
        }
        cluster.sort_by(|a, b| tier(a).cmp(&tier(b)).then_with(|| group_activity(b).total_cmp(&group_activity(a))).then_with(|| by_name(a, b)));
    }
    clusters.sort_by(|a, b| new_est(b).total_cmp(&new_est(a)).then_with(|| by_name(&a[0], &b[0])));
    clusters.into_iter().flatten().collect()
}
fn new_est(groups: &[ProjectGroup]) -> f64 { groups.iter().map(group_activity).fold(0.0, f64::max) }

/// The three lists above projects, and what each archived/settled/snoozed toggle would restore.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SidebarSections {
    pub needs: Vec<ProjectSession>,
    pub working: Vec<ProjectSession>,
    pub pinned: Vec<ProjectSession>,
    pub counts: PlaceCounts,
}

/// Counts of hidden non-project rows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaceCounts {
    pub snoozed: usize,
    pub settled: usize,
    pub archived: usize,
}

/// Collect the lists above projects; a search deliberately disables them.
pub fn sidebar_sections(overview: &SessionsOverview, opts: &GroupOptions) -> SidebarSections {
    let mut out = SidebarSections::default();
    if !opts.query.trim().is_empty() {
        return out;
    }
    for session in &overview.sessions {
        if !(opts.harness_id.as_deref() == Some("all") || Some(session.harness_id.as_str()) == opts.harness_id.as_deref()) { continue; }
        match place_of(session, opts) {
            Place::Needs => out.needs.push(session.clone()),
            Place::Working => out.working.push(session.clone()),
            Place::Pinned => out.pinned.push(session.clone()),
            Place::Snoozed => out.counts.snoozed += 1,
            Place::Settled => out.counts.settled += 1,
            Place::Archived => out.counts.archived += 1,
            Place::Project => {}
        }
    }
    out
}

/// The pinned list above projects, empty while searching.
pub fn pinned_sessions(overview: &SessionsOverview, opts: &GroupOptions) -> Vec<ProjectSession> { sidebar_sections(overview, opts).pinned }

/// Archived sessions from the selected harness.
pub fn archived_count(overview: &SessionsOverview, harness_id: Option<&str>) -> usize { overview.sessions.iter().filter(|s| Some(s.harness_id.as_str()) == harness_id && s.archived == Some(true)).count() }

/// One snooze choice and its epoch end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnoozeOption {
    pub label: String,
    pub until: i64,
}

/// A short wake time with an en-US-style 12-hour clock, independent of the host locale.
pub fn wake_label(at: f64, now: f64, utc_offset_ms: f64) -> String {
    let time = clock_words(at, utc_offset_ms);
    let day = day_start(now, utc_offset_ms);
    let delta = at - day;
    let day_words = if delta < DAY_MS { String::new() } else if delta < 2.0 * DAY_MS { "Tomorrow ".into() } else { format!("{} ", weekday(at, utc_offset_ms)) };
    format!("{day_words}{time}")
}

/// An hour, tomorrow at nine, or next Monday at nine in the supplied fixed offset.
pub fn snooze_options(now: f64, utc_offset_ms: f64) -> Vec<SnoozeOption> {
    let today = civil_at(now, utc_offset_ms);
    let to_monday = match today.week_day { 1 => 7, 0 => 1, day => 8 - day };
    vec![
        SnoozeOption { label: "For an hour".into(), until: (now + 3_600_000.0) as i64 },
        SnoozeOption { label: "Until tomorrow".into(), until: at_nine(now, 1, utc_offset_ms) },
        SnoozeOption { label: "Until next week".into(), until: at_nine(now, to_monday, utc_offset_ms) },
    ]
}

/// Tomorrow at nine as a `datetime-local` value in the supplied fixed offset.
pub fn snooze_input_default(now: f64, utc_offset_ms: f64) -> String { local_datetime_input(at_nine(now, 1, utc_offset_ms) as f64, utc_offset_ms) }

/// A local datetime input as epoch milliseconds, only while it is in the future.
pub fn snooze_input_at(value: &str, now: f64, utc_offset_ms: f64) -> Option<i64> {
    let at = parse_local_datetime(value, utc_offset_ms)?;
    (at.is_finite() && at > now).then_some(at as i64)
}

/// A calendar date-group key and its English label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DateGroup {
    pub key: String,
    pub label: String,
}

/// Compare dates in the supplied fixed UTC offset, not against a process timezone.
pub fn date_group(ms: f64, now: f64, week_starts_on: u32, utc_offset_ms: f64) -> DateGroup {
    if ms <= 0.0 {
        return DateGroup { key: "undated".into(), label: "Older".into() };
    }
    let day = civil_at(ms, utc_offset_ms);
    let today = civil_at(now, utc_offset_ms);
    let day_start = day_start(days_from_civil(day.year, day.month, day.day) as f64 * DAY_MS, utc_offset_ms);
    let today_start = self::day_start(days_from_civil(today.year, today.month, today.day) as f64 * DAY_MS, utc_offset_ms);
    let days = days_from_civil(today.year, today.month, today.day) - days_from_civil(day.year, day.month, day.day);
    if days <= 0 {
        return DateGroup { key: "today".into(), label: "Today".into() };
    }
    if days == 1 {
        return DateGroup { key: "yesterday".into(), label: "Yesterday".into() };
    }
    let to_week_start = (today.week_day - week_starts_on as i64).rem_euclid(7);
    if day_start >= today_start - to_week_start as f64 * DAY_MS {
        return DateGroup { key: "this-week".into(), label: "Earlier this week".into() };
    }
    if day_start >= today_start - (to_week_start + 7) as f64 * DAY_MS {
        return DateGroup { key: "last-week".into(), label: "Last week".into() };
    }
    let same_year = day.year == today.year;
    if same_year && day.month == today.month {
        return DateGroup { key: "this-month".into(), label: "Earlier this month".into() };
    }
    let month = MONTHS[(day.month - 1) as usize];
    DateGroup { key: format!("m-{}-{}", day.year, day.month - 1), label: if same_year { month.into() } else { format!("{month} {}", day.year) } }
}

/// Where the unlabelled recent run ends. Negative infinity is one run; positive infinity is none.
pub fn head_cutoff(times: &[f64], now: f64, week_starts_on: u32, utc_offset_ms: f64) -> f64 {
    let mut t = times.to_vec();
    t.sort_by(|a, b| b.total_cmp(a));
    let mut best: Option<usize> = None;
    let mut best_score = f64::INFINITY;
    let mut ended = false;
    for i in 1..t.len() {
        let gap = t[i - 1] - t[i];
        let ends = gap > MAX_RUN_GAP_MS;
        if gap >= MIN_BREAK_MS || ends {
            let score = ((i as f64) / 5.0).ln().abs();
            if score < best_score {
                best_score = score;
                best = Some(i);
                ended = ends;
            }
        }
        if ends {
            break;
        }
    }
    let Some(best) = best else { return f64::NEG_INFINITY };
    if ended && date_group(t[0], now, week_starts_on, utc_offset_ms).key == date_group(t[best], now, week_starts_on, utc_offset_ms).key {
        return f64::INFINITY;
    }
    t[best - 1]
}

/// One calendar divider or one session row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", rename_all_fields = "camelCase")]
pub enum ProjectRow {
    #[serde(rename = "divider")]
    Divider { key: String, label: String },
    #[serde(rename = "session")]
    Session { s: ProjectSession, group: String },
}

/// A project's rows with an unlabelled recent run and stable hand-made reordering inside each run.
pub fn project_rows(sessions: &[ProjectSession], opts: &GroupOptions) -> Vec<ProjectRow> {
    let now = opts.now.unwrap_or(0.0);
    let week_starts_on = opts.week_starts_on.unwrap_or(1);
    let offset = opts.utc_offset_ms.unwrap_or(0.0);
    let mut sorted = sessions.to_vec();
    sorted.sort_by(|a, b| recency(b).total_cmp(&recency(a)));
    let times = sorted.iter().map(recency).filter(|t| *t > 0.0).collect::<Vec<_>>();
    let cutoff = head_cutoff(&times, now, week_starts_on, offset);
    let mut runs: Vec<(String, String, Vec<ProjectSession>)> = Vec::new();
    for session in sorted {
        let at = recency(&session);
        let group = if at > 0.0 && at >= cutoff { DateGroup { key: "recent".into(), label: String::new() } } else { date_group(at, now, week_starts_on, offset) };
        if runs.last().is_some_and(|run| run.0 == group.key) {
            runs.last_mut().unwrap().2.push(session);
        } else {
            runs.push((group.key, group.label, vec![session]));
        }
    }
    let rank = opts.order.as_deref().unwrap_or(&[]);
    let mut rows = Vec::new();
    for (key, label, mut sessions) in runs {
        let slots = sessions.iter().enumerate().filter(|(_, s)| rank.contains(&s.id)).map(|(i, _)| i).collect::<Vec<_>>();
        let mut ranked = slots.iter().map(|i| sessions[*i].clone()).collect::<Vec<_>>();
        ranked.sort_by_key(|s| rank.iter().position(|id| id == &s.id).unwrap());
        for (slot, session) in slots.into_iter().zip(ranked) {
            sessions[slot] = session;
        }
        if !rows.is_empty() && key != "recent" {
            rows.push(ProjectRow::Divider { key: key.clone(), label });
        }
        rows.extend(sessions.into_iter().map(|s| ProjectRow::Session { s, group: key.clone() }));
    }
    rows
}

/// A move beside another row, or one position within its current group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", untagged)]
pub enum MoveTo {
    Target { target: String, place: MovePlace },
    Delta { delta: i32 },
}

/// Before or after a drop target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovePlace {
    Before,
    After,
}

/// The whole session id order after a move; `None` refuses a move between calendar groups.
pub fn moved_order(rows: &[ProjectRow], id: &str, to: &MoveTo) -> Option<Vec<String>> {
    let sessions = rows.iter().filter_map(|row| match row { ProjectRow::Session { s, group } => Some((s, group)), _ => None }).collect::<Vec<_>>();
    let from = sessions.iter().position(|(s, _)| s.id == id)?;
    let (target, place) = match to {
        MoveTo::Delta { delta } => {
            let next = sessions.get(from.checked_add_signed(*delta as isize)?)?;
            if next.1 != sessions[from].1 {
                return None;
            }
            (next.0.id.clone(), if *delta < 0 { MovePlace::Before } else { MovePlace::After })
        }
        MoveTo::Target { target, place } => {
            let other = sessions.iter().find(|(s, _)| s.id == *target)?;
            if other.1 != sessions[from].1 || target == id {
                return None;
            }
            (target.clone(), *place)
        }
    };
    let mut ids = sessions.into_iter().map(|(s, _)| s.id.clone()).filter(|x| x != id).collect::<Vec<_>>();
    let at = ids.iter().position(|x| x == &target)? + usize::from(place == MovePlace::After);
    ids.insert(at, id.into());
    Some(ids)
}

/// One date-labelled section in a focused project's session list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistorySection {
    pub label: String,
    pub sessions: Vec<ProjectSession>,
}

/// A focused project's dated list and the other visible projects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusedProject {
    pub workspace: Workspace,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout: Option<Checkout>,
    pub sections: Vec<HistorySection>,
    pub all_count: usize,
    pub rest: Vec<ProjectGroup>,
}

/// Focus one project; needs, working, and pinned rows remain in their own lists above it.
pub fn focus_project(overview: &SessionsOverview, workspace_id: &str, opts: &GroupOptions) -> Option<FocusedProject> {
    let workspace = overview.workspaces.iter().find(|w| w.id == workspace_id)?.clone();
    let scoped = GroupOptions { current_id: Some(workspace_id.into()), ..opts.clone() };
    let groups = group_by_project(overview, &scoped);
    let here = groups.iter().find(|g| g.workspace.id == workspace_id);
    let sessions: Vec<ProjectSession> = here.map(|g| g.sessions.iter().filter(|s| !matches!(place_of(s, opts), Place::Needs | Place::Working | Place::Pinned)).cloned().collect()).unwrap_or_default();
    let mut out = Vec::new();
    let mut label = String::new();
    for row in project_rows(&sessions, opts) {
        match row {
            ProjectRow::Divider { label: next, .. } => label = next,
            ProjectRow::Session { s, .. } => {
                if out.last().is_none_or(|last: &HistorySection| last.label != label) {
                    out.push(HistorySection { label: label.clone(), sessions: vec![] });
                }
                out.last_mut().unwrap().sessions.push(s);
            }
        }
    }
    Some(FocusedProject { workspace, checkout: overview.checkouts.get(workspace_id).cloned(), sections: out, all_count: visible_sessions(overview, opts).len(), rest: groups.into_iter().filter(|g| g.workspace.id != workspace_id && !g.sessions.is_empty()).collect() })
}

/// The workspace choices for a focused header's switcher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionScope {
    pub workspace: Workspace,
    pub count: usize,
    pub current: bool,
}

/// List the scope switcher in the same project order.
pub fn session_scope(overview: &SessionsOverview, opts: &GroupOptions) -> Vec<SessionScope> { group_by_project(overview, opts).into_iter().map(|g| SessionScope { workspace: g.workspace, count: g.sessions.len(), current: g.current }).collect() }

pub(crate) const DAY_MS: f64 = 86_400_000.0;
const MIN_BREAK_MS: f64 = 1_800_000.0;
const MAX_RUN_GAP_MS: f64 = 28_800_000.0;
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// Collapse runs of the one whitespace class, as JavaScript's `\s` replacement does.
pub(crate) fn flatten_whitespace(text: &str) -> String {
    let mut out = String::new();
    let mut spaced = false;
    for c in text.chars() {
        if is_js_whitespace(c) {
            if !spaced { out.push(' '); }
            spaced = true;
        } else {
            out.push(c);
            spaced = false;
        }
    }
    out
}

/// The browser's trim semantics, shared with prompts and other native text inputs.
pub(crate) use crate::strings::{is_js_whitespace, trim_js, trim_js_end};

/// One Markdown link or image, with its parenthesized destination omitted. The web recognizes no
/// spaces in a destination, so a malformed or complex link stays just as the title author wrote it.
pub(crate) fn replace_links(text: &str, allow_space: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open + 1..].find(']').map(|x| open + 1 + x) else { break };
        if !rest[open + 1..close].contains(['[', ']']) && rest.as_bytes().get(close + 1) == Some(&b'(') && let Some(end) = rest[close + 2..].find(')').map(|x| close + 2 + x) {
            let href = &rest[close + 2..end];
            if (allow_space || !href.chars().any(is_js_whitespace)) && !href.contains('(') {
                out.push_str(&rest[..if open > 0 && rest.as_bytes()[open - 1] == b'!' { open - 1 } else { open }]);
                out.push_str(&rest[open + 1..close]);
                rest = &rest[end + 1..];
                continue;
            }
        }
        out.push_str(&rest[..open + 1]);
        rest = &rest[open + 1..];
    }
    out.push_str(rest);
    out
}


/// Fenced blocks disappear wholesale, including an unterminated block.
fn strip_fences(text: &str) -> String {
    if let Some(start) = text.find("```") {
        let after = &text[start + 3..];
        let end = after.find("```").map_or(text.len(), |x| start + 3 + x + 3);
        return [&text[..start], &text[end..]].concat();
    }
    text.into()
}

/// A hover preview keeps Markdown's words, not its presentation.
pub fn plain_preview(text: &str) -> String {
    let stripped = strip_fences(text);
    let mut lines = Vec::new();
    let mut blanks = 0;
    for line in stripped.split('\n') {
        if line.is_empty() {
            blanks += 1;
            if blanks < 2 { lines.push(String::new()); }
            continue;
        }
        blanks = 0;
        let trimmed = line.trim_start_matches([' ', '\t']);
        let indent = line.len() - trimmed.len();
        let heading = indent <= 3 && trimmed.starts_with('#') && trimmed.chars().take_while(|c| *c == '#').count() <= 6 && trimmed.chars().nth(trimmed.chars().take_while(|c| *c == '#').count()).is_some_and(|c| matches!(c, ' ' | '\t'));
        if heading {
            lines.push(trimmed.trim_start_matches('#').trim_start_matches([' ', '\t']).into());
        } else if trimmed.starts_with(['-', '*', '+']) && trimmed.chars().nth(1).is_some_and(|c| matches!(c, ' ' | '\t')) {
            lines.push(format!("• {}", &trimmed[1..].trim_start_matches([' ', '\t'])));
        } else {
            lines.push(line.into());
        }
    }
    let out = lines.join("\n").replace("**", "").replace("__", "").replace('`', "");
    trim_js(&replace_links(&out, true)).into()
}

#[derive(Clone, Copy)]
struct Civil { year: i64, month: u32, day: i64, week_day: i64 }
fn civil_at(ms: f64, offset_ms: f64) -> Civil {
    let days = ((ms + offset_ms) / DAY_MS).floor() as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Civil { year, month: month as u32, day, week_day: (days + 4).rem_euclid(7) }
}

fn days_from_civil(year: i64, month: u32, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = month as i64 + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Midnight of the timestamp's local day in its fixed millisecond offset from UTC.
pub(crate) fn day_start(ms: f64, offset_ms: f64) -> f64 { ((ms + offset_ms) / DAY_MS).floor() * DAY_MS - offset_ms }
fn at_nine(now: f64, days: i64, offset_ms: f64) -> i64 {
    let today = civil_at(now, offset_ms);
    (days_from_civil(today.year, today.month, today.day + days) as f64 * DAY_MS + 9.0 * 3_600_000.0 - offset_ms) as i64
}
fn clock_words(ms: f64, offset_ms: f64) -> String {
    let seconds = (ms + offset_ms) / 1000.0;
    let hour = seconds.div_euclid(3600.0) as i64 % 24;
    let minute = seconds.div_euclid(60.0) as i64 % 60;
    format!("{}:{minute:02} {}", if hour % 12 == 0 { 12 } else { hour % 12 }, if hour < 12 { "AM" } else { "PM" })
}
fn weekday(ms: f64, offset_ms: f64) -> &'static str { WEEKDAYS[civil_at(ms, offset_ms).week_day as usize] }
/// A `datetime-local` input's text for an instant, in a fixed UTC offset.
pub fn local_datetime_input(ms: f64, offset_ms: f64) -> String {
    let date = civil_at(ms, offset_ms);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}", date.year, date.month, date.day, ((ms + offset_ms) / 3_600_000.0).rem_euclid(24.0) as i64, ((ms + offset_ms) / 60_000.0).rem_euclid(60.0) as i64)
}
/// Parse a `datetime-local` input's text (`YYYY-MM-DDTHH:mm`) in a fixed UTC
/// offset, rejecting impossible dates the way the input itself would.
pub fn parse_local_datetime(value: &str, offset_ms: f64) -> Option<f64> {
    let (date, clock) = value.split_once('T')?;
    let mut date = date.split('-');
    let (year, month, day) = (date.next()?.parse::<i64>().ok()?, date.next()?.parse::<u32>().ok()?, date.next()?.parse::<i64>().ok()?);
    if date.next().is_some() || !(1..=12).contains(&month) { return None; }
    let mut clock = clock.split(':');
    let (hour, minute) = (clock.next()?.parse::<i64>().ok()?, clock.next()?.parse::<f64>().ok()?);
    if clock.next().is_some() || !(0..24).contains(&hour) || !(0.0..60.0).contains(&minute) { return None; }
    let date = civil_at(days_from_civil(year, month, day) as f64 * DAY_MS, 0.0);
    if date.year != year || date.month != month || date.day != day { return None; }
    Some(days_from_civil(year, month, day) as f64 * DAY_MS + hour as f64 * 3_600_000.0 + minute * 60_000.0 - offset_ms)
}

/// Parse the ISO forms real session timestamps use, including fractions and named timezone offsets.
pub(crate) fn parse_utc_date(value: &str) -> Option<f64> {
    let raw = value.as_bytes();
    if raw.len() < 20 || raw.get(4) != Some(&b'-') || raw.get(7) != Some(&b'-') || !matches!(raw.get(10), Some(b'T' | b' ')) || raw.get(13) != Some(&b':') || raw.get(16) != Some(&b':') {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        let s = value.get(from..to)?;
        if s.len() != to - from || !s.bytes().all(|b| b.is_ascii_digit()) { return None; }
        s.parse().ok()
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month) || !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) { return None; }
    let days = days_from_civil(year, month as u32, day);
    let date = civil_at(days as f64 * DAY_MS, 0.0);
    if date.year != year || date.month != month as u32 || date.day != day { return None; }
    let mut at = 19;
    let mut fraction = 0.0;
    if raw.get(at) == Some(&b'.') {
        at += 1;
        let start = at;
        while raw.get(at).is_some_and(u8::is_ascii_digit) { at += 1; }
        if at == start { return None; }
        fraction = format!("0.{}", &value[start..at]).parse::<f64>().ok()?;
    }
    let offset = match raw.get(at) {
        Some(b'Z') if at + 1 == raw.len() => 0.0,
        Some(b'+' | b'-') if at + 6 == raw.len() => {
            let sign = if raw[at] == b'+' { 1.0 } else { -1.0 };
            let hours = number(at + 1, at + 3)?;
            let minutes = number(at + 4, at + 6)?;
            if raw.get(at + 3) != Some(&b':') || hours > 23 || minutes > 59 { return None; }
            sign * (hours * 60 + minutes) as f64 * 60_000.0
        }
        _ => return None,
    };
    Some(days as f64 * DAY_MS + hour as f64 * 3_600_000.0 + minute as f64 * 60_000.0 + second as f64 * 1000.0 + fraction * 1000.0 - offset)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    /// Test timestamps reuse the production civil conversion, never a process clock.
    pub(crate) fn iso_utc(ms: f64) -> String {
        let date = civil_at(ms, 0.0);
        let hour = (ms / 3_600_000.0).rem_euclid(24.0) as i64;
        let minute = (ms / 60_000.0).rem_euclid(60.0) as i64;
        let second = (ms / 1000.0).rem_euclid(60.0) as i64;
        let milliseconds = ms.rem_euclid(1000.0) as i64;
        let fraction = if milliseconds == 0 { String::new() } else { format!(".{milliseconds:03}") };
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{fraction}Z", date.year, date.month, date.day, hour, minute, second)
    }

    fn ws(id: &str) -> Workspace { Workspace { id: id.into(), path: format!("/home/u/{id}"), name: id.into(), direnv: None } }
    fn s(id: &str, workspace_id: &str, harness_id: &str, updated_at: &str) -> ProjectSession {
        ProjectSession { id: id.into(), workspace_id: workspace_id.into(), harness_id: harness_id.into(), title: id.into(), updated_at: Some(updated_at.into()), ..Default::default() }
    }
    fn opts(harness_id: &str, now: f64) -> GroupOptions { GroupOptions { current_id: None, query: String::new(), harness_id: Some(harness_id.into()), now: Some(now), ..Default::default() } }
    const NOW: f64 = 1_792_593_200_000.0; // 2026-10-21T15:00:00Z

    fn origin_overview() -> SessionsOverview {
        let mut ov = SessionsOverview { workspaces: vec![ws("webui"), ws("dotfiles"), ws("notes")], sessions: vec![s("d1", "dotfiles", "omp", "2026-10-02T10:00:00Z"), s("w1", "webui", "pi", "2026-10-01T10:00:00Z"), s("d2", "dotfiles", "pi", "2026-09-20T10:00:00Z")], ..Default::default() };
        for (session, title) in ov.sessions.iter_mut().zip(["Fix waybar", "Model picker", "Stylix theme"]) { session.title = title.into(); }
        ov
    }
    fn ids(groups: &[ProjectGroup]) -> Vec<(String, Vec<String>)> { groups.iter().map(|g| (g.workspace.name.clone(), g.sessions.iter().map(|s| s.id.clone()).collect())).collect() }

    #[test]
    fn groups_by_harness_and_activity_and_keeps_empty_current_project_last() {
        let ov = origin_overview();
        assert_eq!(ids(&group_by_project(&ov, &opts("pi", NOW))), [("webui".into(), vec!["w1".into()]), ("dotfiles".into(), vec!["d2".into()])]);
        assert_eq!(ids(&group_by_project(&ov, &GroupOptions { current_id: Some("notes".into()), ..opts("omp", NOW) })), [("dotfiles".into(), vec!["d1".into()]), ("notes".into(), vec![])]);
        assert!(group_by_project(&ov, &GroupOptions { query: "WAYBAR".into(), ..opts("pi", NOW) }).is_empty());
    }

    #[test]
    fn pins_archived_and_search_have_their_own_places() {
        let mut ov = origin_overview();
        ov.sessions.insert(0, ProjectSession { pinned: Some(true), ..s("p1", "dotfiles", "pi", "2026-10-03T10:00:00Z") });
        ov.sessions.insert(1, ProjectSession { archived: Some(true), title: "Old idea".into(), ..s("a1", "webui", "pi", "2026-10-02T10:00:00Z") });
        assert_eq!(pinned_sessions(&ov, &opts("pi", NOW))[0].id, "p1");
        assert_eq!(archived_count(&ov, Some("pi")), 1);
        assert_eq!(archived_count(&ov, Some("omp")), 0);
        assert!(group_by_project(&ov, &opts("pi", NOW)).iter().flat_map(|g| &g.sessions).all(|s| s.id != "a1"));
        let search = GroupOptions { query: "o".into(), ..opts("pi", NOW) };
        assert!(group_by_project(&ov, &search).iter().flat_map(|g| &g.sessions).any(|s| s.id == "a1"));
        assert!(pinned_sessions(&ov, &search).is_empty());
    }

    #[test]
    fn repository_clusters_put_current_trunk_then_worktrees_together() {
        let workspaces = vec![ws("webui-main"), ws("webui-feat"), ws("webui-fix"), ws("notes")];
        let mut ov = SessionsOverview { workspaces, sessions: vec![s("n1", "notes", "pi", "2026-10-05T10:00:00Z"), s("f1", "webui-feat", "pi", "2026-10-04T10:00:00Z"), s("m1", "webui-main", "pi", "2026-10-01T10:00:00Z"), s("x1", "webui-fix", "pi", "2026-10-03T10:00:00Z")], ..Default::default() };
        for (id, branch, primary) in [("webui-main", "main", true), ("webui-feat", "feat", false), ("webui-fix", "fix", false)] {
            ov.checkouts.insert(id.into(), Checkout { repo: "r1".into(), branch: Some(branch.into()), primary });
        }
        let grouped = group_by_project(&ov, &GroupOptions { current_id: Some("webui-fix".into()), ..opts("pi", NOW) });
        assert_eq!(grouped.iter().map(|g| g.workspace.name.as_str()).collect::<Vec<_>>(), ["notes", "webui-fix", "webui-main", "webui-feat"]);
        assert_eq!(grouped.iter().map(|g| g.shares_repo).collect::<Vec<_>>(), [false, true, true, true]);
    }

    #[test]
    fn dates_follow_the_calendar_and_configurable_week_start() {
        let at = |day: u32, month: u32, year: i64| days_from_civil(year, month, day.into()) as f64 * DAY_MS + 12.0 * 3_600_000.0;
        for (date, label) in [(at(21, 10, 2026), "Today"), (at(20, 10, 2026), "Yesterday"), (at(19, 10, 2026), "Earlier this week"), (at(18, 10, 2026), "Last week"), (at(12, 10, 2026), "Last week"), (at(11, 10, 2026), "Earlier this month"), (at(14, 9, 2026), "September"), (at(3, 8, 2025), "August 2025"), (0.0, "Older")] {
            assert_eq!(date_group(date, NOW, 1, 0.0).label, label);
        }
        assert_eq!(date_group(at(18, 10, 2026), NOW, 0, 0.0).label, "Earlier this week");
        let india = 5.5 * 3_600_000.0;
        assert_eq!(date_group(NOW + 7.0 * 3_600_000.0, NOW, 1, india).label, "Tomorrow".replacen("Tomorrow", "Today", 1));
    }

    #[test]
    fn recent_run_stops_at_nearby_breaks_or_a_cross_group_silence() {
        let min = 60_000.0;
        let times = [0, 5, 10, 15, 20, 25, 145, 205].map(|m| NOW - m as f64 * min);
        assert_eq!(head_cutoff(&times, NOW, 1, 0.0), NOW - 25.0 * min);
        assert_eq!(head_cutoff(&[NOW, NOW - 5.0 * min, NOW - 10.0 * min], NOW, 1, 0.0), f64::NEG_INFINITY);
        let today = days_from_civil(2026, 10, 21) as f64 * DAY_MS + 23.0 * 3_600_000.0;
        assert_eq!(head_cutoff(&[today, today - 10.0 * 60.0 * min, today - 11.0 * 60.0 * min], today, 1, 0.0), f64::INFINITY);
    }

    fn row_sessions() -> Vec<ProjectSession> {
        let iso = |day: u32, month: u32| format!("{:04}-{month:02}-{day:02}T12:00:00Z", if month < 10 { 2026 } else { 2026 });
        vec![s("today", "webui", "pi", "2026-10-21T14:50:00Z"), s("lw1", "webui", "pi", &iso(16, 10)), s("lw2", "webui", "pi", &iso(15, 10)), s("lw3", "webui", "pi", &iso(14, 10)), s("sep", "webui", "pi", &iso(3, 9))]
    }
    fn row_shape(rows: &[ProjectRow]) -> Vec<String> {
        rows.iter().map(|r| match r { ProjectRow::Divider { label, .. } => format!("— {label}"), ProjectRow::Session { s, .. } => s.id.clone() }).collect()
    }

    #[test]
    fn rows_and_hand_order_never_cross_calendar_groups() {
        let sessions = row_sessions();
        let o = opts("pi", NOW);
        assert_eq!(row_shape(&project_rows(&sessions, &o)), ["today", "— Last week", "lw1", "lw2", "lw3", "— September", "sep"]);
        let o = GroupOptions { order: Some(vec!["sep".into(), "lw3".into(), "today".into(), "lw1".into()]), ..o };
        let rows = project_rows(&sessions, &o);
        assert_eq!(row_shape(&rows), ["today", "— Last week", "lw3", "lw2", "lw1", "— September", "sep"]);
        assert_eq!(moved_order(&rows, "lw1", &MoveTo::Delta { delta: -1 }), Some(vec!["today".into(), "lw3".into(), "lw1".into(), "lw2".into(), "sep".into()]));
        assert_eq!(moved_order(&project_rows(&sessions, &opts("pi", NOW)), "lw1", &MoveTo::Delta { delta: -1 }), None);
        assert_eq!(moved_order(&project_rows(&sessions, &opts("pi", NOW)), "lw1", &MoveTo::Target { target: "sep".into(), place: MovePlace::Before }), None);
    }

    #[test]
    fn focus_counts_other_projects_and_filters_their_harnesses() {
        let ov = SessionsOverview { workspaces: vec![ws("dotfiles"), ws("webui"), ws("notes")], sessions: vec![s("today", "dotfiles", "pi", "2026-10-21T14:50:00Z"), s("lw", "dotfiles", "pi", "2026-10-15T12:00:00Z"), s("other", "webui", "pi", "2026-10-20T12:00:00Z"), s("omp", "dotfiles", "omp", "2026-10-20T12:00:00Z")], ..Default::default() };
        let focus = focus_project(&ov, "dotfiles", &opts("pi", NOW)).unwrap();
        assert_eq!(focus.all_count, 3);
        assert_eq!(focus.sections.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["", "Last week"]);
        assert_eq!(focus.rest[0].workspace.name, "webui");
        assert!(focus_project(&ov, "ghost", &opts("pi", NOW)).is_none());
        assert_eq!(session_scope(&ov, &GroupOptions { current_id: Some("dotfiles".into()), ..opts("pi", NOW) }).iter().map(|s| s.count).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn placement_urgency_and_snoozes_match_the_sidebar_contract() {
        let o = opts("pi", 1_000_000.0);
        let variants = [
            (ProjectSession { asking: Some(true), ..s("a", "w", "pi", "2026-10-08T10:00:00Z") }, Place::Needs),
            (ProjectSession { status: Some(ChatStatus::Running), ..s("b", "w", "pi", "2026-10-08T10:00:00Z") }, Place::Working),
            (ProjectSession { status: Some(ChatStatus::Starting), ..s("c", "w", "pi", "2026-10-08T10:00:00Z") }, Place::Project),
            (ProjectSession { snoozed_until: Some(1_000_001), ..s("d", "w", "pi", "2026-10-08T10:00:00Z") }, Place::Snoozed),
            (ProjectSession { settled: Some(true), ..s("e", "w", "pi", "2026-10-08T10:00:00Z") }, Place::Settled),
            (ProjectSession { archived: Some(true), ..s("f", "w", "pi", "2026-10-08T10:00:00Z") }, Place::Archived),
        ];
        for (session, expected) in variants { assert_eq!(place_of(&session, &o), expected); }
        let active = ProjectSession { asking: Some(true), ..s("a", "w", "pi", "2026-10-08T10:00:00Z") };
        assert_eq!(place_of_with(&active, &o, |_| true), Place::Project);
        for status in [ChatStatus::Running, ChatStatus::Stopping, ChatStatus::Compacting] { assert!(is_working(Some(&status))); }
        assert!(!is_working(Some(&ChatStatus::Starting)));
        assert!(is_busy(Some(&ChatStatus::Starting)));
        assert!(!is_working(Some(&ChatStatus::Idle)));
        assert!(!is_working(None));
    }

    #[test]
    fn snoozes_and_timestamps_work_in_the_supplied_zone() {
        let friday = days_from_civil(2026, 10, 9) as f64 * DAY_MS + 15.5 * 3_600_000.0;
        assert_eq!(snooze_input_default(friday, 0.0), "2026-10-10T09:00");
        assert_eq!(snooze_input_at("2026-10-10T09:00", friday, 0.0), Some(snooze_input_default(friday, 0.0).as_str()).map(|_| at_nine(friday, 1, 0.0)));
        assert_eq!(snooze_input_at("2026-10-09T15:29", friday, 0.0), None);
        assert_eq!(snooze_input_at("tomorrow", friday, 0.0), None);
        assert_eq!(snooze_input_at("2026-02-30T09:00", friday, 0.0), None);
        let civil = civil_at(friday, 0.0);
        assert_eq!((civil.year, civil.month, civil.day, civil.week_day), (2026, 10, 9, 5));
        let choices = snooze_options(friday, 0.0);
        assert_eq!(choices[0].until as f64, friday + 3_600_000.0);
        assert_eq!(local_datetime_input(choices[1].until as f64, 0.0), "2026-10-10T09:00");
        assert_eq!(local_datetime_input(choices[2].until as f64, 0.0), "2026-10-12T09:00");
        let monday = days_from_civil(2026, 10, 12) as f64 * DAY_MS + 15.5 * 3_600_000.0;
        assert_eq!(local_datetime_input(snooze_options(monday, 0.0)[2].until as f64, 0.0), "2026-10-19T09:00");
        for (weekday, today, next) in [(5, 9, 12), (6, 10, 12), (0, 11, 12), (1, 12, 19), (2, 13, 19), (3, 14, 19), (4, 15, 19)] {
            let now = days_from_civil(2026, 10, today) as f64 * DAY_MS + 15.5 * 3_600_000.0;
            let until = snooze_options(now, 0.0)[2].until;
            assert_eq!(local_datetime_input(until as f64, 0.0), format!("2026-10-{next:02}T09:00"), "weekday {weekday}");
        }
        let utc = parse_utc_date("2026-10-21T15:00:00Z").unwrap();
        assert_eq!(parse_utc_date("2026-10-21T15:00:00.500Z"), Some(utc + 500.0));
        assert_eq!(parse_utc_date("2026-10-21T18:00:00+03:00"), Some(utc));
        assert_eq!(parse_utc_date("not a time"), None);
    }

    #[test]
    fn hover_text_loses_fences_and_markers_but_keeps_list_words() {
        assert_eq!(plain_preview("## Done\n\n- line 1 with **markdown**\n- see [docs](https://x)\n```ts\ncode\n```\nend"), "Done\n\n• line 1 with markdown\n• see docs\n\nend");
        assert_eq!(serde_json::from_value::<ProjectSession>(json!({"id":"x","harnessId":"pi","title":"x","updatedAt":null,"workspaceId":"w","agentStatus":{"state":"done","comment":"","at":1},"bot":"b"})).unwrap().bot.as_deref(), Some("b"));
    }
}
