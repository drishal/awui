//! The frame's geometry and flat paint helpers. One band holds the transcript, dock and input:
//! column 1 is the focus stroke, 2 the mark, 4 onward text, and the last column the map.
use crate::theme::Theme;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Clear, Paragraph};

/// The sidebar with its divider, and the width from which it stands beside the chat instead of over it.
pub const SIDEBAR: u16 = 32;
pub const WIDE: u16 = 110;
/// The band's columns that are not text: stroke, mark and gap on the left, air and the map on the right.
pub const MARGIN: u16 = 5;

pub fn sidebar_width(width: u16) -> u16 { SIDEBAR.min(width) }

pub fn sidebar(screen: Rect, visible: bool) -> Rect { Rect::new(screen.x, screen.y, if visible { sidebar_width(screen.width) } else { 0 }, screen.height) }

/// Comfortable, wide, and full share a single `App`-owned width choice.
/// A pty that has not been sized yet reports zero columns: there is no column to clamp to.
pub fn band(area: Rect, choice: awui_view::chat_width::ChatWidth) -> Rect {
    if area.width == 0 { return Rect::new(area.x, area.y, 0, area.height); }
    let width = awui_view::chat_width::atui_column(Some(choice), area.width.into()).round().clamp(1.0, area.width.into()) as u16;
    Rect::new(area.x + (area.width - width) / 2, area.y, width, area.height)
}

/// The band's text columns.
pub fn text(band: Rect) -> Rect { Rect::new(band.x + 3.min(band.width), band.y, band.width.saturating_sub(MARGIN), band.height) }
/// The band's filled columns: mark through air, never the stroke or the map.
pub fn face(band: Rect) -> Rect { Rect::new(band.x + 1.min(band.width), band.y, band.width.saturating_sub(2), band.height) }

/// The face beside a card's stroke, which stands on the page.
pub fn paper(band: Rect) -> Rect { let face = face(band); Rect { x: face.x + 1.min(face.width), width: face.width.saturating_sub(1), ..face } }

/// The half row a card ends on: air under its last words without a whole row of it.
pub fn foot(frame: &mut Frame, area: Rect, color: Option<Color>) {
    if let Some(color) = color { frame.render_widget(Paragraph::new("▀".repeat(area.width as usize)).style(Style::default().fg(color)), area.intersection(frame.area())); }
}

/// Borderless text still needs a real page background instead of Reset.
pub fn fill(frame: &mut Frame, area: Rect, color: Option<Color>) {
    if let Some(color) = color { frame.render_widget(Block::default().style(Style::default().bg(color)), area.intersection(frame.area())); }
}

pub fn overlay(frame: &mut Frame, area: Rect, color: Option<Color>) {
    let area = area.intersection(frame.area());
    frame.render_widget(Clear, area);
    fill(frame, area, color);
}

/// The input's and a request's face: a thin stroke on the page, then the raised columns beside it.
/// `foot` rows at the end are half as tall, so the last words have air under them without a whole row of it.
pub fn card(frame: &mut Frame, theme: &Theme, area: Rect, foot: u16, stroke: [&str; 2], role: crate::theme::Role) {
    let area = area.intersection(frame.area());
    let (face, inner) = (face(area), area.bottom() - foot.min(area.height));
    let paper = self::paper(area);
    fill(frame, Rect { height: inner - area.y, ..paper }, theme.raised);
    for y in area.y..area.bottom() {
        if y >= inner { self::foot(frame, Rect { y, height: 1, ..paper }, theme.raised); }
        frame.render_widget(Paragraph::new(stroke[usize::from(y >= inner)]).style(crate::text::style(theme, role, false)), Rect::new(face.x, y, 1.min(face.width), 1));
    }
}

/// Mark the focused row: a stroke in its first column and a face, or a reversed label where no face can be drawn.
pub fn focus(frame: &mut Frame, theme: &Theme, row: Rect, label: Rect) {
    let row = row.intersection(frame.area());
    if row.is_empty() { return; }
    fill(frame, row, theme.focused);
    if theme.focused.is_none() { let label = label.intersection(frame.area()); frame.buffer_mut().set_style(label, Style::default().add_modifier(crate::sheet::reversed())); }
    if let Some(cell) = frame.buffer_mut().cell_mut((row.x, row.y)) { cell.set_symbol("▎").set_style(crate::text::style(theme, crate::theme::Role::Accent, true)); }
}

/// Quiet the page under a dialog. Without true colour the dialog's own cleared rectangle has to do.
pub fn dim(frame: &mut Frame, theme: &Theme) {
    let Some(ink) = theme.behind else { return };
    let area = frame.area();
    // A block glyph is a surface painted in the text colour (the input's half row, a picture in blocks): dimmed text ink would light it up.
    for cell in &mut frame.buffer_mut().content { if matches!(cell.symbol(), "▀" | "▄" | "█") { cell.set_symbol(" "); } }
    frame.buffer_mut().set_style(area, Style::default().fg(ink).bg(theme.background.unwrap_or(Color::Reset)).remove_modifier(Modifier::all()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::chat_width::ChatWidth;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn the_band_is_centred_and_a_narrow_sidebar_is_a_drawer() {
        assert_eq!(band(Rect::new(32, 0, 128, 45), ChatWidth::Comfortable), Rect::new(44, 0, 104, 45));
        assert_eq!(text(Rect::new(44, 0, 104, 45)), Rect::new(47, 0, 99, 45));
        assert_eq!(band(Rect::new(0, 0, 80, 24), ChatWidth::Full).width, 80);
        assert_eq!(sidebar(Rect::new(0, 0, 90, 40), true).width, 32);
        assert_eq!(band(Rect::new(0, 0, 0, 0), ChatWidth::Comfortable).width, 0);
    }

    #[test]
    fn a_dialog_leaves_no_bright_surface_behind_it() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        let mut terminal = Terminal::new(TestBackend::new(110, 30)).unwrap();
        let foot = |terminal: &Terminal<TestBackend>| terminal.backend().buffer().content().iter().filter(|cell| cell.symbol() == "▀").count();
        terminal.draw(|frame| crate::view::draw(frame, &mut app)).unwrap();
        assert!(foot(&terminal) > 0, "the input has its half row");
        terminal.draw(|frame| { crate::view::draw(frame, &mut app); dim(frame, &app.theme); }).unwrap();
        assert_eq!(foot(&terminal), 0);
    }

    #[test]
    fn every_size_draws_inside_the_screen() {
        // `script -q -c` starts a pty that reports 0x0 until it is resized, and a real first draw must not panic.
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        for (cols, rows) in [(0u16, 0u16), (1, 1), (80, 0), (80, 1), (5, 3), (40, 2), (80, 3), (80, 9), (20, 12), (109, 30), (110, 30), (80, 24), (160, 45), (300, 80)] {
            for overlay in 0..4 {
                app.palette = None; app.leader = false; app.show_help = false;
                match overlay { 1 => crate::palette::open(&mut app), 2 => app.leader = true, 3 => app.show_help = true, _ => {} }
                let mut terminal = Terminal::new(TestBackend::new(cols, rows)).expect("terminal");
                terminal.draw(|frame| crate::view::draw(frame, &mut app)).expect("frame");
            }
        }
    }
}
