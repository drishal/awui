//! The Team sidebar as one view model, ported from `src/web/team.ts`. Leads keep their order ahead
//! of other bots; each bot has its threads from every harness, then its routines. Capability and spend
//! words come from what the harness and usage actually declare, never from a bot's informational role.

use crate::session_groups::{BotProfile, ProjectSession};
use awui_client::{HarnessStatus, SessionUsage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The name of a thread group whose bot profile was deleted.
pub const DELETED_BOT_NAME: &str = "Deleted bot";
/// The empty Team explanation shared with the terminal clients.
pub const TEAM_EMPTY_WORDS: &str = "Bots are named agents on any of your harnesses. Bots on the Awui harness only read; bots on coding harnesses can edit.";

/// A session's bot identity, including a profile that no longer exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggedBot {
    pub id: String,
    pub name: String,
    pub accent: Option<String>,
    pub model: Option<String>,
    pub deleted: bool,
}

/// Resolve the profile a tagged session belongs to, without inventing one before profiles arrive.
pub fn bot_of(session: &ProjectSession, bots: Option<&[BotProfile]>) -> Option<TaggedBot> {
    let id = session.bot.as_ref().filter(|id| !id.is_empty())?;
    let bots = bots?;
    Some(match bots.iter().find(|bot| &bot.id == id) {
        Some(bot) => TaggedBot { id: id.clone(), name: bot.name.clone(), accent: bot.accent.clone(), model: bot.model.clone(), deleted: false },
        None => TaggedBot { id: id.clone(), name: DELETED_BOT_NAME.into(), accent: None, model: None, deleted: true },
    })
}

/// A bot thread's memory size chip, absent when memory is off, empty, or unknown.
pub fn memory_chip_words(memory_enabled: Option<bool>, memory_bytes: Option<f64>) -> Option<String> {
    if memory_enabled == Some(false) { return None; }
    let bytes = memory_bytes.unwrap_or(0.0);
    if bytes <= 0.0 { return None; }
    Some(format!("Memory · {}", if bytes < 1024.0 { format!("{bytes} B") } else { format!("{} KB", crate::words::js_to_fixed(bytes / 1024.0, 1)) }))
}

/// A mode id with the one id that reads as a limit spelled out.
pub fn mode_words(mode: &str) -> String {
    let lowercase = mode.to_ascii_lowercase();
    if lowercase == "readonly" || lowercase == "read-only" || lowercase == "read_only" { "Read-only mode".into() } else { mode.into() }
}

/// What a bot may do, from declared harness capabilities rather than its permission setting alone.
pub fn capability_words(harness: Option<&HarnessStatus>, permission_mode: Option<&str>) -> Option<String> {
    let capabilities = &harness?.capabilities;
    if capabilities.read_only_harness { return Some("Read-only".into()); }
    if !capabilities.supports_permission_mode { return Some("Can edit · no permission modes".into()); }
    Some(match permission_mode {
        Some(mode) => format!("Can edit · {}", mode_words(mode)),
        None => "Can edit".into(),
    })
}

/// A bot's scheduled routine, reduced to what its card draws.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamRoutine {
    pub id: String,
    pub name: String,
    pub next_run_at: Option<f64>,
    pub last_run_outcome: Option<String>,
    pub last_run_detail: Option<String>,
}

/// One thread: the ordinary session, its harness's display name, and its bot's model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamThread {
    pub session: ProjectSession,
    pub harness_name: String,
    pub model: Option<String>,
}

/// A bot card's threads, spend, capabilities, and routines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamBot {
    pub id: String,
    pub name: String,
    pub role: Option<String>,
    pub harness_id: Option<String>,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub permission_mode: Option<String>,
    pub harness: Option<HarnessStatus>,
    pub deleted: bool,
    pub capability: Option<String>,
    pub spend: String,
    pub threads: Vec<TeamThread>,
    pub routines: Vec<TeamRoutine>,
}

/// Bots in display order, with the room rows passed through untouched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamModel {
    pub bots: Vec<TeamBot>,
    pub rooms: Vec<crate::dashboard::RoomSummary>,
}

/// Which thread sorts before another: newest activity first, then its id for a stable order.
pub fn newest_first(a: &TeamThread, b: &TeamThread) -> std::cmp::Ordering {
    let aw = timestamp(a.session.updated_at.as_deref());
    let bw = timestamp(b.session.updated_at.as_deref());
    let difference = bw - aw;
    if !aw.is_finite() || !bw.is_finite() || difference == 0.0 { compare_locale(&a.session.id, &b.session.id) } else { difference.total_cmp(&0.0) }
}
/// Sort a whole list the way the web's newest-first read behaves: dated threads newest first,
/// undated threads at the end, then ids within a tie. The TypeScript comparator's invalid-date
/// difference is not a total order, so native sorting must not feed that pair into an unstable gap.
pub fn sort_newest_first(threads: &mut [TeamThread]) {
    threads.sort_by(|a, b| match (timestamp(a.session.updated_at.as_deref()).is_finite(), timestamp(b.session.updated_at.as_deref()).is_finite()) {
        (true, true) => timestamp(b.session.updated_at.as_deref()).total_cmp(&timestamp(a.session.updated_at.as_deref())).then_with(|| compare_locale(&a.session.id, &b.session.id)),
        (false, true) => std::cmp::Ordering::Greater,
        (true, false) => std::cmp::Ordering::Less,
        (false, false) => compare_locale(&a.session.id, &b.session.id),
    });
}

fn timestamp(value: Option<&str>) -> f64 {
    // Null, the empty string, and invalid dates are not activity. Native callers supply ISO sessions;
    // that full runtime parser is shared with the other session selectors.
    value.and_then(crate::session_groups::parse_utc_date).unwrap_or(f64::NEG_INFINITY)
}

fn compare_locale(a: &str, b: &str) -> std::cmp::Ordering {
    // The browser's localeCompare uses the process locale. The standard en-US collation here compares
    // the text's scalar values, matching its ordering of ASCII ids and preserving deterministic native UI.
    a.cmp(b)
}

/// One bot's total tokens and known price. Null cost is unknown, not zero.
pub fn spend_words(usages: &[Option<&SessionUsage>]) -> String {
    let mut tokens = 0.0;
    let mut cost = None;
    let mut unpriced = 0usize;
    for usage in usages.into_iter().flatten() {
        tokens += usage.input + usage.cached_input + usage.cache_write + usage.output;
        match usage.cost {
            Some(price) => cost = Some(cost.unwrap_or(0.0) + price),
            None => unpriced += 1,
        }
    }
    if tokens == 0.0 && cost.is_none() { return "cost unavailable".into(); }
    format!("{} tokens · {}", crate::usage::short_tokens(tokens), if unpriced > 0 || cost.is_none() { "cost unavailable".into() } else { crate::usage::dollars(cost.unwrap_or(0.0), true) })
}

/// The delegated children's token and dollar usage, kept separate from their parent's window.
#[derive(Debug, Clone, Copy, PartialEq)]

pub struct DelegatedSpend<'a> {
    pub count: usize,
    pub usage: Option<&'a SessionUsage>,
}

/// A thread's own spend, then a separate line for every child it started.
pub fn thread_spend(usage: Option<&SessionUsage>, delegated: Option<DelegatedSpend<'_>>) -> Option<String> {
    let own = usage.map(|usage| spend_words(&[Some(usage)]));
    let children = delegated.filter(|delegated| delegated.count > 0).map(delegated_words);
    match (own, children) {
        (None, None) => None,
        (own, children) => Some([own, children].into_iter().flatten().collect::<Vec<_>>().join(" · ")),
    }
}

fn delegated_words(delegated: DelegatedSpend<'_>) -> String {
    let label = format!("Delegated {}{}", delegated.count, if delegated.count == 1 { " task" } else { " tasks" });
    let Some(usage) = delegated.usage else { return label; };
    let tokens = usage.input + usage.cached_input + usage.cache_write + usage.output;
    [Some(label), Some(format!("{} tokens", crate::usage::short_tokens(tokens))), usage.cost.map(|cost| crate::usage::dollars(cost, true))].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Leads first, retaining the person's own order within each rank.
pub fn order_bots(bots: &[BotProfile]) -> Vec<BotProfile> {
    let mut out = bots.to_vec();
    out.sort_by_key(|bot| if bot.role.as_deref().unwrap_or_default().trim().eq_ignore_ascii_case("lead") { 0 } else { 1 });
    out
}

/// `provider/id` shown as the id alone; the whole id stays available to the caller for hover text.
pub fn short_model(model: &str) -> String { model.split('/').next_back().unwrap_or(model).into() }

/// A routine as Team's pure input needs it. Routine-specific cadence and hooks remain wire data.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TeamRoutineInput {
    pub id: String,
    pub name: String,
    pub bot_id: Option<String>,
    pub next_run_at: Option<f64>,
    pub last_run_outcome: Option<String>,
    pub last_run_detail: Option<String>,
}

/// Every input to `build_team`. Null bot profiles/routines mean their lists have not arrived.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BuildTeamInput {
    pub bots: Option<Vec<BotProfile>>,
    pub sessions: Vec<ProjectSession>,
    pub rooms: Vec<crate::dashboard::RoomSummary>,
    pub harnesses: Vec<HarnessStatus>,
    pub routines: Option<Vec<TeamRoutineInput>>,
}

/// Build bot cards with their threads sorted newest-first and deleted profiles grouped rather than dropped.
pub fn build_team(input: &BuildTeamInput) -> TeamModel {
    let Some(bots) = &input.bots else { return TeamModel { bots: vec![], rooms: input.rooms.clone() }; };
    let known: BTreeMap<&str, &HarnessStatus> = input.harnesses.iter().map(|harness| (harness.id.as_str(), harness)).collect();
    let profiles: BTreeMap<&str, &BotProfile> = bots.iter().map(|bot| (bot.id.as_str(), bot)).collect();
    let mut routine_map: BTreeMap<&str, Vec<TeamRoutine>> = BTreeMap::new();
    for routine in input.routines.as_deref().unwrap_or_default() {
        let Some(bot) = routine.bot_id.as_deref() else { continue };
        routine_map.entry(bot).or_default().push(TeamRoutine { id: routine.id.clone(), name: routine.name.clone(), next_run_at: routine.next_run_at, last_run_outcome: routine.last_run_outcome.clone(), last_run_detail: routine.last_run_detail.clone() });
    }
    for routines in routine_map.values_mut() {
        routines.sort_by(|a, b| a.next_run_at.unwrap_or(f64::INFINITY).total_cmp(&b.next_run_at.unwrap_or(f64::INFINITY)).then_with(|| compare_locale(&a.name, &b.name)));
    }
    let mut threads: BTreeMap<&str, Vec<TeamThread>> = BTreeMap::new();
    let mut orphaned = Vec::new();
    for session in &input.sessions {
        let Some(bot_id) = session.bot.as_deref() else { continue };
        let profile = profiles.get(bot_id);
        let harness = known.get(session.harness_id.as_str()).copied();
        let thread = TeamThread { session: session.clone(), harness_name: harness.map_or_else(|| session.harness_id.clone(), |harness| harness.display_name.clone()), model: profile.map_or(None, |bot| bot.model.clone()) };
        if profile.is_some() { threads.entry(bot_id).or_default().push(thread); } else { orphaned.push(thread); }
    }
    let mut cards: Vec<TeamBot> = order_bots(bots).into_iter().map(|bot| {
        let harness = known.get(bot.harness_id.as_deref().unwrap_or_default()).copied();
        let mut bot_threads = threads.remove(bot.id.as_str()).unwrap_or_default();
        sort_newest_first(&mut bot_threads);
        let usages = bot_threads.iter().map(|thread| thread.session.usage.as_ref()).collect::<Vec<_>>();
        TeamBot {
            id: bot.id.clone(), name: bot.name.clone(), role: bot.role.as_ref().filter(|role| !role.trim().is_empty()).map(|role| role.trim().into()), harness_id: bot.harness_id.clone(), model: bot.model.clone(),
            thinking_level: bot.thinking_level.clone(), permission_mode: bot.permission_mode.clone(), harness: harness.cloned(), deleted: false,
            capability: capability_words(harness, bot.permission_mode.as_deref()), spend: spend_words(&usages), threads: bot_threads, routines: routine_map.remove(bot.id.as_str()).unwrap_or_default(),
        }
    }).collect();
    if !orphaned.is_empty() {
        sort_newest_first(&mut orphaned);
        let usages = orphaned.iter().map(|thread| thread.session.usage.as_ref()).collect::<Vec<_>>();
        cards.push(TeamBot { id: String::new(), name: DELETED_BOT_NAME.into(), role: None, harness_id: None, model: None, thinking_level: None, permission_mode: None, harness: None, deleted: true, capability: None, spend: spend_words(&usages), threads: orphaned, routines: vec![] });
    }
    TeamModel { bots: cards, rooms: input.rooms.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::HarnessCapabilities;

    fn harness(id: &str, modes: bool, readonly: bool) -> HarnessStatus {
        HarnessStatus { id: id.into(), display_name: id.into(), base_id: None, available: true, version: None, version_detail: None, reason: None, warnings: vec![], capabilities: HarnessCapabilities { supports_permission_mode: modes, read_only_harness: readonly, ..Default::default() }, overrides: Default::default(), accent: "link".into(), enabled: None, setup_command: None, icon: None }
    }
    fn bot(id: &str, role: &str) -> BotProfile { BotProfile { id: id.into(), name: id.into(), harness_id: Some("fake".into()), role: Some(role.into()), ..Default::default() } }
    fn thread(id: &str, updated_at: &str) -> TeamThread { TeamThread { session: ProjectSession { id: id.into(), updated_at: Some(updated_at.into()), ..Default::default() }, harness_name: "Fake".into(), model: None } }
    fn usage(cost: Option<f64>, output: f64) -> SessionUsage { SessionUsage { output, cost, ..Default::default() } }

    #[test]
    fn words_follow_capabilities_not_the_mode_limit() {
        let read = harness("awui", false, true);
        assert_eq!(capability_words(Some(&read), Some("default")).as_deref(), Some("Read-only"));
        let write = harness("fake", true, false);
        assert_eq!(capability_words(Some(&write), None).as_deref(), Some("Can edit"));
        assert_eq!(capability_words(Some(&write), Some("read-only")).as_deref(), Some("Can edit · Read-only mode"));
        assert_eq!(capability_words(Some(&harness("other", false, false)), Some("anything")).as_deref(), Some("Can edit · no permission modes"));
        assert_eq!(capability_words(None, None), None);
    }

    #[test]
    fn memory_and_model_words_keep_their_small_rules() {
        assert_eq!(memory_chip_words(None, Some(3174.0)).as_deref(), Some("Memory · 3.1 KB"));
        assert_eq!(memory_chip_words(None, Some(640.0)).as_deref(), Some("Memory · 640 B"));
        assert_eq!(memory_chip_words(Some(false), Some(640.0)), None);
        assert_eq!(memory_chip_words(None, None), None);
        assert_eq!(short_model("opencode-go/kimi-k2"), "kimi-k2");
        assert_eq!(short_model("opus"), "opus");
    }

    #[test]
    fn spend_distinguishes_null_cost_from_a_measured_zero() {
        assert_eq!(spend_words(&[]), "cost unavailable");
        assert_eq!(spend_words(&[Some(&usage(Some(0.02), 1000.0)), Some(&usage(Some(0.02), 1000.0))]), "2.0k tokens · $0.04");
        assert_eq!(spend_words(&[Some(&usage(None, 1000.0)), Some(&usage(Some(0.02), 1000.0))]), "2.0k tokens · cost unavailable");
        assert_eq!(thread_spend(None, Some(DelegatedSpend { count: 1, usage: None })).as_deref(), Some("Delegated 1 task"));
        assert_eq!(thread_spend(Some(&usage(Some(0.02), 1000.0)), Some(DelegatedSpend { count: 2, usage: Some(&usage(Some(1.8), 120_000.0)) })).as_deref(), Some("1.0k tokens · $0.02 · Delegated 2 tasks · 120k tokens · $1.80"));
    }

    #[test]
    fn orders_leads_and_threads_and_groups_deleted_profiles() {
        let ordered = order_bots(&[bot("Scout", "researcher"), bot("Atlas", "lead"), bot("Boreas", "Lead")]);
        assert_eq!(ordered.iter().map(|bot| bot.id.as_str()).collect::<Vec<_>>(), ["Atlas", "Boreas", "Scout"]);
        let mut threads = vec![thread("old", "2026-10-01T10:00:00Z"), thread("new", "2026-10-03T10:00:00Z"), thread("none", "")];
        sort_newest_first(&mut threads);
        assert_eq!(threads.iter().map(|thread| thread.session.id.as_str()).collect::<Vec<_>>(), ["new", "old", "none"]);
        let input = BuildTeamInput { bots: Some(vec![bot("Atlas", "lead")]), sessions: vec![ProjectSession { id: "gone".into(), bot: Some("b-deleted".into()), ..Default::default() }], ..Default::default() };
        assert_eq!(build_team(&input).bots.last().unwrap().name, DELETED_BOT_NAME);
    }

    #[test]
    fn no_cards_appear_before_the_bot_profiles_arrive() {
        let input = BuildTeamInput { bots: None, rooms: vec![Default::default()], ..Default::default() };
        assert!(build_team(&input).bots.is_empty());
        assert_eq!(build_team(&input).rooms.len(), 1);
    }
}
