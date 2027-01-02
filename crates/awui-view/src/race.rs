//! The words a comparison (race) uses for a member's state, for what a cleanup did, and for
//! the context rail's readout, worded like `race-words.ts` and `ContextPanel.tsx` so the
//! native clients say what the web says. Pure: no I/O, no drawing, no action.

use awui_client::{Race, RaceMember, RaceMemberStatus};

/// A member's live status as the race panel words it. A status word this client does not
/// know yet, or no status at all, stays `unknown` rather than claiming an outcome.
pub fn status_word(status: Option<&RaceMemberStatus>) -> &'static str {
    match status {
        Some(RaceMemberStatus::Running) => "running",
        Some(RaceMemberStatus::Settled) => "finished",
        Some(RaceMemberStatus::Failed) => "failed",
        Some(RaceMemberStatus::Closed) => "chat closed",
        Some(RaceMemberStatus::Other(_)) | None => "unknown",
    }
}

/// Why a cleanup would keep this loser, in the panel's words. The precedence is the web's:
/// a still-running member wins over its dirtiness, and dirtiness over its unmerged commits.
pub fn loser_state(member: &RaceMember) -> String {
    if member.status == Some(RaceMemberStatus::Running) {
        return "still running".into();
    }
    if member.dirty == Some(true) {
        return "has uncommitted work".into();
    }
    let unmerged = member.unmerged.unwrap_or(0);
    if unmerged > 0 {
        return format!("{unmerged} unmerged commit{}", if unmerged == 1 { "" } else { "s" });
    }
    if member.status == Some(RaceMemberStatus::Closed) {
        return "clean, chat closed".into();
    }
    "clean".into()
}

/// What a cleanup did to one member (its `reason`, when it kept something). A reason word
/// this client does not know yet is said as itself, like the web's missing map entry.
pub fn cleanup_word(reason: Option<&str>) -> String {
    match reason {
        None => "worktree and branch removed".into(),
        Some("running") => "kept: still running".into(),
        Some("uncommitted") => "kept: uncommitted work".into(),
        Some("moved") => "kept: its HEAD moved off the branch".into(),
        Some("unmerged") => "kept: unmerged commits".into(),
        Some("branch_kept") => "worktree removed, branch kept".into(),
        Some("worktree_gone") => "worktree was already gone".into(),
        Some("worktree_refused") => "kept: git refused to remove it".into(),
        Some("outside_project") => "kept: its worktree is outside the project".into(),
        Some(reason) => reason.into(),
    }
}

/// The part of a model id a person reads: what follows the provider.
fn short_model(model: &str) -> &str {
    model.rsplit('/').next().filter(|word| !word.is_empty()).unwrap_or(model)
}

/// What tells a comparison's members apart, in their order (`memberLabels`). An agent that runs once is its name; one
/// that runs again adds its model, then its level when the model repeats, then a number when nothing else differs.
/// `names` is each member's agent as the app calls it.
pub fn member_labels(members: &[RaceMember], names: &[String]) -> Vec<String> {
    let labels: Vec<String> = members.iter().enumerate().map(|(i, member)| {
        let name = names.get(i).unwrap_or(&member.harness_id);
        let same: Vec<&RaceMember> = members.iter().filter(|other| other.harness_id == member.harness_id).collect();
        if same.len() == 1 { return name.clone(); }
        let short = member.model.as_deref().map_or("default model", short_model);
        // Two providers' ids for one model read the same once cut, so those keep the whole id.
        let clash = same.iter().any(|other| other.model != member.model && other.model.as_deref().is_some_and(|model| short_model(model) == short));
        let word = member.model.as_deref().filter(|_| clash).unwrap_or(short);
        let levels = same.iter().any(|other| other.model == member.model && other.thinking_level != member.thinking_level);
        let level = if levels { format!(" · {}", member.thinking_level.as_deref().unwrap_or("default effort")) } else { String::new() };
        format!("{name} · {word}{level}")
    }).collect();
    labels.iter().enumerate().map(|(i, label)| {
        if labels.iter().filter(|other| *other == label).count() == 1 { return label.clone(); }
        format!("{label} #{}", labels[..=i].iter().filter(|other| *other == label).count())
    }).collect()
}

/// The context rail's readout for one race. The precedence is the web's: a chosen winner
/// reads done, else any running member reads working, else the race waits for review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaceReadout {
    Chosen,
    Working,
    AwaitingReview,
}

impl RaceReadout {
    pub fn of(race: &Race) -> Self {
        if race.winner_chat_id.is_some() {
            Self::Chosen
        } else if race.members.iter().any(|member| member.status == Some(RaceMemberStatus::Running)) {
            Self::Working
        } else {
            Self::AwaitingReview
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Chosen => "Chosen",
            Self::Working => "Working",
            Self::AwaitingReview => "Awaiting review",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::RaceCleanupMember;

    fn member(status: Option<RaceMemberStatus>, dirty: Option<bool>, unmerged: Option<u64>) -> RaceMember {
        RaceMember {
            chat_id: "77777777-7777-4777-8777-777777777777".into(),
            harness_id: "fake".into(),
            branch: "awui/compare-fake-1a2b".into(),
            worktree: "compare-fake-1a2b".into(),
            status,
            dirty,
            unmerged,
            ..Default::default()
        }
    }

    #[test]
    fn status_word_says_every_known_status_and_unknown_for_the_rest() {
        assert_eq!(status_word(Some(&RaceMemberStatus::Running)), "running");
        assert_eq!(status_word(Some(&RaceMemberStatus::Settled)), "finished");
        assert_eq!(status_word(Some(&RaceMemberStatus::Failed)), "failed");
        assert_eq!(status_word(Some(&RaceMemberStatus::Closed)), "chat closed");
        assert_eq!(status_word(Some(&RaceMemberStatus::Other("new".into()))), "unknown");
        assert_eq!(status_word(None), "unknown");
    }

    #[test]
    fn loser_state_precedes_running_over_dirty_over_unmerged_over_closed() {
        assert_eq!(loser_state(&member(Some(RaceMemberStatus::Running), Some(true), Some(2))), "still running");
        assert_eq!(loser_state(&member(Some(RaceMemberStatus::Settled), Some(true), Some(2))), "has uncommitted work");
        assert_eq!(loser_state(&member(Some(RaceMemberStatus::Settled), None, Some(1))), "1 unmerged commit");
        assert_eq!(loser_state(&member(Some(RaceMemberStatus::Settled), Some(false), Some(3))), "3 unmerged commits");
        assert_eq!(loser_state(&member(Some(RaceMemberStatus::Closed), Some(false), None)), "clean, chat closed");
        assert_eq!(loser_state(&member(Some(RaceMemberStatus::Settled), Some(false), None)), "clean");
        // A closed member that is still dirty reads its dirtiness, like the web's order.
        assert_eq!(loser_state(&member(Some(RaceMemberStatus::Closed), Some(true), None)), "has uncommitted work");
    }

    #[test]
    fn cleanup_word_says_every_reason_and_an_unknown_reason_as_itself() {
        assert_eq!(cleanup_word(None), "worktree and branch removed");
        assert_eq!(cleanup_word(Some("running")), "kept: still running");
        assert_eq!(cleanup_word(Some("uncommitted")), "kept: uncommitted work");
        assert_eq!(cleanup_word(Some("moved")), "kept: its HEAD moved off the branch");
        assert_eq!(cleanup_word(Some("unmerged")), "kept: unmerged commits");
        assert_eq!(cleanup_word(Some("branch_kept")), "worktree removed, branch kept");
        assert_eq!(cleanup_word(Some("worktree_gone")), "worktree was already gone");
        assert_eq!(cleanup_word(Some("worktree_refused")), "kept: git refused to remove it");
        assert_eq!(cleanup_word(Some("outside_project")), "kept: its worktree is outside the project");
        assert_eq!(cleanup_word(Some("future_reason")), "future_reason");
    }

    #[test]
    fn cleanup_word_matches_the_cleanup_members_the_protocol_records() {
        // The reason words are RaceCleanupMember's own, so a recorded cleanup reads back.
        let gone = RaceCleanupMember { chat_id: "8".into(), removed: true, branch_removed: true, reason: None, extra: Default::default() };
        assert_eq!(cleanup_word(gone.reason.as_deref()), "worktree and branch removed");
        let kept = RaceCleanupMember { reason: Some("uncommitted".into()), ..gone };
        assert_eq!(cleanup_word(kept.reason.as_deref()), "kept: uncommitted work");
    }

    fn race(members: Vec<RaceMember>, winner: Option<&str>) -> Race {
        Race { members, winner_chat_id: winner.map(str::to_string), ..Default::default() }
    }

    #[test]
    fn race_readout_precedes_chosen_over_working_over_awaiting_review() {
        let running = member(Some(RaceMemberStatus::Running), None, None);
        let settled = member(Some(RaceMemberStatus::Settled), None, None);
        // A winner decides first, even while another member still runs.
        assert_eq!(RaceReadout::of(&race(vec![running.clone(), settled.clone()], Some("77777777-7777-4777-8777-777777777777"))), RaceReadout::Chosen);
        assert_eq!(RaceReadout::of(&race(vec![running.clone(), settled.clone()], None)).word(), "Working");
        assert_eq!(RaceReadout::of(&race(vec![settled.clone(), member(Some(RaceMemberStatus::Failed), None, None)], None)).word(), "Awaiting review");
        // An empty member list is not running, so the race waits for review.
        assert_eq!(RaceReadout::of(&race(vec![], None)).word(), "Awaiting review");
        // A status word this client does not know yet is not running.
        assert_eq!(RaceReadout::of(&race(vec![member(Some(RaceMemberStatus::Other("new".into())), None, None)], None)).word(), "Awaiting review");
    }
}
