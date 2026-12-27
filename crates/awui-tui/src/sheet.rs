//! The one list every menu, picker and dialog draws: a flat raised face, a title row, an optional
//! filter, rows, and a row of keys. A focused row runs the face's whole width with its stroke at the
//! edge; labels share one column and facts end two short of the other edge, so one dialog reads like
//! the next. A menu on the input continues the input: its stroke, its text column, its right edge.
use crate::app::App;
use crate::input::Action;
use crate::text::{Cell, bold, clip, span, style, width, wrap};
use crate::theme::Role;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

pub const INNER: u16 = 64;

#[derive(Clone, Debug, Default)]
pub struct Item { pub index: usize, pub label: String, pub right: String, pub applied: bool, pub off: bool }

#[derive(Clone, Debug)]
pub enum Row { Blank, Head(String), Item(Item), Cells(Vec<Cell>) }

#[derive(Default)]
pub struct Sheet {
    pub title: String,
    pub right: String,
    /// The mark and the text being typed; the caret is drawn after it.
    pub filter: Option<(&'static str, String)>,
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    /// Shown under the rows and never scrolled away: a reason, a description, an error.
    pub notes: Vec<(String, Role)>,
    pub keys: String,
    pub keys_right: String,
    /// The first row to show when no row is selected (help).
    pub scroll: usize,
}

#[derive(Clone, Copy)]
pub enum Place { Centre, Bottom, /** Directly above this rectangle, sharing its columns. */ Above(Rect, u16) }

/// A row with its right-hand fact flush to the edge; the label gives way first.
pub fn split(label: Vec<Cell>, right: &str, role: Role, total: usize) -> Vec<Cell> {
    let right = clip(right, total.saturating_sub(12).max(total / 2));
    let room = total.saturating_sub(if right.is_empty() { 0 } else { width(&right) + 2 });
    let mut used = 0;
    let mut cells = Vec::new();
    for mut cell in label {
        let left = room - used;
        if left == 0 { break; }
        if width(&cell.text) > left { cell.text = clip(&cell.text, left); }
        used += width(&cell.text);
        cells.push(cell);
    }
    if !right.is_empty() { cells.push(span(&" ".repeat(total - used - width(&right)), Role::Muted)); cells.push(span(&right, role)); }
    cells
}

fn plain(app: &App, cells: &[Cell]) -> Line<'static> { crate::view::line(&app.theme, cells) }

/// Draw `sheet` and give each row its click. The dialog keeps its top edge while a filter shortens it.
pub fn draw(frame: &mut Frame, app: &App, sheet: &Sheet, place: Place) {
    let screen = frame.area();
    let outer_width = match place { Place::Above(area, _) => area.width, _ => (INNER + 4).min(screen.width.saturating_sub(4)) };
    if outer_width < 12 || screen.height < 5 { return; }
    let text = outer_width.saturating_sub(if matches!(place, Place::Above(..)) { 3 } else { 7 }) as usize;
    let notes = sheet.notes.iter().flat_map(|(note, role)| wrap(&[span(note, *role)], text)).collect::<Vec<_>>();
    let inline = matches!(place, Place::Above(..));
    let chrome = 1 + u16::from(sheet.filter.is_some()) + u16::from(!sheet.keys.is_empty() || !sheet.keys_right.is_empty()) + if inline { 0 } else { 2 };
    let limit = match place { Place::Above(area, most) => (area.y.saturating_sub(screen.y)).min(most + chrome), _ => screen.height.saturating_sub(4).max(5) };
    let body = sheet.rows.len() as u16 + notes.len() as u16;
    // Air around the rows is the first thing a short screen gives up. A list that filters is meant to be typed into,
    // so it scrolls sooner than it crowds its field.
    let least = if sheet.filter.is_some() { body.min(10 + notes.len() as u16) } else { body };
    let lead = u16::from(sheet.filter.is_some());
    let air = [2 + lead, 2].into_iter().find(|air| !inline && least + chrome + air <= limit).unwrap_or(0);
    let height = (body + chrome + air).min(limit);
    let area = match place {
        Place::Centre => { let tallest = limit.min(28).max(height); Rect::new(screen.x + (screen.width - outer_width) / 2, screen.y + (screen.height.saturating_sub(tallest)) / 2, outer_width, height) }
        Place::Bottom => Rect::new(screen.x + (screen.width - outer_width) / 2, screen.bottom().saturating_sub(height + 1), outer_width, height),
        Place::Above(area, _) => Rect::new(area.x, area.y.saturating_sub(height), outer_width, height),
    }.intersection(screen);
    if !inline {
        crate::frame::dim(frame, &app.theme);
        app.hits.borrow_mut().push((screen, Action::CloseOverlay));
    }
    crate::frame::overlay(frame, area, app.theme.raised);
    app.hits.borrow_mut().push((area, Action::None));
    if inline {
        crate::frame::fill(frame, Rect { width: 1, ..area }, app.theme.background);
        for y in area.y..area.bottom() { frame.render_widget(Paragraph::new("┃").style(style(&app.theme, Role::SurfaceBorder, false)), Rect::new(area.x, y, 1, 1)); }
    }
    let left = area.x + if inline { 2 } else { 5 };
    let total = text;
    let text_at = |y: u16| Rect::new(left, y, total as u16, 1);
    let mut y = area.y + u16::from(!inline);
    let bottom = area.bottom().saturating_sub(u16::from(!inline));
    let put = |frame: &mut Frame, y: u16, cells: Vec<Cell>| if y < bottom { frame.render_widget(Paragraph::new(plain(app, &cells)), text_at(y)); };
    put(frame, y, split(vec![bold(&sheet.title, Role::Text)], &sheet.right, Role::Muted, total));
    y += 1 + u16::from(air > 2);
    if let Some((mark, query)) = &sheet.filter {
        let shown = if width(query) + 3 > total { format!("…{}", query.chars().rev().take(total.saturating_sub(4)).collect::<Vec<_>>().into_iter().rev().collect::<String>()) } else { query.clone() };
        put(frame, y, if *mark == "/" && query.is_empty() { vec![span("/ Filter", Role::Muted)] } else { vec![span(&format!("{mark} "), Role::Accent), span(&shown, Role::Text)] });
        if y < bottom && !(*mark == "/" && query.is_empty()) { frame.set_cursor_position((left + 2 + width(&shown) as u16, y)); }
        y += 1;
    }
    y += u16::from(air > 0);
    let keys = u16::from(!sheet.keys.is_empty() || !sheet.keys_right.is_empty());
    let list = bottom.saturating_sub(y + notes.len() as u16 + keys + u16::from(air > 0)) as usize;
    let at = sheet.selected.and_then(|selected| sheet.rows.iter().position(|row| matches!(row, Row::Item(item) if item.index == selected)));
    // The first row's heading stays with it; otherwise the choice scrolls into view with one row of context.
    let last = sheet.rows.len().saturating_sub(list);
    let start = at.map_or(sheet.scroll, |at| if at + 1 < list { 0 } else { (at + 2).saturating_sub(list) }).min(last);
    for row in sheet.rows.iter().skip(start).take(list) {
        match row {
            Row::Blank => {}
            Row::Head(text) => put(frame, y, vec![span(text, Role::Muted)]),
            Row::Cells(cells) => put(frame, y, cells.clone()),
            Row::Item(item) => {
                let focused = sheet.selected == Some(item.index);
                let role = if item.off { Role::Muted } else { Role::Text };
                put(frame, y, split(vec![if focused { bold(&item.label, role) } else { span(&item.label, role) }], &item.right, Role::Muted, total));
                if item.applied { frame.render_widget(Paragraph::new("●").style(style(&app.theme, Role::Accent, false)), Rect::new(left - 2, y, 1, 1)); }
                if focused {
                    let label = Rect::new(left, y, (width(&item.label) as u16).min(total as u16), 1);
                    let edge = Rect { width: 1, ..Rect::new(area.x, y, area.width, 1) };
                    crate::frame::focus(frame, &app.theme, Rect::new(area.x, y, area.width, 1), label);
                    if inline { crate::frame::fill(frame, edge, app.theme.background); frame.render_widget(Paragraph::new("┃").style(style(&app.theme, Role::Accent, false)), edge); }
                }
                app.hits.borrow_mut().push((Rect::new(area.x, y, area.width, 1), Action::PickRow(item.index)));
            }
        }
        y += 1;
    }
    for note in notes { put(frame, y, note); y += 1; }
    if keys > 0 { put(frame, bottom.saturating_sub(1), split(hints(&sheet.keys), &sheet.keys_right, Role::Muted, total)); }
}

/// `Enter run   Esc close` with each key in text ink and its meaning muted. Three spaces separate pairs.
pub fn hints(text: &str) -> Vec<Cell> {
    let mut cells = Vec::new();
    for (index, pair) in text.split("   ").enumerate() {
        if index > 0 { cells.push(span("   ", Role::Muted)); }
        // `C-x n new` and `[ ] file` name two keys: a prefix takes a single character after it along.
        let prefix = ["C-x ", "SPC ", "[ ", "{ "].iter().find(|prefix| pair.strip_prefix(**prefix).is_some_and(|rest| rest.split(' ').next().is_some_and(|word| word.chars().count() == 1))).map_or(0, |prefix| prefix.len());
        match pair[prefix..].split_once(' ').map(|(key, words)| (&pair[..prefix + key.len()], words)) {
            Some((key, words)) => { cells.push(span(key, Role::Text)); cells.push(span(&format!(" {words}"), Role::Muted)); }
            None => cells.push(span(pair, Role::Text)),
        }
    }
    cells
}

/// Emphasis a reduced palette can draw when there is no face to fill.
pub fn reversed() -> Modifier { Modifier::REVERSED | Modifier::BOLD }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_marks_the_whole_key() {
        let keys = |text: &str| hints(text).into_iter().filter(|cell| cell.role == Role::Text).map(|cell| cell.text).collect::<Vec<_>>();
        assert_eq!(keys("C-x n new   [ ] file   Enter run   SPC actions   ?"), ["C-x n", "[ ]", "Enter", "SPC", "?"]);
    }

    #[test]
    fn a_right_fact_is_flush_and_a_long_label_gives_way() {
        let text = |cells: &[Cell]| cells.iter().map(|cell| cell.text.as_str()).collect::<String>();
        let row = split(vec![span("New chat", Role::Text)], "C-x n", Role::Muted, 40);
        assert_eq!((width(&text(&row)), text(&row).ends_with("C-x n")), (40, true));
        let row = split(vec![span(&"long ".repeat(20), Role::Text)], "C-x n", Role::Muted, 40);
        assert_eq!(width(&text(&row)), 40);
        assert!(text(&row).contains("…  C-x n"), "{}", text(&row));
    }
}
