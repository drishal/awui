//! Which prompt turn the transcript's viewport is showing (`src/web/turn-spy.ts`): both readers of it —
//! the tick rail and the chapters card in the Active work panel — name the same chapter.
//! The TS module's `useActiveTurn` is a React hook that owns the scroll listener and reads the DOM;
//! that part is DOM-bound and not ported. This is its pure decision: the turn at the top of the reading
//! area from the measured tops, which a native host feeds from its own layout.

/// Short chats have no chapter UI: three prompts is the threshold the list and the rail share.
pub const MIN_PROMPTS: usize = 3;
/// A turn counts as current once its top has crossed this much of the scroller's own top edge.
pub const READ_OFFSET: f64 = 80.0;

/// The id of the prompt turn at the top of the reading area, or `None` for a short chat.
/// `turns` is the prompted turns in transcript order as `(id, top)` pairs: each turn's own
/// `getBoundingClientRect().top`, measured against the same viewport as `scroller_top`.
/// The last turn whose top has crossed `scroller_top + READ_OFFSET` is current; before any has
/// crossed, the first turn is current.
pub fn active_turn(scroller_top: f64, turns: &[(impl AsRef<str>, f64)]) -> Option<String> {
    if turns.len() < MIN_PROMPTS {
        return None;
    }
    let tops: Vec<Option<f64>> = turns.iter().map(|(_, top)| Some(*top)).collect();
    turns.get(active_turn_in(scroller_top, 0, &tops)).map(|(id, _)| id.as_ref().to_string())
}

/// [`active_turn`] of a list that draws only the rows in its window: `tops` are the turns with a row on screen, the
/// first of them at `first`, and `None` is a prompt that has left the window above its own answer. The place in the
/// whole list.
pub fn active_turn_in(scroller_top: f64, first: usize, tops: &[Option<f64>]) -> usize {
    let limit = scroller_top + READ_OFFSET;
    // The web's rule: the LAST one whose top has crossed the limit, even when the tops are not in order.
    match tops.iter().rposition(|top| top.is_some_and(|top| top <= limit)) {
        Some(at) => first + at,
        None if tops.first().is_some_and(Option::is_none) => first,
        // Nothing on screen has crossed yet, so the turn before it is still the one being read.
        None => first.saturating_sub(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turns(tops: &[f64]) -> Vec<(String, f64)> {
        tops.iter().enumerate().map(|(i, top)| (format!("turn-{}", i + 1), *top)).collect()
    }

    #[test]
    fn short_chats_have_no_chapter() {
        assert_eq!(active_turn(0.0, &turns(&[])), None);
        assert_eq!(active_turn(0.0, &turns(&[100.0, 200.0])), None);
        assert!(active_turn(0.0, &turns(&[100.0, 200.0, 300.0])).is_some());
    }

    #[test]
    fn before_any_turn_crosses_the_offset_the_first_is_current() {
        assert_eq!(active_turn(0.0, &turns(&[100.0, 200.0, 300.0])), Some("turn-1".into()));
        assert_eq!(active_turn(0.0, &turns(&[81.0, 200.0, 300.0])), Some("turn-1".into()));
    }

    #[test]
    fn the_last_turn_past_the_offset_is_current() {
        let list = turns(&[0.0, 200.0, 400.0, 600.0]);
        assert_eq!(active_turn(0.0, &list), Some("turn-1".into()));
        assert_eq!(active_turn(120.0, &list), Some("turn-2".into()));
        assert_eq!(active_turn(320.0, &list), Some("turn-3".into()));
        assert_eq!(active_turn(10_000.0, &list), Some("turn-4".into()));
    }

    #[test]
    fn a_turn_exactly_at_the_offset_counts_as_current() {
        // top <= scroller_top + 80 is inclusive.
        assert_eq!(active_turn(0.0, &turns(&[80.0, 200.0, 300.0])), Some("turn-1".into()));
        assert_eq!(active_turn(0.0, &turns(&[-1.0, 80.0, 300.0])), Some("turn-2".into()));
    }

    #[test]
    fn a_window_of_turns_is_read_by_its_place_in_the_chat() {
        // The end of the chat: the last turn is on screen but has not crossed, so the one before it is current.
        assert_eq!(active_turn_in(0.0, 2, &[Some(122.4)]), 1);
        // The middle: turns 40 to 42 are on screen and the second has not crossed yet.
        assert_eq!(active_turn_in(0.0, 40, &[Some(-40.0), Some(300.0), Some(500.0)]), 40);
        // A long answer whose prompt has left the window is still the one being read.
        assert_eq!(active_turn_in(0.0, 7, &[None, Some(300.0)]), 7);
        assert_eq!(active_turn_in(0.0, 7, &[None, Some(60.0)]), 8);
        // Nothing on screen yet, and the first turn below the edge: the chat's start.
        assert_eq!(active_turn_in(0.0, 0, &[]), 0);
        assert_eq!(active_turn_in(0.0, 0, &[Some(200.0)]), 0);
    }

    #[test]
    fn measured_tops_need_not_be_monotonic_the_last_one_past_the_offset_wins() {
        // The golden's own cases: the scan runs over every turn, so a turn whose top sits above the limit does not end
        // it for the turns after it.
        let mixed = vec![("a".to_string(), 100.0), ("b".to_string(), 50.0), ("c".to_string(), 90.0)];
        assert_eq!(active_turn(0.0, &mixed), Some("b".into()));
        assert_eq!(active_turn(100.5, &[("a".to_string(), 180.4), ("b".to_string(), 180.5), ("c".to_string(), 180.6)]), Some("b".into()));
        // The same rule holds for a window's own rows.
        assert_eq!(active_turn_in(0.0, 1, &[Some(100.0), Some(50.0), Some(90.0)]), 2);
    }
}
