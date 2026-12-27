//! atui's grouped sidebar over the shared navigation model, plus this client's row presentation.
//! The selected key is an occurrence, not a session id: repeated pinned/running rows stay distinct.
use awui_client::{ChatStatus, ComputerInfo, SessionSummary, SessionUsage, SessionsOverview};
use awui_view::session_groups::{AgentStatusLine, ChatLineage, GroupOptions, HerdrStatus, ProjectSession, SessionsOverview as ViewOverview};
use awui_view::sidebar_nav::SidebarRow;
use std::collections::HashSet;


pub fn options(app: &crate::app::App) -> GroupOptions {
    let active = app.session.as_ref().and_then(|session| session.value.get("sessionId").and_then(serde_json::Value::as_str)).map(str::to_string);
    let harness = app.boot.as_ref().and_then(|boot| boot.start_harness.clone()).or_else(|| app.overview.sessions.first().map(|session| session.harness_id.clone()));
    GroupOptions { current_id: app.workspace_id.clone(), query: String::new(), harness_id: harness, now: Some(crate::app::now_ms() as f64), active_ids: active.map(|id| vec![id]), ..Default::default() }
}
pub fn project_open(folded: &HashSet<String>, workspace_id: &str, current: bool) -> bool { awui_view::sidebar_nav::project_open(folded, workspace_id, current) }

pub fn rows(overview: &SessionsOverview, opts: &GroupOptions, folded: &HashSet<String>) -> Vec<SidebarRow> {
    let sessions = overview.sessions.iter().map(project_session).collect::<Vec<_>>();
    let checkouts = overview.checkouts.iter().filter_map(|(id, value)| serde_json::from_value(value.clone()).ok().map(|checkout| (id.clone(), checkout))).collect();
    let view = ViewOverview { workspaces: overview.workspaces.clone(), sessions, errors: overview.errors.clone(), checkouts, ..Default::default() };
    capped(awui_view::sidebar_nav::sidebar_rows(&view, opts, folded), opts.active_ids.as_deref().unwrap_or(&[]))
}

/// Projects by their newest session, each group cut to what a glance reads; the history has every one.
/// The chat on screen is never the row that is cut.
fn capped(rows: Vec<SidebarRow>, open: &[String]) -> Vec<SidebarRow> {
    let mut groups: Vec<Vec<SidebarRow>> = Vec::new();
    for row in rows {
        if row.session().is_none() || groups.is_empty() { groups.push(Vec::new()); }
        if let Some(group) = groups.last_mut() { group.push(row); }
    }
    // A stable sort by key keeps the attention sections first and in their own order.
    groups.sort_by_cached_key(|group| match &group[0] {
        SidebarRow::Project { newest, .. } => (1, std::cmp::Reverse(newest.as_ref().and_then(|session| session.updated_at.as_deref()).map(parse_iso).unwrap_or(0))),
        _ => (0, std::cmp::Reverse(0)),
    });
    groups.into_iter().flat_map(|group| {
        let most = if matches!(group[0], SidebarRow::Project { .. }) { 5 } else { 3 };
        let mut shown = 0;
        group.into_iter().filter(move |row| match row.session() {
            Some(session) => { shown += 1; shown <= most || open.contains(&session.id) }
            None => true,
        }).collect::<Vec<_>>()
    }).collect()
}

fn fallback_project_session(session: &SessionSummary) -> ProjectSession {
    ProjectSession {
        id: session.id.clone(), harness_id: session.harness_id.clone(), title: session.title.clone(), workspace_id: session.workspace_id.clone().unwrap_or_default(), ..Default::default()
    }
}

pub fn project_session(session: &SessionSummary) -> ProjectSession {
    let mut projected = ProjectSession {
        id: session.id.clone(),
        harness_id: session.harness_id.clone(),
        title: session.title.clone(),
        updated_at: session.updated_at.clone(),
        message_count: session.message_count,
        usage: session.usage.clone(),
        delegated_count: session.delegated_count,
        live_chat_id: session.live_chat_id.clone(),
        status: session.status.clone(),
        pinned: session.pinned,
        archived: session.archived,
        settled: session.settled,
        snoozed_until: session.snoozed_until,
        unread: session.unread,
        inbox: session.inbox,
        parked: session.parked,
        asking: session.asking,
        origin: session.origin.clone(),
        model: session.model.clone(),
        computer: session.computer.clone(),
        ..Default::default()
    };
    // The previous projection serialized the summary to JSON and deserialized the view row, so a
    // flattened extra field with a known name overrides it. Keep that precedence without the roundtrip.
    let mut workspace_id = session.workspace_id.clone();
    let mut agent_status = session.agent_status.clone();
    macro_rules! field {
        ($name:ident, $ty:ty, $value:expr) => {
            match serde_json::from_value::<$ty>($value.clone()) {
                Ok(parsed) => projected.$name = parsed,
                Err(_) => return fallback_project_session(session),
            }
        };
    }
    for (key, value) in &session.extra {
        match key.as_str() {
            "id" => field!(id, String, value),
            "harnessId" => field!(harness_id, String, value),
            "title" => field!(title, String, value),
            "updatedAt" => field!(updated_at, Option<String>, value),
            "workspaceId" => match serde_json::from_value::<String>(value.clone()) {
                Ok(parsed) => workspace_id = Some(parsed),
                Err(_) => return fallback_project_session(session),
            },
            "messageCount" => field!(message_count, Option<u64>, value),
            "usage" => field!(usage, Option<SessionUsage>, value),
            "delegatedCount" => field!(delegated_count, Option<u64>, value),
            "liveChatId" => field!(live_chat_id, Option<String>, value),
            "status" => field!(status, Option<ChatStatus>, value),
            "pinned" => field!(pinned, Option<bool>, value),
            "archived" => field!(archived, Option<bool>, value),
            "settled" => field!(settled, Option<bool>, value),
            "snoozedUntil" => field!(snoozed_until, Option<i64>, value),
            "unread" => field!(unread, Option<bool>, value),
            "inbox" => field!(inbox, Option<bool>, value),
            "parked" => field!(parked, Option<bool>, value),
            "asking" => field!(asking, Option<bool>, value),
            "origin" => field!(origin, Option<String>, value),
            "bot" => field!(bot, Option<String>, value),
            "lineage" => field!(lineage, Option<ChatLineage>, value),
            "agentStatus" => agent_status = Some(value.clone()),
            "herdr" => field!(herdr, Option<HerdrStatus>, value),
            "handover" => field!(handover, Option<bool>, value),
            "handoverCommand" => field!(handover_command, Option<String>, value),
            "model" => field!(model, Option<String>, value),
            "computer" => field!(computer, Option<ComputerInfo>, value),
            _ => { projected.extra.insert(key.clone(), value.clone()); }
        }
    }
    let Some(workspace_id) = workspace_id else { return fallback_project_session(session) };
    projected.workspace_id = workspace_id;
    projected.agent_status = match agent_status {
        Some(value) => match serde_json::from_value::<Option<AgentStatusLine>>(value) {
            Ok(parsed) => parsed,
            Err(_) => return fallback_project_session(session),
        },
        None => None,
    };
    projected
}

pub fn selected(rows: &[SidebarRow], key: Option<&str>) -> usize { awui_view::sidebar_nav::sidebar_selected_index(rows, key) }
pub fn tab_row(rows: &[SidebarRow], index: usize) -> Option<&SidebarRow> { awui_view::sidebar_nav::sidebar_tab_row(rows, index) }
pub fn fold(rows: &[SidebarRow], index: usize, folded: &HashSet<String>, current_id: Option<&str>) -> HashSet<String> {
    let Some(row) = rows.get(index) else { return folded.clone() };
    awui_view::sidebar_nav::sidebar_folded(folded, row, current_id)
}



pub fn project_of(session: &ProjectSession, overview: &SessionsOverview) -> String {
    overview.workspaces.iter().find(|workspace| workspace.id == session.workspace_id).map(|workspace| workspace.name.clone()).unwrap_or_default()
}

pub fn age(at: Option<&str>, now: i64) -> String {
    match at { Some(at) => age_at(parse_iso(at), now), None => age_label(0) }
}

/// An age label from an already parsed timestamp, so a draw never reparses the same ISO text.
pub fn age_at(at: i64, now: i64) -> String {
    age_label(now.saturating_sub(at) / 1000)
}

fn age_label(delta: i64) -> String {
    match delta.max(0) { 0..=59 => "now".into(), 60..=3599 => format!("{}m", delta / 60), 3600..=86_399 => format!("{}h", delta / 3600), _ => format!("{}d", delta / 86_400) }
}

/// ISO UTC timestamps; a malformed timestamp gets no misleading current age.
pub fn parse_iso(date: &str) -> i64 {
    let part = |at: std::ops::Range<usize>| date.get(at).and_then(|part| part.parse::<i64>().ok());
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (part(0..4), part(5..7), part(8..10), part(11..13), part(14..16), part(17..19)) else { return 0 };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) { return 0; }
    let (year, month) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * month + 2) / 5 + day - 1;
    let days = era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 - year_of_era / 400 + day_of_year - 719_468;
    (days * 86_400 + hour * 3600 + minute * 60 + second) * 1000
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_project_is_a_new_chat_target_and_a_child_does_not_leak_into_the_next_section() {
        let overview: SessionsOverview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"a","path":"/a","name":"A"},{"id":"b","path":"/b","name":"B"}],
            "sessions":[]
        })).unwrap();
        let overview = SessionsOverview { sessions: vec![serde_json::from_value(serde_json::json!({"id":"one","harnessId":"fake","title":"One","workspaceId":"a"})).unwrap()], ..overview };
        let rows = {
            let options = GroupOptions { current_id: Some("a".into()), harness_id: Some("fake".into()), ..Default::default() };
            rows(&overview, &options, &HashSet::new())
        };
        assert!(matches!(rows.first(), Some(SidebarRow::Project { .. })));
        assert!(tab_row(&rows, 1).is_some());
        let shut = fold(&rows, 0, &HashSet::new(), Some("a"));
        let closed = super::rows(&overview, &GroupOptions { current_id: Some("a".into()), harness_id: Some("fake".into()), ..Default::default() }, &shut);
        assert!(closed.iter().all(|_| tab_row(&closed, 0).is_none()));
        assert!(fold(&rows, 0, &shut, Some("a")).contains("open:project:a"));
    }

    fn legacy_project_session(session: &SessionSummary) -> ProjectSession {
        let raw = serde_json::to_value(session).unwrap_or_default();
        serde_json::from_value(raw).unwrap_or_else(|_| ProjectSession {
            id: session.id.clone(), harness_id: session.harness_id.clone(), title: session.title.clone(), workspace_id: session.workspace_id.clone().unwrap_or_default(), ..Default::default()
        })
    }

    #[test]
    fn project_session_maps_every_field_like_the_json_projection() {
        let overview: SessionsOverview = serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"w","path":"/w","name":"W"}],
            "sessions":[{
                "id":"s1","harnessId":"omp","title":"Full","updatedAt":"2026-12-05T00:00:00Z",
                "messageCount":7,
                "usage":{"turns":1.0,"steps":2.0,"input":100.0,"cachedInput":10.0,"cacheWrite":5.0,"output":20.0,"cost":0.5,"llmMs":1000.0,"ttftMs":100.0,"tokensPerSecond":50.0,"promptCacheTtlMs":2000.0,"promptCacheExpiresAt":1234.0,"note":"kept"},
                "liveChatId":"chat-1","status":"running","pinned":true,"archived":false,"settled":false,
                "snoozedUntil":123456,"unread":true,"inbox":true,"parked":false,"asking":true,
                "origin":"agent","workspaceId":"w","model":"omp/model","delegatedCount":3,
                "agentStatus":{"state":"blocked","comment":"waiting on CI","at":99},
                "computer":{"id":"c1","name":"lab","state":"online"},
                "bot":"bot-1",
                "lineage":{"kind":"delegated","taskId":"task-1","parentChatId":"chat-0","parentTitle":"Parent","depth":2,"taskTitle":"Task","role":"worker","host":"lab"},
                "herdr":{"paneId":"w1:p1","status":"idle"},
                "handover":true,"handoverCommand":"pi --resume x",
                "custom":{"kept":[1,2,3]}
            }]
        })).unwrap();
        let session = &overview.sessions[0];
        let projected = project_session(session);
        assert_eq!(projected, legacy_project_session(session));
        assert_eq!(projected.usage.as_ref().unwrap().extra.get("note"), Some(&serde_json::json!("kept")));
        assert_eq!(projected.lineage.as_ref().unwrap().parent_chat_id, "chat-0");
        assert_eq!(projected.herdr.as_ref().unwrap().status, "idle");
        assert_eq!(projected.bot.as_deref(), Some("bot-1"));
        assert_eq!(projected.handover_command.as_deref(), Some("pi --resume x"));
        assert_eq!(projected.agent_status.as_ref().unwrap().comment, "waiting on CI");
        assert_eq!(projected.extra.get("custom"), Some(&serde_json::json!({"kept":[1,2,3]})));
        assert!(!projected.extra.contains_key("lineage"));
    }

    #[test]
    fn project_session_keeps_json_fallbacks_for_missing_and_malformed_fields() {
        fn from_json(value: serde_json::Value) -> SessionSummary { serde_json::from_value(value).unwrap() }

        // Missing workspace is a typed failure in the old projection, so it fell back to the four
        // identifying fields and defaults.
        let missing = from_json(serde_json::json!({"id":"m","harnessId":"fake","title":"Missing","updatedAt":"2026-12-05T00:00:00Z","status":"running","asking":true}));
        let projected = project_session(&missing);
        assert_eq!(projected, legacy_project_session(&missing));
        assert_eq!(projected.workspace_id, "");
        assert_eq!(projected.updated_at, None);
        assert_eq!(projected.status, None);
        assert_eq!(projected.asking, None);

        // Optional nulls and missing optionals stay absent or defaulted.
        let sparse = from_json(serde_json::json!({"id":"s","harnessId":"fake","title":"Sparse","workspaceId":"w","updatedAt":null,"agentStatus":null,"pinned":null}));
        assert_eq!(project_session(&sparse), legacy_project_session(&sparse));
        assert_eq!(project_session(&sparse).updated_at, None);
        assert_eq!(project_session(&sparse).pinned, None);

        // A malformed agent status fails the typed projection and uses the same fallback.
        let bad_status = from_json(serde_json::json!({"id":"bad","harnessId":"fake","title":"Bad","workspaceId":"w","updatedAt":"2026-12-05T00:00:00Z","agentStatus":{"state":"not-a-state","comment":"","at":1}}));
        assert_eq!(project_session(&bad_status), legacy_project_session(&bad_status));
        assert_eq!(project_session(&bad_status).workspace_id, "w");
        assert_eq!(project_session(&bad_status).updated_at, None);

        // A malformed flattened view field also falls back.
        let bad_lineage = from_json(serde_json::json!({"id":"bad-lineage","harnessId":"fake","title":"Bad lineage","workspaceId":"w","updatedAt":"2026-12-05T00:00:00Z","lineage":{"depth":"deep"}}));
        assert_eq!(project_session(&bad_lineage), legacy_project_session(&bad_lineage));
        assert_eq!(project_session(&bad_lineage).workspace_id, "w");
        assert_eq!(project_session(&bad_lineage).updated_at, None);

        // Extra fields win over known fields in the old JSON map, including a missing workspace.
        let mut overridden = from_json(serde_json::json!({"id":"o","harnessId":"fake","title":"Original","workspaceId":"w","updatedAt":"2026-12-05T00:00:00Z"}));
        overridden.workspace_id = None;
        overridden.extra.insert("workspaceId".into(), serde_json::json!("from-extra"));
        overridden.extra.insert("title".into(), serde_json::json!("Overridden"));
        overridden.extra.insert("handover".into(), serde_json::json!(null));
        let projected = project_session(&overridden);
        assert_eq!(projected, legacy_project_session(&overridden));
        assert_eq!(projected.workspace_id, "from-extra");
        assert_eq!(projected.title, "Overridden");
        assert_eq!(projected.handover, None);

        // An extra field with the wrong type fails the whole projection like the JSON form.
        let mut bad_extra = from_json(serde_json::json!({"id":"e","harnessId":"fake","title":"Extra","workspaceId":"w","updatedAt":"2026-12-05T00:00:00Z"}));
        bad_extra.extra.insert("herdr".into(), serde_json::json!({"paneId": 1, "status": "idle"}));
        assert_eq!(project_session(&bad_extra), legacy_project_session(&bad_extra));
        assert_eq!(project_session(&bad_extra).workspace_id, "w");
        assert_eq!(project_session(&bad_extra).updated_at, None);
    }
    #[test]
    fn age_at_matches_age_for_parsed_timestamps() {
        let at = parse_iso("2026-12-05T00:00:00Z");
        for offset in [0, 59_999, 60_000, 3_599_999, 3_600_000, 86_399_999, 86_400_000] {
            let now = at + offset;
            assert_eq!(age_at(at, now), age(Some("2026-12-05T00:00:00Z"), now));
        }
        assert_eq!(age(None, at), "now");
        assert_eq!(age_at(parse_iso("bad"), at), age(Some("bad"), at));
    }
}
