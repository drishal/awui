//! The transcript's right-hand gutter. One tick per turn describes its outcome,
//! while a quiet track shows which stretch is on screen. Geometry comes from
//! the drawn transcript, so wrapped Markdown and opened calls affect it too.
use awui_view::model::Turn;
use awui_view::turns::{ChatItem, TurnEnding};
use crate::transcript::Visible;
use crate::theme::Role;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone { Live, Failed, Edited, Rendered, #[default] Plain }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell { pub tone: Option<Tone>, pub in_view: bool }

/// A turn's visible outcome, in the same precedence as src/atui/minimap.ts.
pub fn tone(turn: &Turn, source: Option<&awui_view::turns::Turn>) -> Tone {
    if turn.running { return Tone::Live; }
    let failed = source.is_some_and(|source| {
        !source.errors.is_empty()
            || matches!(&source.ending, Some(TurnEnding::Error { .. }))
            || source.process.iter().any(|item| matches!(item, ChatItem::Assistant(answer) if answer.error.as_deref().is_some_and(|error| error != "Stopped")))
    }) || turn.process.as_ref().is_some_and(|process| process.failed() > 0);
    if failed { Tone::Failed }
    else if !turn.files.is_empty() { Tone::Edited }
    else if source.is_some_and(|source| !source.renders.is_empty()) { Tone::Rendered }
    else { Tone::Plain }
}

/// Map turn starts and the visible stretch onto `rows` terminal cells.
/// A later turn wins when two starts share a cell; short turns never disappear.
pub fn cells(tops: &[(usize, Tone)], content_height: usize, view_top: usize, view_height: usize, rows: usize) -> Vec<Cell> {
    let total = content_height.max(view_height).max(1);
    let in_view = |index: usize| { let from = index * total; let to = (index + 1) * total; to > view_top.saturating_mul(rows) && from < view_top.saturating_add(view_height).saturating_mul(rows) };
    let mut cells = (0..rows).map(|index| Cell { tone: None, in_view: in_view(index) }).collect::<Vec<_>>();
    for (top, tone) in tops {
        let Some(cell) = cells.get_mut((*top * rows / total).min(rows.saturating_sub(1))) else { continue };
        cell.tone = Some(*tone);
    }
    cells
}

/// A centred scroll target for a click, bounded to an actual scroll range.
pub fn row_to_scroll(row: usize, rows: usize, content_height: usize, view_height: usize) -> u16 {
    let point = ((row as f64 + 0.5) / rows.max(1) as f64) * content_height as f64;
    let scroll = (point - view_height as f64 / 2.0).round() as i64;
    scroll.clamp(0, content_height.saturating_sub(view_height) as i64) as u16
}


/// Every visible row knows its turn, including a turn with no process or answer.
fn starts(lines: &[Visible], count: usize) -> Vec<usize> {
    let mut starts = vec![0; count];
    if count == 0 { return starts; }
    let mut seen = vec![false; count];
    for (at, line) in lines.iter().enumerate() {
        if let Some(turn) = line.turn_index.filter(|turn| *turn < count) && !seen[turn] {
            starts[turn] = at;
            seen[turn] = true;
        }
    }
    starts
}

/// Colour is information: live accent, failure, edits, then quiet conversation.
pub fn role(tone: Tone) -> Role { match tone { Tone::Live => Role::Accent, Tone::Failed => Role::Danger, Tone::Edited => Role::Ok, Tone::Rendered => Role::Thinking, Tone::Plain => Role::Text } }

fn mark(tone: Tone) -> &'static str { match tone { Tone::Live => "*", Tone::Failed => "!", Tone::Edited => "+", Tone::Rendered => "o", Tone::Plain => " " } }

/// Draw the gutter beside the same paragraph rows that `view` scrolled.
pub fn draw(app: &crate::app::App, lines: &[Visible], area: ratatui::layout::Rect, top: u16) -> Vec<ratatui::text::Line<'static>> {
    let Some(folded) = &app.folded else { return Vec::new() };
    // Nothing scrolls, so there is nothing to map.
    if lines.len() <= area.height as usize { return Vec::new(); }
    let tones = folded.turns.iter().enumerate().map(|(at, turn)| tone(turn, folded.source.get(at))).collect::<Vec<_>>();
    let tops = starts(lines, tones.len()).into_iter().zip(tones).collect::<Vec<_>>();
    let cells = cells(&tops, lines.len(), top as usize, area.height as usize, area.height as usize);
    cells.into_iter().map(|cell| {
        let (mark, role) = match cell.tone { Some(tone) if tone != Tone::Plain => (mark(tone), role(tone)), _ => (if cell.in_view { "│" } else { " " }, Role::Muted) };
        ratatui::text::Line::from(ratatui::text::Span::styled(mark, crate::text::style(&app.theme, role, false)))
    }).collect()
}

/// Whether a mouse click is on the scrollbar column (one left of the border).
/// Whether a click is on the borderless gutter's final column, and in its rows.
pub fn hit(area: ratatui::layout::Rect, column: u16, row: u16) -> bool {
    area.width > 0 && area.height > 0 && column == area.right() - 1 && row >= area.y && row < area.bottom()
}

/// A click jumps on the same scale as the visible gutter and stops following output.
pub fn jump(app: &mut crate::app::App, area: ratatui::layout::Rect, row: u16) {
    let width = crate::frame::text(area).width as usize;
    let height = area.height as usize;
    let content = app.transcript(width).len();
    app.follow = false;
    app.scroll = row_to_scroll(row.saturating_sub(area.y) as usize, height, content, height);
}

#[cfg(test)]
mod geometry_tests {
    #[test]
    fn gutter_hit_and_jump_share_the_borderless_content_rectangle() {
        let area = ratatui::layout::Rect::new(44, 2, 104, 39);
        assert!(crate::minimap::hit(area, area.right() - 1, area.y));
        assert!(!crate::minimap::hit(area, area.right() - 2, area.y));
        assert!(!crate::minimap::hit(area, area.right() - 1, area.y - 1));
        assert!(!crate::minimap::hit(area, area.right() - 1, area.bottom()));
        assert!(!crate::minimap::hit(ratatui::layout::Rect::new(0, 0, 0, 0), 0, 0));
        assert!(!crate::minimap::hit(ratatui::layout::Rect::new(0, 0, 0, 1), 0, 0));
        assert!(!crate::minimap::hit(ratatui::layout::Rect::new(0, 0, 1, 0), 0, 0));
        assert!(!crate::minimap::hit(ratatui::layout::Rect::new(1, 1, 1, 1), 0, 0));
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        crate::minimap::jump(&mut app, area, area.bottom());
        assert!(!app.follow);
        assert!(app.scroll <= app.transcript(crate::frame::text(area).width as usize).len().saturating_sub(area.height as usize) as u16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_ticks_and_the_visible_stretch_follow_the_typescript_gutter() {
        let actual = cells(&[(0, Tone::Plain), (50, Tone::Edited), (90, Tone::Failed)], 100, 40, 20, 10);
        assert_eq!(actual.iter().map(|cell| cell.tone).collect::<Vec<_>>(), [Some(Tone::Plain), None, None, None, None, Some(Tone::Edited), None, None, None, Some(Tone::Failed)]);
        assert_eq!(actual.iter().map(|cell| cell.in_view).collect::<Vec<_>>(), [false, false, false, false, true, true, false, false, false, false]);
        assert_eq!(row_to_scroll(0, 10, 100, 20), 0);
        assert_eq!(row_to_scroll(9, 10, 100, 20), 80);
        assert_eq!(row_to_scroll(5, 10, 100, 20), 45);
        let short = cells(&[(2, Tone::Live), (3, Tone::Failed)], 4, 0, 2, 1);
        assert_eq!(short, [Cell { tone: Some(Tone::Failed), in_view: true }]);
        assert!(cells(&[], 0, 0, 0, 0).is_empty());
    }

    #[test]
    fn failed_turns_take_precedence_over_their_edits() {
        let folded = awui_view::fold::fold(&serde_json::json!({"status":"idle", "items":[{"kind":"user","id":"u","text":"run"},
            {"kind":"tool","id":"e","name":"edit","category":"edit","args":"{\"path\":\"src/a.rs\"}","paths":["src/a.rs"],"status":"error","output":"can't edit"}]}));
        assert_eq!(tone(&folded.turns[0], folded.source.first()), Tone::Failed);
        let mut turn = folded.turns[0].clone();
        turn.running = true;
        assert_eq!(tone(&turn, folded.source.first()), Tone::Live);
        let answer = awui_view::fold::fold(&serde_json::json!({"status":"idle", "items":[{"kind":"user","id":"u","text":"run"},{"kind":"assistant","id":"a","text":"failed","error":"failed"}]}));
        assert_eq!(tone(&turn, answer.source.first()), Tone::Live);
        turn.running = false;
        assert_eq!(tone(&turn, answer.source.first()), Tone::Failed);
        assert_eq!(tone(&turn, None), Tone::Failed);
        let edited = Turn { process: None, files: vec![awui_view::model::FileChange { dir: "src/".into(), name: "a.rs".into(), added: 1, removed: 0 }], ..turn };
        assert_eq!(tone(&edited, None), Tone::Edited);
    }

    #[test]
    fn turn_starts_keep_the_first_visible_row_and_missing_turns_at_zero() {
        let mut first = Visible::default();
        first.turn_index = Some(1);
        let mut second = Visible::default();
        second.turn_index = Some(3);
        let lines = vec![Visible::default(), first, Visible::default(), second];
        assert_eq!(starts(&lines, 5), vec![0, 1, 0, 3, 0]);
        assert_eq!(starts(&[], 3), vec![0, 0, 0]);
        assert!(starts(&lines, 0).is_empty());
    }
}
