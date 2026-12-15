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

/// The Background head's meta word: how many run, or that they finished.
pub fn background_meta(running: usize) -> String {
    if running > 0 {
        format!("{} running", running)
    } else {
        "finished".to_string()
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
    fn the_background_meta_counts_running_or_says_finished() {
        assert_eq!(background_meta(2), "2 running");
        assert_eq!(background_meta(1), "1 running");
        assert_eq!(background_meta(0), "finished");
    }
}
