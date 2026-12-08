//! Quick filters and provenance-driven hide rules for sidebar sessions, ported from
//! `src/web/sidebar-filter.ts`. Every row is judged by its own listing, checkout, and input clock;
//! native callers inject the open chat's state instead of browser callbacks or browser storage.

use crate::session_groups::{BotProfile, Checkout, GroupOptions, ProjectSession, SessionsOverview, is_trunk_branch, is_working, place_of, recency};
use awui_client::ChatStatus;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The quick filter chips in left-to-right order.
pub const QUICK_FILTERS: &[QuickFilter] = &[QuickFilter::Running, QuickFilter::Needs, QuickFilter::Today];
/// The controls of the hide menu in top-to-bottom order.
pub const HIDE_GROUPS: &[HideGroup] = &[HideGroup::Sleeping, HideGroup::DefaultBranch, HideGroup::Automation, HideGroup::Agent, HideGroup::Bot];
/// Quiet for a whole day before a row is called sleeping.
pub const SLEEPING_AFTER_MS: i64 = 24 * 60 * 60_000;

/// A single quick filter name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickFilter { Running, Needs, Today }

/// The caption of a filter chip.
pub fn quick_label(filter: QuickFilter) -> &'static str {
    match filter { QuickFilter::Running => "Running", QuickFilter::Needs => "Needs you", QuickFilter::Today => "Today" }
}

/// Read one quick filter from an untyped stored JSON value.
pub fn as_quick_filter(value: &serde_json::Value) -> Option<QuickFilter> {
    match value.as_str() {
        Some("running") => Some(QuickFilter::Running),
        Some("needs") => Some(QuickFilter::Needs),
        Some("today") => Some(QuickFilter::Today),
        _ => None,
    }
}

/// One kind of session the hide menu takes out of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HideGroup { Sleeping, #[serde(rename = "defaultBranch")] DefaultBranch, Automation, Agent, Bot }

/// The caption for one hide toggle.
pub fn hide_label(group: HideGroup) -> &'static str {
    match group { HideGroup::Sleeping => "Sleeping", HideGroup::DefaultBranch => "On the default branch", HideGroup::Automation => "From a routine", HideGroup::Agent => "From an agent", HideGroup::Bot => "From a bot" }
}

/// What a hide toggle filters and its hover explanation.
pub fn hide_hint(group: HideGroup) -> &'static str {
    match group {
        HideGroup::Sleeping => "No run, no question, and nothing said for a day",
        HideGroup::DefaultBranch => "Chats in a project's own checkout on main/master, not in a worktree",
        HideGroup::Automation => "Sessions a scheduled routine opened",
        HideGroup::Agent => "Sessions another agent delegated",
        HideGroup::Bot => "Sessions that belong to a bot",
    }
}

/// Validate stored toggles, dropping unknown values and returning canonical menu order.
pub fn as_hide_groups(value: &serde_json::Value) -> Vec<HideGroup> {
    let Some(values) = value.as_array() else { return vec![] };
    HIDE_GROUPS.iter().copied().filter(|group| serde_json::to_value(group).is_ok_and(|name| values.contains(&name))).collect()
}

/// Whether a session passes one quick filter. A caller's live working state beats the listing.
pub fn matches_quick_with(session: &ProjectSession, filter: QuickFilter, now: f64, utc_offset_ms: f64, working: impl Fn(&ProjectSession) -> bool) -> bool {
    match filter {
        QuickFilter::Running => working(session) && session.asking != Some(true),
        QuickFilter::Needs => session.asking == Some(true) && session.live_chat_id.is_some(),
        QuickFilter::Today => recency(session) >= crate::session_groups::day_start(now, utc_offset_ms),
    }
}

/// Match against the status the listing carries.
pub fn matches_quick(session: &ProjectSession, filter: QuickFilter, now: f64, utc_offset_ms: f64) -> bool { matches_quick_with(session, filter, now, utc_offset_ms, |s| is_working(s.status.as_ref())) }

/// Match using an active session's explicit working state and an ordinary session's own status.
pub fn matches_quick_live(session: &ProjectSession, filter: QuickFilter, now: f64, utc_offset_ms: f64, active_id: Option<&str>, active_working: bool) -> bool {
    matches_quick_with(session, filter, now, utc_offset_ms, |s| if Some(s.id.as_str()) == active_id { active_working } else { is_working(s.status.as_ref()) })
}

/// Each quick filter's count in stable chip order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickCounts { pub running: usize, pub needs: usize, pub today: usize }

impl QuickCounts {
    /// Add a passing filter to its counter.
    pub fn increment(&mut self, filter: QuickFilter) {
        match filter { QuickFilter::Running => self.running += 1, QuickFilter::Needs => self.needs += 1, QuickFilter::Today => self.today += 1 }
    }
}

/// Count default-listed sessions for the selected harness. Search and hide toggles cannot move a chip's count.
pub fn quick_counts_with(overview: &SessionsOverview, opts: &GroupOptions, working: impl Fn(&ProjectSession) -> bool) -> QuickCounts {
    let now = opts.now.unwrap_or(0.0);
    let offset = opts.utc_offset_ms.unwrap_or(0.0);
    let mut counts = QuickCounts::default();
    for session in &overview.sessions {
        if opts.harness_id.as_deref() != Some("all") && Some(session.harness_id.as_str()) != opts.harness_id.as_deref() { continue; }
        if matches!(place_of(session, opts), crate::session_groups::Place::Archived | crate::session_groups::Place::Settled | crate::session_groups::Place::Snoozed) { continue; }
        for filter in QUICK_FILTERS {
            if matches_quick_with(session, *filter, now, offset, &working) { counts.increment(*filter); }
        }
    }
    counts
}

/// Count using the listing's statuses.
pub fn quick_counts(overview: &SessionsOverview, opts: &GroupOptions) -> QuickCounts { quick_counts_with(overview, opts, |s| is_working(s.status.as_ref())) }

/// Count with the open chat's live working state.
pub fn quick_counts_live(overview: &SessionsOverview, opts: &GroupOptions, active_id: Option<&str>, active_working: bool) -> QuickCounts { quick_counts_with(overview, opts, |s| if Some(s.id.as_str()) == active_id { active_working } else { is_working(s.status.as_ref()) }) }

/// Chips to draw: zero Running and Needs you hide, Today always remains, and the active chip cannot disappear.
pub fn chips_shown(counts: QuickCounts, active: Option<QuickFilter>) -> Vec<QuickFilter> {
    QUICK_FILTERS.iter().copied().filter(|filter| {
        let count = match filter { QuickFilter::Running => counts.running, QuickFilter::Needs => counts.needs, QuickFilter::Today => counts.today };
        *filter == QuickFilter::Today || Some(*filter) == active || count > 0
    }).collect()
}

/// Filter only the sessions; preserve the overview's other metadata.
pub fn apply_quick_with(overview: &SessionsOverview, filter: Option<QuickFilter>, now: f64, utc_offset_ms: f64, working: impl Fn(&ProjectSession) -> bool) -> SessionsOverview {
    let Some(filter) = filter else { return overview.clone() };
    SessionsOverview { sessions: overview.sessions.iter().filter(|s| matches_quick_with(s, filter, now, utc_offset_ms, &working)).cloned().collect(), ..overview.clone() }
}

/// Filter against the statuses in the overview.
pub fn apply_quick(overview: &SessionsOverview, filter: Option<QuickFilter>, now: f64, utc_offset_ms: f64) -> SessionsOverview { apply_quick_with(overview, filter, now, utc_offset_ms, |s| is_working(s.status.as_ref())) }

/// Filter with the open session's known live working state.
pub fn apply_quick_live(overview: &SessionsOverview, filter: Option<QuickFilter>, now: f64, utc_offset_ms: f64, active_id: Option<&str>, active_working: bool) -> SessionsOverview { apply_quick_with(overview, filter, now, utc_offset_ms, |s| if Some(s.id.as_str()) == active_id { active_working } else { is_working(s.status.as_ref()) }) }

/// The first case-insensitive title/query match in UTF-16 code units, for the web's highlight span.
pub fn match_span(title: &str, query: &str) -> Option<[usize; 2]> {
    let needle = query.trim().to_lowercase();
    if needle.chars().count() < 2 { return None; }
    let start = title.to_lowercase().find(&needle)?;
    Some([utf16_len(&title[..start]), utf16_len(&title[..start]) + utf16_len(&needle)])
}

/// JavaScript string indices are UTF-16 code units, not byte offsets. Query matches here preserve
/// Unicode scalar case mappings, for example uppercase dotted-i's two-codepoint lowercase form.
fn utf16_len(text: &str) -> usize { text.encode_utf16().count() }

/// What Escape clears first: a nonempty query, then an active quick filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearTarget { Query, Filter }

/// Choose which one of the sidebar's two search inputs Escape clears.
pub fn escape_clears(query: &str, filter: Option<QuickFilter>) -> Option<ClearTarget> {
    if !query.is_empty() { Some(ClearTarget::Query) } else { filter.map(|_| ClearTarget::Filter) }
}

/// No live chat, no question, and no activity for a day. An undated session never sleeps.
pub fn is_sleeping(session: &ProjectSession, now: f64) -> bool { session.live_chat_id.is_none() && session.asking != Some(true) && recency(session) > 0.0 && now - recency(session) >= SLEEPING_AFTER_MS as f64 }

/// A primary checkout on a trunk branch, not a worktree or a feature branch.
pub fn is_on_default_branch(session: &ProjectSession, checkouts: &BTreeMap<String, Checkout>) -> bool { checkouts.get(&session.workspace_id).is_some_and(|c| c.primary && is_trunk_branch(c.branch.as_deref())) }

/// The clock, checkouts, and optional bot profiles that hide and hover rules read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HideContext {
    pub now: f64,
    pub checkouts: BTreeMap<String, Checkout>,
    pub keep_ids: Vec<String>,
    pub bots: Option<Vec<BotProfile>>,
    pub active_session_id: Option<String>,
    pub active_status: Option<ChatStatus>,
}

impl Default for HideContext {
    fn default() -> Self { Self { now: 0.0, checkouts: BTreeMap::new(), keep_ids: vec![], bots: None, active_session_id: None, active_status: None } }
}

/// A row stays visible when its caller retains it on screen.
pub fn hidden_by_with(session: &ProjectSession, hide: &[HideGroup], ctx: &HideContext, keep: impl Fn(&ProjectSession) -> bool) -> Option<HideGroup> {
    if keep(session) { return None; }
    for group in hide {
        match group {
            HideGroup::Sleeping if is_sleeping(session, ctx.now) => return Some(*group),
            HideGroup::DefaultBranch if is_on_default_branch(session, &ctx.checkouts) => return Some(*group),
            HideGroup::Automation if session.origin.as_deref() == Some("routine") => return Some(*group),
            HideGroup::Agent if session.origin.as_deref() == Some("agent") => return Some(*group),
            // The tag is the durable fact; a missing profile never makes a bot thread ordinary again.
            HideGroup::Bot if session.bot.is_some() => return Some(*group),
            _ => {}
        }
    }
    None
}

/// Hide against `keepIds`, the serializable form of a caller's active-session predicate.
pub fn hidden_by(session: &ProjectSession, hide: &[HideGroup], ctx: &HideContext) -> Option<HideGroup> {
    hidden_by_with(session, hide, ctx, |s| {
        ctx.keep_ids.contains(&s.id)
    })
}

/// Take only the chosen kinds of rows out; retain every other part of the overview.
pub fn apply_hidden_with(overview: &SessionsOverview, hide: &[HideGroup], ctx: &HideContext, keep: impl Fn(&ProjectSession) -> bool) -> SessionsOverview {
    if hide.is_empty() { return overview.clone(); }
    SessionsOverview { sessions: overview.sessions.iter().filter(|s| hidden_by_with(s, hide, ctx, &keep).is_none()).cloned().collect(), ..overview.clone() }
}

/// Apply hide rules against the context's kept rows.
pub fn apply_hidden(overview: &SessionsOverview, hide: &[HideGroup], ctx: &HideContext) -> SessionsOverview { apply_hidden_with(overview, hide, ctx, |s| ctx.keep_ids.contains(&s.id)) }

/// The bot a thread belongs to, or the name left behind by its deleted profile. No names before profiles arrive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggedBot {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub deleted: bool,
}

/// Resolve a session's bot tag to the profile when present, with an explicit deleted-bot fallback.
pub fn bot_of(session: &ProjectSession, bots: Option<&[BotProfile]>) -> Option<TaggedBot> {
    let id = session.bot.as_ref().filter(|id| !id.is_empty())?;
    let bots = bots?;
    match bots.iter().find(|bot| &bot.id == id) {
        Some(bot) => Some(TaggedBot { id: id.clone(), name: bot.name.clone(), accent: bot.accent.clone(), model: bot.model.clone(), deleted: false }),
        None => Some(TaggedBot { id: id.clone(), name: "Deleted bot".into(), accent: None, model: None, deleted: true }),
    }
}

/// A hover card's explanation of a session's origin or long inactivity, with one separator between parts.
pub fn provenance_of(session: &ProjectSession, ctx: &HideContext) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(bot) = bot_of(session, ctx.bots.as_deref()) {
        parts.push(match bot.model { Some(model) => format!("Bot: {} · {model}", bot.name), None => format!("Bot: {}", bot.name) });
    }
    match session.origin.as_deref() {
        Some("routine") => parts.push("Started by a scheduled routine".into()),
        Some("agent") => parts.push("Started by another agent".into()),
        _ => {}
    }
    if is_sleeping(session, ctx.now) {
        parts.push(format!("Sleeping for {}", age_words((ctx.now - recency(session)) as i64)));
    } else if is_on_default_branch(session, &ctx.checkouts) {
        parts.push(format!("On {}", ctx.checkouts.get(&session.workspace_id).and_then(|c| c.branch.as_deref()).unwrap_or("the default branch")));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Say sleeping age in whole days, at least one.
fn age_words(ms: i64) -> String {
    let days = (ms / SLEEPING_AFTER_MS).max(1);
    if days == 1 { "1 day".into() } else { format!("{days} days") }
}

/// The number of rows each hide toggle would remove, counted without filtering or archived rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HideCounts { pub sleeping: usize, pub default_branch: usize, pub automation: usize, pub agent: usize, pub bot: usize }

/// Count each hide rule independently, so a session can count under more than one toggle.
pub fn hide_counts(overview: &SessionsOverview, ctx: &HideContext) -> HideCounts {
    let mut counts = HideCounts::default();
    for session in &overview.sessions {
        if session.archived == Some(true) { continue; }
        for group in HIDE_GROUPS {
            if hidden_by(session, &[*group], ctx).is_none() { continue; }
            match group { HideGroup::Sleeping => counts.sleeping += 1, HideGroup::DefaultBranch => counts.default_branch += 1, HideGroup::Automation => counts.automation += 1, HideGroup::Agent => counts.agent += 1, HideGroup::Bot => counts.bot += 1 }
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_793_104_800_000.0; // 2026-10-27T12:00:00Z
    fn at(hours_ago: f64) -> String { crate::session_groups::tests::iso_utc(NOW - hours_ago * 3_600_000.0) }
    fn s(id: &str, extra: impl FnOnce(&mut ProjectSession)) -> ProjectSession {
        let mut session = ProjectSession { id: id.into(), harness_id: "pi".into(), title: id.into(), updated_at: Some(at(1.0)), workspace_id: "w".into(), ..Default::default() };
        extra(&mut session);
        session
    }
    fn opts() -> GroupOptions { GroupOptions { harness_id: Some("pi".into()), now: Some(NOW), ..Default::default() } }
    fn checkouts() -> BTreeMap<String, Checkout> {
        BTreeMap::from([
            ("main".into(), Checkout { repo: "r".into(), branch: Some("main".into()), primary: true }),
            ("wt".into(), Checkout { repo: "r".into(), branch: Some("awui/fix-1234abcd".into()), primary: false }),
        ])
    }
    fn overview() -> SessionsOverview {
        SessionsOverview {
            workspaces: vec![awui_client::Workspace { id: "w".into(), path: "/w".into(), name: "w".into(), direnv: None }],
            sessions: vec![
                s("run", |s| { s.live_chat_id = Some("c1".into()); s.status = Some(ChatStatus::Running); }),
                s("ask", |s| { s.live_chat_id = Some("c2".into()); s.status = Some(ChatStatus::Running); s.asking = Some(true); s.updated_at = Some(at(30.0)); }),
                s("old", |s| s.updated_at = Some(at(100.0))),
                s("undated", |s| s.updated_at = None),
                s("other", |s| { s.harness_id = "omp".into(); s.live_chat_id = Some("c3".into()); s.status = Some(ChatStatus::Running); }),
                s("done", |s| { s.settled = Some(true); s.updated_at = Some(at(2.0)); }),
                s("gone", |s| { s.archived = Some(true); s.updated_at = Some(at(2.0)); }),
            ], ..Default::default()
        }
    }

    #[test]
    fn running_excludes_asking_and_needs_requires_live() {
        assert!(matches_quick(&s("a", |s| s.status = Some(ChatStatus::Running)), QuickFilter::Running, NOW, 0.0));
        assert!(matches_quick(&s("a", |s| s.status = Some(ChatStatus::Compacting)), QuickFilter::Running, NOW, 0.0));
        assert!(!matches_quick(&s("a", |s| s.status = Some(ChatStatus::Idle)), QuickFilter::Running, NOW, 0.0));
        assert!(matches_quick_with(&s("a", |s| s.status = Some(ChatStatus::Idle)), QuickFilter::Running, NOW, 0.0, |_| true));
        let asking = s("a", |s| { s.asking = Some(true); s.status = Some(ChatStatus::Running); s.live_chat_id = Some("c".into()); });
        assert!(!matches_quick(&asking, QuickFilter::Running, NOW, 0.0));
        assert!(matches_quick(&asking, QuickFilter::Needs, NOW, 0.0));
        assert!(!matches_quick_with(&asking, QuickFilter::Running, NOW, 0.0, |_| true));
        assert!(!matches_quick(&s("a", |s| s.asking = Some(true)), QuickFilter::Needs, NOW, 0.0));
        assert!(!matches_quick(&s("a", |s| s.live_chat_id = Some("c".into())), QuickFilter::Needs, NOW, 0.0));
    }

    #[test]
    fn today_is_since_midnight_in_the_input_zone() {
        assert!(matches_quick(&s("a", |s| s.updated_at = Some(at(11.0))), QuickFilter::Today, NOW, 0.0));
        assert!(!matches_quick(&s("a", |s| s.updated_at = Some(at(13.0))), QuickFilter::Today, NOW, 0.0));
        assert!(!matches_quick(&s("a", |s| s.updated_at = None), QuickFilter::Today, NOW, 0.0));
    }

    #[test]
    fn counts_ignore_search_archived_settled_and_other_harnesses() {
        let ov = overview();
        assert_eq!(quick_counts(&ov, &opts()), QuickCounts { running: 1, needs: 1, today: 1 });
        assert_eq!(quick_counts(&ov, &GroupOptions { query: "nothing like it".into(), ..opts() }), QuickCounts { running: 1, needs: 1, today: 1 });
        assert_eq!(quick_counts_live(&ov, &GroupOptions { active_ids: Some(vec!["run".into()]), ..opts() }, Some("run"), false), QuickCounts { running: 0, needs: 1, today: 1 });
        assert_eq!(chips_shown(QuickCounts::default(), None), vec![QuickFilter::Today]);
        assert_eq!(chips_shown(QuickCounts { running: 2, needs: 0, today: 3 }, None), vec![QuickFilter::Running, QuickFilter::Today]);
        assert_eq!(chips_shown(QuickCounts::default(), Some(QuickFilter::Needs)), vec![QuickFilter::Needs, QuickFilter::Today]);
    }

    #[test]
    fn quick_application_retains_other_metadata() {
        let ov = overview();
        assert_eq!(apply_quick(&ov, Some(QuickFilter::Needs), NOW, 0.0).sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["ask"]);
        assert_eq!(apply_quick(&ov, Some(QuickFilter::Running), NOW, 0.0).sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["run", "other"]);
        assert!(!apply_quick(&ov, Some(QuickFilter::Needs), NOW, 0.0).workspaces.is_empty());
        assert_eq!(apply_quick(&ov, None, NOW, 0.0), ov);
    }

    #[test]
    fn title_spans_use_utf16_positions() {
        assert_eq!(match_span("does nixos herdr flake have herdr desktop", "flake"), Some([17, 22]));
        assert_eq!(match_span("Fix the dark halo", "DARK"), Some([8, 12]));
        assert_eq!(match_span("does nixos flake", "  flake "), Some([11, 16]));
        assert_eq!(match_span("flake and flake", "flake"), Some([0, 5]));
        assert_eq!(match_span("a chat", "zzz"), None);
        assert_eq!(match_span("a chat", "a"), None);
        assert_eq!(match_span("a chat", " "), None);
        assert_eq!(match_span("😀 flake", "flake"), Some([3, 8]));
    }

    #[test]
    fn escape_and_stored_filters_are_lenient() {
        assert_eq!(escape_clears("x", Some(QuickFilter::Today)), Some(ClearTarget::Query));
        assert_eq!(escape_clears("", Some(QuickFilter::Today)), Some(ClearTarget::Filter));
        assert_eq!(escape_clears("", None), None);
        assert_eq!(as_quick_filter(&serde_json::json!("needs")), Some(QuickFilter::Needs));
        assert_eq!(as_quick_filter(&serde_json::json!("everything")), None);
        assert_eq!(as_quick_filter(&serde_json::json!(3)), None);
        assert_eq!(as_hide_groups(&serde_json::json!(["sleeping", "nonsense", "agent"])), vec![HideGroup::Sleeping, HideGroup::Agent]);
        assert_eq!(as_hide_groups(&serde_json::json!("sleeping")), Vec::<HideGroup>::new());
        assert_eq!(as_hide_groups(&serde_json::Value::Null), Vec::<HideGroup>::new());
    }

    #[test]
    fn sleeping_needs_quiet_and_date_not_live_or_asking() {
        let mut old = s("a", |s| s.updated_at = Some("2026-10-26T11:59:59Z".into()));
        assert!(is_sleeping(&old, NOW));
        old.live_chat_id = Some("c".into());
        assert!(!is_sleeping(&old, NOW));
        assert!(!is_sleeping(&s("a", |s| { s.asking = Some(true); s.updated_at = Some(at(30.0)); }), NOW));
        assert!(!is_sleeping(&s("a", |s| s.updated_at = Some(at(2.0))), NOW));
        assert!(!is_sleeping(&s("a", |s| s.updated_at = None), NOW));
    }

    #[test]
    fn only_a_primary_checkout_on_trunk_is_the_default_branch() {
        let checkouts = checkouts();
        assert!(is_on_default_branch(&s("a", |s| s.workspace_id = "main".into()), &checkouts));
        assert!(!is_on_default_branch(&s("a", |s| s.workspace_id = "wt".into()), &checkouts));
        assert!(!is_on_default_branch(&s("a", |s| s.workspace_id = "unknown".into()), &checkouts));
        let release = BTreeMap::from([("main".into(), Checkout { repo: "r".into(), branch: Some("release".into()), primary: true })]);
        assert!(!is_on_default_branch(&s("a", |s| s.workspace_id = "main".into()), &release));
        assert!(!is_on_default_branch(&s("a", |s| s.workspace_id = "main".into()), &BTreeMap::new()));
    }

    #[test]
    fn hide_rules_keep_on_screen_rows_and_count_archived_separately() {
        let mut list = overview();
        list.sessions = vec![
            s("quiet", |s| s.updated_at = Some(at(30.0))),
            s("routine", |s| s.origin = Some("routine".into())),
            s("main", |s| s.workspace_id = "main".into()),
            s("worktree", |s| s.workspace_id = "wt".into()),
        ];
        let ctx = HideContext { now: NOW, checkouts: checkouts(), ..Default::default() };
        assert_eq!(apply_hidden(&list, &[], &ctx), list);
        assert_eq!(apply_hidden(&list, &[HideGroup::Sleeping], &ctx).sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["routine", "main", "worktree"]);
        assert_eq!(apply_hidden(&list, &[HideGroup::Automation, HideGroup::DefaultBranch], &ctx).sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["quiet", "worktree"]);
        assert_eq!(hide_counts(&list, &ctx), HideCounts { sleeping: 1, default_branch: 1, automation: 1, agent: 0, bot: 0 });
        assert_eq!(hidden_by_with(&list.sessions[2], &[HideGroup::DefaultBranch], &ctx, |_| true), None);
        let archived = SessionsOverview { sessions: vec![s("gone", |s| { s.archived = Some(true); s.origin = Some("routine".into()); })], ..list };
        assert_eq!(hide_counts(&archived, &ctx), HideCounts::default());
    }

    #[test]
    fn origins_and_sleeping_are_named_in_provenance() {
        let ctx = HideContext { now: NOW, checkouts: checkouts(), ..Default::default() };
        assert_eq!(provenance_of(&s("a", |_| {}), &ctx), None);
        assert_eq!(provenance_of(&s("a", |s| s.origin = Some("routine".into())), &ctx).as_deref(), Some("Started by a scheduled routine"));
        assert_eq!(provenance_of(&s("a", |s| s.origin = Some("agent".into())), &ctx).as_deref(), Some("Started by another agent"));
        assert_eq!(provenance_of(&s("a", |s| s.updated_at = Some(at(70.0))), &ctx).as_deref(), Some("Sleeping for 2 days"));
        assert_eq!(provenance_of(&s("a", |s| s.workspace_id = "main".into()), &ctx).as_deref(), Some("On main"));
        assert_eq!(provenance_of(&s("a", |s| { s.origin = Some("routine".into()); s.updated_at = Some(at(30.0)); }), &ctx).as_deref(), Some("Started by a scheduled routine · Sleeping for 1 day"));
    }

    #[test]
    fn bots_hide_by_tag_even_when_their_profile_is_gone() {
        let bots = vec![BotProfile { id: "b1".into(), name: "Atlas".into(), model: Some("fake/model-1".into()), accent: Some("blue".into()), ..Default::default() }];
        let ctx = HideContext { now: NOW, checkouts: checkouts(), bots: Some(bots), ..Default::default() };
        let bot = s("a", |s| s.bot = Some("b1".into()));
        assert_eq!(hidden_by(&bot, &[HideGroup::Bot], &ctx), Some(HideGroup::Bot));
        let gone = s("a", |s| s.bot = Some("gone".into()));
        assert_eq!(hidden_by(&gone, &[HideGroup::Bot], &ctx), Some(HideGroup::Bot));
        assert_eq!(hidden_by(&s("a", |_| {}), &[HideGroup::Bot], &ctx), None);
        assert_eq!(provenance_of(&bot, &ctx).as_deref(), Some("Bot: Atlas · fake/model-1"));
        assert_eq!(provenance_of(&gone, &ctx).as_deref(), Some("Bot: Deleted bot"));
        assert_eq!(provenance_of(&bot, &HideContext { bots: None, ..ctx.clone() }), None);
        assert_eq!(bot_of(&bot, Some(ctx.bots.as_deref().unwrap())).unwrap().model.as_deref(), Some("fake/model-1"));
        assert!(bot_of(&gone, Some(ctx.bots.as_deref().unwrap())).unwrap().deleted);
        let list = SessionsOverview { sessions: vec![bot, s("plain", |_| {})], ..overview() };
        assert_eq!(hide_counts(&list, &ctx).bot, 1);
        assert_eq!(apply_hidden(&list, &[HideGroup::Bot], &ctx).sessions[0].id, "plain");
    }

    #[test]
    fn words_share_the_menu_order() {
        assert_eq!(QUICK_FILTERS.iter().map(|f| quick_label(*f)).collect::<Vec<_>>(), ["Running", "Needs you", "Today"]);
        assert_eq!(HIDE_GROUPS.iter().map(|g| hide_label(*g)).collect::<Vec<_>>(), ["Sleeping", "On the default branch", "From a routine", "From an agent", "From a bot"]);
        assert_eq!(hide_hint(HideGroup::Automation), "Sessions a scheduled routine opened");
    }
}
