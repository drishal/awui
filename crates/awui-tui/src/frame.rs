//! Pure desktop frame geometry and cell-level card helpers.
//! Keeping these measurements here leaves the transcript and composer renderers untouched.
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

pub const CONTENT_WIDTH: u16 = 100;

/// A full-area chat and an inset sidebar are independent below 100 columns.
pub fn sidebar(screen: Rect, visible: bool) -> Rect {
    if !visible { return Rect::new(screen.x, screen.y, 0, screen.height); }
    if screen.width < 110 { Rect::new(screen.x, screen.y, 30.min(screen.width), screen.height) }
    else { Rect::new(screen.x, screen.y, screen.width.clamp(28, 32), screen.height) }
}

pub fn content(area: Rect) -> Rect {
    content_wide(area, awui_view::chat_width::ChatWidth::Comfortable)
}

/// Comfortable, wide, and full share a single `App`-owned width choice.
/// A pty that has not been sized yet reports zero columns: there is no column to clamp to, and the
/// old `clamp(1.0, 0.0)` panicked before the first frame. Draw nothing instead of inventing a cell.
pub fn content_wide(area: Rect, choice: awui_view::chat_width::ChatWidth) -> Rect {
    if area.width == 0 { return Rect::new(area.x, area.y, 0, area.height); }
    let width = awui_view::chat_width::atui_column(Some(choice), area.width.into()).round().clamp(1.0, area.width.into()) as u16;
    Rect::new(area.x + area.width.saturating_sub(width) / 2, area.y, width, area.height)
}

/// Cards have exact terminal corners, not an approximation with square-glyph substitutions.
pub fn card(frame: &mut Frame, area: Rect, color: Option<Color>, edge: Option<Color>, focused: bool) {
    let block = Block::default().borders(Borders::ALL).border_type(BorderType::Rounded)
        .border_style(Style::default().fg(edge.unwrap_or(Color::Reset)).add_modifier(if focused { ratatui::style::Modifier::BOLD } else { ratatui::style::Modifier::empty() }))
        .style(Style::default().bg(color.unwrap_or(Color::Reset)));
    frame.render_widget(block, area);
}

/// Borderless text still needs a real page background instead of Reset.
pub fn fill(frame: &mut Frame, area: Rect, color: Option<Color>) {
    if let Some(color) = color { frame.render_widget(Block::default().style(Style::default().bg(color)), area); }
}

pub fn hairline(frame: &mut Frame, area: Rect, color: Option<Color>) {
    frame.render_widget(Paragraph::new("─".repeat(area.width as usize)).style(Style::default().fg(color.unwrap_or(Color::Reset))), area);
}

pub fn overlay(frame: &mut Frame, area: Rect, color: Option<Color>) {
    // The page is already themed; Clear only resets cells owned by the overlay.
    frame.render_widget(Clear, area);
    fill(frame, area, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn narrow_sidebar_overlays_instead_of_taking_chat_columns() {
        let screen = Rect::new(0, 0, 90, 40);
        assert_eq!(sidebar(screen, true).width, 30);
        assert_eq!(content(screen).width, 90);
        assert_eq!(sidebar(Rect::new(0, 0, 160, 48), true).width, 32);
        assert_eq!(content(Rect::new(32, 3, 128, 32)), Rect::new(44, 3, 104, 32));
    }

    #[test]
    fn a_pty_with_no_window_size_draws_a_first_frame_instead_of_panicking() {
        // `script -q -c` starts a pty that reports 0x0 columns/rows until it is resized, and a real
        // first draw must be an empty column, never `f64::clamp(1.0, 0.0)`. Short frames keep the
        // rectangles they derive inside the screen instead of pushing content past its edges.
        let mut app = crate::shot::app(crate::shot::Scene::Plain, false).expect("fixture");
        for (cols, rows) in [(0u16, 0u16), (1, 1), (80, 0), (80, 1), (40, 2), (80, 3), (80, 9)] {
            let mut terminal = Terminal::new(TestBackend::new(cols, rows)).expect("terminal");
            terminal.draw(|frame| crate::view::draw(frame, &mut app)).expect("first frame");
            let screen = Rect::new(0, 0, cols, rows);
            let areas = crate::view::areas_for(cols, rows, true, false, 0);
            let content = areas.content(awui_view::chat_width::ChatWidth::Comfortable);
            assert!(content.right() <= screen.right() && content.bottom() <= screen.bottom(), "{cols}x{rows}: content {content:?} leaves the {screen:?} screen");
            assert!(areas.composer.right() <= screen.right() && areas.composer.bottom() <= screen.bottom(), "{cols}x{rows}: composer {:?} leaves the {screen:?} screen", areas.composer);
        }
        assert_eq!(content(Rect::new(0, 0, 0, 0)).width, 0);
    }

    #[test]
    fn cards_use_round_corners_and_hairline_edges() {
        let mut terminal = Terminal::new(TestBackend::new(10, 3)).expect("terminal");
        terminal.draw(|frame| card(frame, frame.area(), Some(Color::Rgb(1, 2, 3)), Some(Color::Rgb(4, 5, 6)), false)).expect("card");
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer.cell((0, 0)).expect("corner").symbol(), "╭");
        assert_eq!(buffer.cell((9, 0)).expect("corner").symbol(), "╮");
        assert_eq!(buffer.cell((0, 2)).expect("corner").symbol(), "╰");
        assert_eq!(buffer.cell((9, 2)).expect("corner").symbol(), "╯");
        assert_eq!(buffer.cell((5, 0)).expect("edge").symbol(), "─");
        assert_eq!(buffer.cell((5, 0)).expect("edge").style().bg, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(buffer.cell((5, 0)).expect("edge").style().fg, Some(Color::Rgb(4, 5, 6)));
    }

    #[test]
    fn full_frame_centres_the_reading_column_and_paints_the_page() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        let mut terminal = Terminal::new(TestBackend::new(160, 48)).expect("terminal");
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).expect("frame");
        let areas = crate::view::areas_for(160, 48, true, true, 0);
        assert_eq!(areas.content(awui_view::chat_width::ChatWidth::Comfortable), Rect::new(44, 3, 104, 41));
        assert!(!areas.sidebar_overlay(160));
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer.cell((159, 30)).expect("page").style().bg, app.theme.background);
        assert_eq!(buffer.cell((44, 47)).expect("composer corner").symbol(), "╰");
        assert_eq!(buffer.cell((147, 47)).expect("composer corner").symbol(), "╯");
        assert_eq!(buffer.cell((46, 44)).expect("composer face").style().bg, app.theme.surface);
        assert!(areas.sidebar_overlay(90));
        assert_eq!(crate::view::areas_for(90, 40, true, true, 0).chat.x, 0);
    }
}
