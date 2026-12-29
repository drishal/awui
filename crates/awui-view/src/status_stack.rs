//! The status stack's group defaults (`StatusStack.tsx`'s `Group` and `TodoTree.tsx`'s `Phase`),
//! pure: what a group does until the person picks one. A phone's dock is a shelf — every card
//! starts shut on its head. On a desk, Background opens, and Todos and the Work recap open only
//! while the chat works (a settled chat's head count says all it needs). A todo phase follows its
//! work the same way: open while any of it is left, folded once it is all done.

/// One stack group whose default openness the web decides by width and work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackGroup {
    /// Running and just-finished background jobs, as full cards.
    Background,
    /// The newest turn's evidence rows.
    Recap,
    /// The agent's checklist, as a phase tree.
    Todos,
}

/// The state a group takes until picked: shut on a phone; on a desk, Background open, and the
/// Recap and Todos open only while the chat is working.
pub fn group_default_open(group: StackGroup, phone: bool, working: bool) -> bool {
    if phone {
        return false;
    }
    match group {
        StackGroup::Background => true,
        StackGroup::Recap | StackGroup::Todos => working,
    }
}

/// A todo phase's state until picked: open while any of it is left, folded once all is done.
pub fn phase_default_open(done: usize, total: usize) -> bool {
    done < total
}

/// The heading of the jobs shown now and its count: what still runs, and beside it any that just ended
/// (`jobsHead`). The ones long over are "Finished jobs".
pub fn jobs_head(running: usize, shown: usize) -> (&'static str, String) {
    let ended = shown.saturating_sub(running);
    match (running, ended) {
        (0, _) => ("Just finished", ended.to_string()),
        (_, 0) => ("Running jobs", running.to_string()),
        _ => ("Running jobs", format!("{running} · {ended} ended")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_shelf_starts_every_group_shut() {
        for group in [StackGroup::Background, StackGroup::Recap, StackGroup::Todos] {
            assert!(!group_default_open(group, true, true), "{group:?}");
            assert!(!group_default_open(group, true, false), "{group:?}");
        }
    }

    #[test]
    fn on_a_desk_background_opens_and_work_decides_the_rest() {
        assert!(group_default_open(StackGroup::Background, false, false));
        assert!(group_default_open(StackGroup::Background, false, true));
        assert!(!group_default_open(StackGroup::Recap, false, false));
        assert!(group_default_open(StackGroup::Recap, false, true));
        assert!(!group_default_open(StackGroup::Todos, false, false));
        assert!(group_default_open(StackGroup::Todos, false, true));
    }

    #[test]
    fn a_phase_folds_itself_away_only_when_finished() {
        assert!(phase_default_open(0, 3));
        assert!(phase_default_open(2, 3));
        assert!(!phase_default_open(3, 3));
        assert!(!phase_default_open(0, 0));
    }

    #[test]
    fn the_jobs_head_says_what_runs_and_what_just_ended() {
        assert_eq!(jobs_head(2, 2), ("Running jobs", "2".to_string()));
        assert_eq!(jobs_head(1, 3), ("Running jobs", "1 · 2 ended".to_string()));
        assert_eq!(jobs_head(0, 1), ("Just finished", "1".to_string()));
    }
}
