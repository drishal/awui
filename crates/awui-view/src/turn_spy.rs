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
    let measured: Vec<(&str, Option<f64>)> = turns.iter().map(|(id, top)| (id.as_ref(), Some(*top))).collect();
    active_turn_of(scroller_top, &measured)
}

/// [`active_turn`] when some turns have no measured box, as a virtual transcript's do: a native list builds only
/// the rows in its window, so an unbuilt turn before the first built one sits above the view and one after the
/// last built one sits below it. Both sides are read from the order alone, so the current turn is still found
/// without laying out a 2 000-turn chat.
pub fn active_turn_of(scroller_top: f64, turns: &[(impl AsRef<str>, Option<f64>)]) -> Option<String> {
    if turns.len() < MIN_PROMPTS { return None; }
    let limit = scroller_top + READ_OFFSET;
    // Built rows are one contiguous window. Every turn before its first row is above the view, so the first turn
    // stands when nothing is built yet and the turn just above the window stands until a built row crosses the offset.
    let Some(first) = turns.iter().position(|(_, top)| top.is_some()) else { return Some(turns[0].0.as_ref().to_string()) };
    let mut current = first.saturating_sub(1);
    for (index, (_, top)) in turns.iter().enumerate().skip(first) {
        match top {
            // A built row the viewport has reached is the newest candidate; one below it ends the search, since
            // every later row is further down and an unbuilt one after the window is below the view too.
            Some(top) if *top <= limit => current = index,
            _ => break,
        }
    }
    Some(turns[current].0.as_ref().to_string())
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

    /// `(id, top)` with `None` for a row a virtual list has not built, as the native window reports them.
    fn window(rows: &[(&str, Option<f64>)]) -> Vec<(String, Option<f64>)> {
        rows.iter().map(|(id, top)| ((*id).to_string(), *top)).collect()
    }

    #[test]
    fn a_virtual_window_reads_its_unbuilt_neighbours_by_position() {
        // The window opens at the end of the chat: the earlier turns are above the view, the drawn last turn is the
        // current one even though its own prompt is not at the top edge.
        assert_eq!(
            active_turn_of(81.0, &window(&[("u0", None), ("u1", None), ("u2", Some(122.4))])),
            Some("u2".into())
        );
        // Scrolled into the middle: the unbuilt tail is below the view and must not be mistaken for the reading point.
        assert_eq!(
            active_turn_of(0.0, &window(&[("u0", None), ("u1", Some(-40.0)), ("u2", Some(300.0)), ("u3", None), ("u4", None)])),
            Some("u1".into())
        );
        // A window whose first built row is below the reading offset still leaves the turn above it current.
        assert_eq!(
            active_turn_of(0.0, &window(&[("u0", None), ("u1", Some(200.0)), ("u2", Some(500.0))])),
            Some("u0".into())
        );
        // No built row at all: nothing has crossed, so the first turn stands, as the measured-only rule says.
        assert_eq!(active_turn_of(0.0, &window(&[("u0", None), ("u1", None), ("u2", None)])), Some("u0".into()));
        // And a short chat still has no chapter UI.
        assert_eq!(active_turn_of(0.0, &window(&[("u0", Some(0.0)), ("u1", None)])), None);
    }
}
