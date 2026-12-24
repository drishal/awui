//! A session row's subline, native tooltip, marks, and elapsed run time, ported from
//! `src/web/session-state.ts`. These selectors preserve one fact per small row: the agent's own
//! status wins over its origin, which wins over a non-trunk branch. They do no drawing or storage.

use crate::agent_status::{AGENT_STATUS_WORDS, agent_status_text};
use crate::plain_title::{plain_title, title_part};
use crate::recent_view::ProjectTag;
use crate::session_groups::{AgentStatusLine, AgentStatusState, HerdrStatus, ProjectSession, is_trunk_branch, parse_utc_date};
use crate::words::format_duration;
use serde::{Deserialize, Serialize};

/// The fact a tagged row says before its project: a status word plus note, or plain agent/origin words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", rename_all_fields = "camelCase")]
pub enum TagFact {
    #[serde(rename = "state")]
    State { word: String, note: Option<String> },
    #[serde(rename = "words")]
    Words { text: String },
}

/// The one muted line below a session title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", rename_all_fields = "camelCase")]
pub enum RowSubline {
    #[serde(rename = "tag")]
    Tag { tag: ProjectTag, fact: Option<TagFact> },
    #[serde(rename = "agent")]
    Agent { text: String, state: AgentStatusState, line: String, at: i64 },
    #[serde(rename = "branch")]
    Branch { text: String },
    #[serde(rename = "origin")]
    Origin { text: String },
}

/// The project and optional branch available to one row's subline and tooltip.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RowOptions {
    pub tag: Option<ProjectTag>,
    pub branch: Option<String>,
    pub group_branch: Option<String>,
}

/// Build the row's subline. A fact takes the tag branch's place; a group head states its own branch once.
pub fn row_subline(session: &ProjectSession, opts: &RowOptions) -> Option<RowSubline> {
    if let Some(tag) = &opts.tag {
        let fact = tag_fact(session.agent_status.as_ref()).or_else(|| words_of(origin_words(session)));
        let tag = if fact.is_some() || (opts.group_branch.is_some() && tag.branch == opts.group_branch) { ProjectTag { branch: None, ..tag.clone() } } else { tag.clone() };
        return Some(RowSubline::Tag { tag, fact });
    }
    if let Some(status) = &session.agent_status {
        let line = agent_status_text(status);
        return Some(RowSubline::Agent { text: if status.comment.is_empty() { line.clone() } else { status.comment.clone() }, state: status.state, line, at: status.at });
    }
    if let Some(origin) = origin_words(session) {
        return Some(RowSubline::Origin { text: origin });
    }
    let branch = opts.branch.as_deref()?;
    if Some(branch) == opts.group_branch.as_deref() || is_trunk_branch(Some(branch)) { return None; }
    Some(RowSubline::Branch { text: branch.into() })
}

/// Keep a row's full plain title and clipped supporting facts in its native tooltip.
pub fn row_title(session: &ProjectSession, opts: &RowOptions) -> String {
    let sub = row_subline(session, opts);
    let mut parts = vec![title_part(&plain_title(&session.title))];
    if let Some(RowSubline::Tag { tag, fact }) = &sub {
        if let Some(fact) = fact { parts.push(title_part(&fact_text(fact))); }
        parts.push(title_part(&tag.name));
        if let Some(branch) = &tag.branch { parts.push(title_part(branch)); }
    } else if let Some(sub) = &sub {
        parts.push(title_part(sub_text(sub)));
    }
    let own = opts.tag.as_ref().and_then(|tag| tag.branch.as_deref()).or(opts.branch.as_deref());
    let said = match &sub {
        Some(RowSubline::Branch { text }) => Some(text.as_str()),
        Some(RowSubline::Tag { tag, .. }) => tag.branch.as_deref(),
        _ => None,
    };
    if let Some(branch) = own {
        if Some(branch) != said && !is_trunk_branch(Some(branch)) && Some(branch) != opts.group_branch.as_deref() { parts.push(title_part(branch)); }
    }
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn sub_text(sub: &RowSubline) -> &str {
    match sub {
        RowSubline::Agent { text, .. } | RowSubline::Branch { text } | RowSubline::Origin { text } => text,
        RowSubline::Tag { .. } => "",
    }
}

fn fact_text(fact: &TagFact) -> String {
    match fact {
        TagFact::State { word, note } => match note.as_deref().filter(|note| !note.is_empty()) { Some(note) => format!("{word} · {note}"), None => word.clone() },
        TagFact::Words { text } => text.clone(),
    }
}

/// Name a delegated child's live parent when known; a routine or an unknown agent by its role only.
pub fn origin_words(session: &ProjectSession) -> Option<String> {
    if let Some(lineage) = &session.lineage {
        return Some(lineage.parent_title.as_ref().map_or_else(|| "From another agent".into(), |parent| format!("From {parent}")));
    }
    match session.origin.as_deref() {
        Some("routine") => Some("Scheduled routine".into()),
        Some("agent") => Some("From another agent".into()),
        _ => None,
    }
}

/// Whether the leading mark column is needed for mixed harness identities or any bot mark.
pub fn draws_mark_column(rows: &[ProjectSession]) -> bool { rows.iter().any(|row| Some(row.harness_id.as_str()) != rows.first().map(|first| first.harness_id.as_str()) || row.bot.is_some()) }

fn tag_fact(status: Option<&AgentStatusLine>) -> Option<TagFact> {
    let status = status?;
    if status.state == AgentStatusState::Blocked {
        return Some(TagFact::State { word: "blocked".into(), note: if status.comment.is_empty() { None } else { Some(status.comment.clone()) } });
    }
    Some(TagFact::Words { text: if status.comment.is_empty() { agent_status_text(status) } else { status.comment.clone() } })
}

fn words_of(text: Option<String>) -> Option<TagFact> { text.map(|text| TagFact::Words { text }) }

/// The leading slot's working/needing/harness state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowMark { Working, Needs, Harness }

/// The two state marks a columnless list puts beside the age.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowMetaMark { Working, Needs }

/// The small coloured word substituted for the row's age.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowWord {
    pub text: String,
    pub tone: String,
}

/// The one quiet lifecycle glyph, with handover preferred to herdr preferred to parked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowGlyph {
    pub kind: String,
    pub class_name: String,
    pub label: String,
}

/// Both slots' chosen marks, word and glyph, plus unread weight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowState {
    pub mark: Option<RowMark>,
    pub meta_mark: Option<RowMetaMark>,
    pub word: Option<RowWord>,
    /// The compact row's small green dot, in place of the word "Done".
    pub done: bool,
    pub glyph: Option<RowGlyph>,
    pub unread: bool,
}

/// Which state a caller knows about the open chat and which section a row occupies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RowStateOptions {
    pub working: bool,
    pub show_harness: bool,
    pub section: Option<String>,
    pub now: Option<i64>,
    pub lead: Option<String>,
    /// The compact sidebar style's one line: words only for what waits on a person.
    pub quiet: bool,
}

impl Default for RowStateOptions {
    fn default() -> Self { Self { working: false, show_harness: false, section: None, now: Some(0), lead: None, quiet: false } }
}

/// Choose the one state of each row slot. Asking outranks working in the same slot, never both.
pub fn row_state(session: &ProjectSession, opts: &RowStateOptions) -> RowState {
    let snoozed = session.snoozed_until.unwrap_or(0) > opts.now.unwrap_or(0);
    let run = if opts.working && session.asking != Some(true) { Some(RowMetaMark::Working) } else if session.asking == Some(true) { Some(RowMetaMark::Needs) } else { None };
    let lead = opts.show_harness && opts.lead.as_deref() != Some("bot");
    let mark = lead.then(|| match run { Some(RowMetaMark::Working) => RowMark::Working, Some(RowMetaMark::Needs) => RowMark::Needs, None => RowMark::Harness });
    let meta_mark = if lead { None } else { run };
    let loud = row_word(session, opts.working, snoozed, opts.section.as_deref());
    let done = opts.quiet && loud.as_ref().is_some_and(|word| word.text == "Done");
    let blocked = opts.quiet && !snoozed && run.is_none() && session.agent_status.as_ref().is_some_and(|status| status.state == AgentStatusState::Blocked);
    let word = if blocked { Some(RowWord { text: "Blocked".into(), tone: "warn".into() }) } else { loud.filter(|word| !opts.quiet || !matches!(word.text.as_str(), "Working" | "Done")) };
    RowState { mark, meta_mark, word, done, glyph: row_glyph(session), unread: session.unread == Some(true) }
}

fn row_word(session: &ProjectSession, working: bool, snoozed: bool, section: Option<&str>) -> Option<RowWord> {
    if snoozed || (session.asking == Some(true) && section == Some("needs")) || (working && section == Some("working")) { return None; }
    if session.asking == Some(true) { return Some(RowWord { text: "Needs you".into(), tone: "warn".into() }); }
    if working { return Some(RowWord { text: "Working".into(), tone: "accent".into() }); }
    match session.agent_status.as_ref().map(|status| status.state) {
        Some(AgentStatusState::Review) => Some(RowWord { text: "Review".into(), tone: "accent".into() }),
        Some(AgentStatusState::Done) => Some(RowWord { text: "Done".into(), tone: "ok".into() }),
        _ => None,
    }
}

fn row_glyph(session: &ProjectSession) -> Option<RowGlyph> {
    if session.handover == Some(true) {
        let line = session.handover_command.as_ref().map_or_else(|| "Handed to a terminal".into(), |command| format!("Handed to a terminal: {command}"));
        return Some(RowGlyph { kind: "handover".into(), class_name: "session-handover".into(), label: line });
    }
    if let Some(HerdrStatus { pane_id, status }) = &session.herdr {
        return Some(RowGlyph { kind: "herdr".into(), class_name: format!("session-herdr is-{status}"), label: format!("Open in herdr, pane {pane_id} ({status})") });
    }
    if session.parked == Some(true) && session.live_chat_id.is_none() {
        return Some(RowGlyph { kind: "parked".into(), class_name: "session-parked".into(), label: "Parked: the agent was parked after sitting idle; opening it resumes the same session".into() });
    }
    None
}

/// Time since a working row's last activity. A missing, malformed, or future start leaves its age in place.
pub fn run_elapsed(session: &ProjectSession, now: f64) -> Option<String> {
    let start = session.updated_at.as_deref().and_then(parse_utc_date)?;
    if start > now { return None; }
    Some(format_duration(now - start))
}

/// The state's words as a lookup table for callers drawing their own state labels.
pub const fn state_words() -> &'static [(AgentStatusState, &'static str)] { AGENT_STATUS_WORDS }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_groups::ChatLineage;
    use awui_client::ChatStatus;

    fn s(extra: impl FnOnce(&mut ProjectSession)) -> ProjectSession {
        let mut session = ProjectSession { id: "x".into(), harness_id: "pi".into(), title: "a chat".into(), updated_at: Some("2026-11-26T10:00:00Z".into()), workspace_id: "webui".into(), ..Default::default() };
        extra(&mut session);
        session
    }
    fn tag() -> ProjectTag { ProjectTag { id: "wt".into(), name: "awui-wt".into(), branch: Some("feat/sidebar".into()) } }
    fn status(state: AgentStatusState, comment: &str) -> AgentStatusLine { AgentStatusLine { state, comment: comment.into(), at: 7 } }
    fn opts(tag: Option<ProjectTag>) -> RowOptions { RowOptions { tag, ..Default::default() } }

    #[test]
    fn tag_subline_leads_with_the_agent_fact() {
        assert_eq!(row_subline(&s(|_| {}), &opts(Some(tag()))), Some(RowSubline::Tag { tag: tag(), fact: None }));
        assert_eq!(row_subline(&s(|s| s.agent_status = Some(status(AgentStatusState::Review, "ready to merge"))), &opts(Some(tag()))), Some(RowSubline::Tag { tag: ProjectTag { branch: None, ..tag() }, fact: Some(TagFact::Words { text: "ready to merge".into() }) }));
        assert_eq!(row_subline(&s(|s| s.agent_status = Some(status(AgentStatusState::Blocked, "waiting on CI"))), &opts(Some(tag()))), Some(RowSubline::Tag { tag: ProjectTag { branch: None, ..tag() }, fact: Some(TagFact::State { word: "blocked".into(), note: Some("waiting on CI".into()) }) }));
        let done = s(|s| s.agent_status = Some(status(AgentStatusState::Blocked, "")));
        assert_eq!(row_subline(&done, &opts(Some(tag()))), Some(RowSubline::Tag { tag: ProjectTag { branch: None, ..tag() }, fact: Some(TagFact::State { word: "blocked".into(), note: None }) }));
    }

    #[test]
    fn inside_a_project_status_origin_then_branch_wins() {
        let review = s(|s| s.agent_status = Some(status(AgentStatusState::Review, "ready to merge")));
        assert_eq!(row_subline(&review, &opts(None)), Some(RowSubline::Agent { text: "ready to merge".into(), state: AgentStatusState::Review, line: "ready for review · ready to merge".into(), at: 7 }));
        let blocked = s(|s| s.agent_status = Some(status(AgentStatusState::Blocked, "")));
        assert_eq!(row_subline(&blocked, &opts(None)), Some(RowSubline::Agent { text: "blocked".into(), state: AgentStatusState::Blocked, line: "blocked".into(), at: 7 }));
        assert_eq!(row_subline(&s(|s| s.origin = Some("routine".into())), &opts(None)), Some(RowSubline::Origin { text: "Scheduled routine".into() }));
        let branch = RowOptions { branch: Some("feat/sidebar".into()), ..Default::default() };
        assert_eq!(row_subline(&s(|_| {}), &branch), Some(RowSubline::Branch { text: "feat/sidebar".into() }));
        assert_eq!(row_subline(&s(|_| {}), &RowOptions { branch: Some("main".into()), ..Default::default() }), None);
        assert_eq!(row_subline(&s(|_| {}), &RowOptions { branch: Some("test".into()), group_branch: Some("test".into()), ..Default::default() }), None);
        assert_eq!(row_subline(&s(|_| {}), &RowOptions { tag: Some(tag()), group_branch: Some("feat/sidebar".into()), ..Default::default() }), Some(RowSubline::Tag { tag: ProjectTag { branch: None, ..tag() }, fact: None }));
    }

    #[test]
    fn origin_says_a_live_parent_or_another_agent_not_a_lost_title() {
        let lineage = ChatLineage { kind: "delegate".into(), task_id: "t1".into(), parent_chat_id: "c0".into(), parent_title: Some("Fix CI".into()), depth: 1, ..Default::default() };
        assert_eq!(origin_words(&s(|s| s.origin = Some("agent".into()))).as_deref(), Some("From another agent"));
        assert_eq!(origin_words(&s(|s| s.lineage = Some(lineage.clone()))).as_deref(), Some("From Fix CI"));
        assert_eq!(origin_words(&s(|s| s.lineage = Some(ChatLineage { parent_title: None, ..lineage }))).as_deref(), Some("From another agent"));
        assert_eq!(origin_words(&s(|s| s.origin = Some("routine".into()))).as_deref(), Some("Scheduled routine"));
        assert_eq!(origin_words(&s(|_| {})), None);
        assert_eq!(row_subline(&s(|s| s.origin = Some("routine".into())), &opts(Some(tag()))), Some(RowSubline::Tag { tag: ProjectTag { branch: None, ..tag() }, fact: Some(TagFact::Words { text: "Scheduled routine".into() }) }));
    }

    #[test]
    fn leading_state_and_meta_slots_agree_with_harness_and_bot_columns() {
        let options = |working, show_harness, lead: Option<&str>| RowStateOptions { working, show_harness, lead: lead.map(str::to_string), ..Default::default() };
        let running = s(|s| s.status = Some(ChatStatus::Running));
        assert_eq!(row_state(&running, &options(true, true, None)).mark, Some(RowMark::Working));
        let asking = s(|s| { s.status = Some(ChatStatus::Running); s.asking = Some(true); });
        assert_eq!(row_state(&asking, &options(true, true, None)).mark, Some(RowMark::Needs));
        assert_eq!(row_state(&s(|_| {}), &options(false, true, None)).mark, Some(RowMark::Harness));
        assert_eq!(row_state(&running, &options(true, false, None)).meta_mark, Some(RowMetaMark::Working));
        assert_eq!(row_state(&asking, &options(false, false, None)).meta_mark, Some(RowMetaMark::Needs));
        let bot = s(|s| s.bot = Some("b1".into()));
        assert_eq!(row_state(&bot, &options(false, true, Some("bot"))).mark, None);
        assert_eq!(row_state(&running, &options(true, true, Some("bot"))).meta_mark, Some(RowMetaMark::Working));
    }

    #[test]
    fn age_slot_names_attention_work_review_and_done_once() {
        let state = |s, o| row_state(&s, &o).word;
        assert_eq!(state(s(|s| s.asking = Some(true)), Default::default()), Some(RowWord { text: "Needs you".into(), tone: "warn".into() }));
        assert_eq!(state(s(|_| {}), RowStateOptions { working: true, ..Default::default() }), Some(RowWord { text: "Working".into(), tone: "accent".into() }));
        for (agent, text, tone) in [(AgentStatusState::Done, "Done", "ok"), (AgentStatusState::Review, "Review", "accent")] {
            assert_eq!(state(s(|s| s.agent_status = Some(status(agent, ""))), Default::default()), Some(RowWord { text: text.into(), tone: tone.into() }));
        }
        assert_eq!(state(s(|s| s.agent_status = Some(status(AgentStatusState::Blocked, "waiting on CI"))), Default::default()), None);
        assert_eq!(state(s(|s| { s.asking = Some(true); s.snoozed_until = Some(5000); }), RowStateOptions { now: Some(1000), ..Default::default() }), None);
        assert_eq!(state(s(|s| s.asking = Some(true)), RowStateOptions { section: Some("needs".into()), ..Default::default() }), None);
        assert_eq!(state(s(|s| s.asking = Some(true)), RowStateOptions { section: Some("working".into()), ..Default::default() }), Some(RowWord { text: "Needs you".into(), tone: "warn".into() }));
    }

    #[test]
    fn lifecycle_glyphs_prioritize_handover_herdr_then_parked() {
        let all = s(|s| { s.handover = Some(true); s.handover_command = Some("pi --resume x".into()); s.herdr = Some(HerdrStatus { pane_id: "w1:p1".into(), status: "idle".into() }); s.parked = Some(true); });
        assert_eq!(row_glyph(&all), Some(RowGlyph { kind: "handover".into(), class_name: "session-handover".into(), label: "Handed to a terminal: pi --resume x".into() }));
        let herdr = s(|s| s.herdr = Some(HerdrStatus { pane_id: "w1:p2".into(), status: "working".into() }));
        assert_eq!(row_glyph(&herdr).unwrap().label, "Open in herdr, pane w1:p2 (working)");
        assert_eq!(row_glyph(&s(|s| s.parked = Some(true))).unwrap().kind, "parked");
        assert_eq!(row_glyph(&s(|s| { s.parked = Some(true); s.live_chat_id = Some("c1".into()); })), None);
        assert!(row_state(&s(|s| s.unread = Some(true)), &Default::default()).unread);
    }

    #[test]
    fn elapsed_counts_from_the_last_activity_not_a_future_clock() {
        let at = |time| parse_utc_date(time).unwrap();
        assert_eq!(run_elapsed(&s(|_| {}), at("2026-11-26T10:00:12Z")).as_deref(), Some("12s"));
        assert_eq!(run_elapsed(&s(|_| {}), at("2026-11-26T10:01:04Z")).as_deref(), Some("1m 4s"));
        assert_eq!(run_elapsed(&s(|_| {}), at("2026-11-26T10:05:00Z")).as_deref(), Some("5m"));
        assert_eq!(run_elapsed(&s(|_| {}), at("2026-11-26T11:30:00Z")).as_deref(), Some("1h 30m"));
        assert_eq!(run_elapsed(&s(|_| {}), at("2026-11-26T10:00:00Z")).as_deref(), Some("<1s"));
        assert_eq!(run_elapsed(&s(|s| s.updated_at = None), at("2026-11-26T10:00:00Z")), None);
        assert_eq!(run_elapsed(&s(|s| s.updated_at = Some("not a time".into())), at("2026-11-26T10:00:00Z")), None);
        assert_eq!(run_elapsed(&s(|_| {}), at("2026-11-26T09:59:00Z")), None);
    }

    #[test]
    fn tooltips_keep_the_fact_project_and_other_branch_independently_bounded() {
        assert_eq!(row_title(&s(|_| {}), &opts(Some(tag()))), "a chat · awui-wt · feat/sidebar");
        let done = s(|s| s.agent_status = Some(status(AgentStatusState::Done, "ready to merge")));
        assert_eq!(row_title(&done, &opts(Some(tag()))), "a chat · ready to merge · awui-wt · feat/sidebar");
        let blocked = s(|s| s.agent_status = Some(status(AgentStatusState::Blocked, "waiting on CI")));
        assert_eq!(row_title(&blocked, &opts(Some(tag()))), "a chat · blocked · waiting on CI · awui-wt · feat/sidebar");
        assert_eq!(row_title(&s(|s| s.origin = Some("routine".into())), &opts(None)), "a chat · Scheduled routine");
        assert_eq!(row_title(&s(|s| s.title = "**Fix** the `bug`\nin\tone line".into()), &opts(None)), "Fix the bug in one line");
        let status_text = "DeepSeek research, live Pi audit, and two-model council review all finished cleanly";
        let long = "x".repeat(300);
        let result = row_title(&s(|s| { s.title = long.clone(); s.agent_status = Some(status(AgentStatusState::Done, status_text)); }), &opts(Some(tag())));
        assert_eq!(result, format!("{}… · {status_text} · awui-wt · feat/sidebar", "x".repeat(99)));
        assert_eq!(row_title(&s(|s| s.agent_status = Some(status(AgentStatusState::Working, &long))), &opts(None)), format!("a chat · {}…", "x".repeat(99)));
    }

    #[test]
    fn a_list_needs_marks_for_mixed_harnesses_or_any_bot() {
        let pi = s(|_| {});
        let omp = s(|s| s.harness_id = "omp".into());
        assert!(!draws_mark_column(std::slice::from_ref(&pi)));
        assert!(draws_mark_column(&[pi.clone(), omp]));
        assert!(draws_mark_column(&[s(|s| s.bot = Some("b".into())), pi]));
        assert_eq!(state_words()[2].1, "ready for review");
    }
}
