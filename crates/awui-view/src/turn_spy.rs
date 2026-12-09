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
    if turns.len() < MIN_PROMPTS { return None; }
    let top = scroller_top + READ_OFFSET;
    let mut current: Option<&str> = None;
    for (id, turn_top) in turns {
        if *turn_top <= top { current = Some(id.as_ref()); }
    }
    Some(current.unwrap_or_else(|| turns[0].0.as_ref()).to_string())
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
}
