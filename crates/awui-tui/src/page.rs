//! One full-size work surface: a title row, rows, and a row of keys on the band's own columns
//! (stroke 1, mark 2, text from 4). Review, Git, GitHub, Info, the board and the rest say what is in
//! their rows; where a row sits, what stays in view and what a click picks is decided here once.
use crate::app::{App, PaneKey};
use crate::config::Draft;
use crate::input::Action;
use crate::text::{Cell, bold, span, width, wrap_indented};
use crate::theme::Role;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;

/// Labels before a value start their value in one column.
const LABEL: usize = 14;

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub cells: Vec<Cell>,
    /// A fact flush with the text's right edge.
    pub right: Option<(String, Role)>,
    /// Drawn in the mark column, left of the text.
    pub mark: Option<Cell>,
    /// Prose wraps under itself at this indent; everything else is cut at the edge.
    pub wrap: Option<usize>,
    /// What a click selects: the row's place in the pane's own list.
    pub pick: Option<usize>,
}

impl Entry {
    pub fn mark(&mut self, text: &str, role: Role) -> &mut Self { self.mark = Some(span(text, role)); self }
    pub fn wrap(&mut self, indent: usize) -> &mut Self { self.wrap = Some(indent); self }
    pub fn pick_at(&mut self, index: usize) -> &mut Self { self.pick = Some(index); self }
    pub fn text(&self) -> String {
        self.mark.iter().chain(&self.cells).map(|cell| cell.text.as_str()).chain(self.right.iter().flat_map(|(text, _)| ["  ", text.as_str()])).collect()
    }
}

#[derive(Default)]
pub struct WorkView {
    pub title: String,
    pub right: String,
    pub rows: Vec<Entry>,
    /// A terminal's own screen, drawn over the whole body instead of rows.
    pub screen: Vec<ratatui::text::Line<'static>>,
    /// The selected row, kept in view.
    pub focus: Option<usize>,
    /// The caret of the field being typed in: its row and its column in that row's text.
    pub caret: Option<(usize, usize)>,
    /// A confirmation or a failure; it takes the keys' place until it is answered.
    pub note: Option<(String, Role)>,
    /// `key words` pairs, three spaces apart. A pair that starts with Esc sits at the right edge.
    pub keys: String,
}

impl WorkView {
    pub fn new(title: impl Into<String>) -> Self { Self { title: title.into(), ..Default::default() } }
    pub fn keys(mut self, keys: impl Into<String>) -> Self { self.keys = keys.into(); self }
    pub fn push(&mut self, cells: Vec<Cell>) -> &mut Entry { self.add(Entry { cells, ..Default::default() }) }
    pub fn add(&mut self, mut entry: Entry) -> &mut Entry {
        // One row holds one line: a break becomes a space, and a tab keeps its width on every terminal.
        for cell in &mut entry.cells { if cell.text.contains(['\n', '\t']) { cell.text = cell.text.replace('\n', " ").replace('\t', "    "); } }
        self.rows.push(entry);
        let last = self.rows.len() - 1;
        &mut self.rows[last]
    }
    /// A section's name, with a blank above it unless it is the first thing on the page.
    pub fn head(&mut self, text: &str) -> &mut Entry { self.blank(); self.push(vec![bold(text, Role::Text)]) }
    pub fn blank(&mut self) { if self.rows.last().is_some_and(|row| !row.cells.is_empty()) { self.rows.push(Entry::default()); } }
    pub fn say(&mut self, text: &str, role: Role) -> &mut Entry { self.add(Entry { cells: vec![span(text, role)], wrap: Some(0), ..Default::default() }) }
    pub fn field(&mut self, label: &str, value: &str, role: Role) -> &mut Entry {
        let label = format!("{label:<LABEL$}");
        let indent = width(&label);
        self.add(Entry { cells: vec![span(&label, Role::Muted), span(value, role)], wrap: Some(indent), ..Default::default() })
    }
    /// `field` for a value built on the spot.
    pub fn value(&mut self, label: &str, value: String, role: Role) { self.field(label, &value, role); }
    /// An editable field and its caret. `shown` replaces the text of a secret, character for character.
    pub fn input(&mut self, label: &str, draft: &Draft, placeholder: &str, shown: Option<char>) {
        let mask = |text: &str| shown.map_or_else(|| text.to_owned(), |mark| mark.to_string().repeat(text.chars().count()));
        let before = mask(&draft.text[..draft.cursor.min(draft.text.len())]);
        let row = before.matches('\n').count();
        let first = self.rows.len();
        let indent = " ".repeat(width(label));
        for (at, line) in mask(&draft.text).split('\n').enumerate() {
            let words = if draft.text.is_empty() { span(placeholder, Role::Muted) } else { span(line, Role::Text) };
            self.push(vec![span(if at == 0 { label } else { &indent }, Role::Muted), words]);
        }
        self.caret = Some((first + row, width(label) + width(before.rsplit('\n').next().unwrap_or(""))));
    }
    /// The whole page as plain text, for tests.
    pub fn text(&self) -> String {
        let screen = self.screen.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect());
        [format!("{}  {}", self.title, self.right)].into_iter().chain(self.rows.iter().map(Entry::text)).chain(screen)
            .chain(self.note.iter().map(|(note, _)| note.clone())).chain([self.keys.clone()]).collect::<Vec<_>>().join("\n")
    }
}

/// Where one page is scrolled to. The page's title is part of it, so another page starts at its top.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct At { page: String, scroll: usize, focus: Option<usize> }

/// Scroll by rows; the next draw holds it inside the page.
pub fn scroll(at: &std::cell::RefCell<At>, by: isize) {
    let mut at = at.borrow_mut();
    at.scroll = at.scroll.saturating_add_signed(by);
}

/// Title and keys around a page. The returned rectangle is its body, on the page's own columns.
pub fn chrome(frame: &mut Frame, app: &App, area: Rect, view: &WorkView) -> Rect {
    let text = |y: u16| Rect::new(area.x + 3.min(area.width), y, area.width.saturating_sub(5), u16::from(y < area.bottom()));
    let total = text(area.y).width as usize;
    let put = |frame: &mut Frame, y: u16, cells: Vec<Cell>| frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &cells)), text(y));
    put(frame, area.y, crate::sheet::split(vec![bold(&view.title, Role::Text)], &view.right, Role::Muted, total));
    if area.height > 1 {
        let keys = if !app.notice.is_empty() { vec![span(&app.notice, Role::Warn)] }
            else if let Some((note, role)) = &view.note { vec![span(note, *role)] }
            else {
                let (left, right): (Vec<&str>, Vec<&str>) = view.keys.split("   ").partition(|pair| !pair.starts_with("Esc"));
                // The way out stays readable; the rest gives up whole pairs, last first.
                let room = total.saturating_sub(if right.is_empty() { 0 } else { width(&right.join("   ")) + 2 });
                let mut used = 0;
                let left = left.into_iter().take_while(|pair| { used += width(pair) + if used > 0 { 3 } else { 0 }; used <= room }).collect::<Vec<_>>();
                let mut cells = crate::sheet::hints(&left.join("   "));
                if !right.is_empty() {
                    let gap = total.saturating_sub(width(&left.join("   ")) + width(&right.join("   ")));
                    cells.push(span(&" ".repeat(gap), Role::Muted));
                    cells.extend(crate::sheet::hints(&right.join("   ")));
                }
                cells
            };
        put(frame, area.bottom() - 1, crate::sheet::split(keys, "", Role::Muted, total));
    }
    let air = if view.screen.is_empty() { u16::from(area.height > 12) } else { 0 };
    Rect::new(area.x, area.y + (1 + air).min(area.height), area.width, area.height.saturating_sub(2 + 2 * air))
}

/// Draw `view`'s rows in `body`, scrolled so a newly selected row or the caret shows.
pub fn list(frame: &mut Frame, app: &App, body: Rect, view: &WorkView, at: &std::cell::RefCell<At>) {
    if body.width < 6 || body.height == 0 { return; }
    let total = body.width as usize - 5;
    let height = body.height as usize;
    // A wrapped entry takes several lines; only the first carries its mark and its fact.
    let mut lines: Vec<(usize, bool, Vec<Cell>)> = Vec::new();
    for (index, entry) in view.rows.iter().enumerate() {
        let room = total.saturating_sub(entry.right.as_ref().map_or(0, |(text, _)| width(text) + 2));
        match entry.wrap {
            Some(indent) if entry.cells.iter().map(|cell| width(&cell.text)).sum::<usize>() > room => {
                for (line, cells) in wrap_indented(&entry.cells, room.max(1), indent.min(room / 2)).into_iter().enumerate() { lines.push((index, line == 0, cells)); }
            }
            _ => lines.push((index, true, entry.cells.clone())),
        }
    }
    let line_of = |entry: usize| lines.iter().position(|(index, ..)| *index == entry);
    let mut at = at.borrow_mut();
    let page = format!("{}{}", view.title, body.x);
    if at.page != page { *at = At { page, ..Default::default() }; }
    let wanted = view.caret.map(|(row, _)| row).or(view.focus);
    if at.focus != wanted || view.caret.is_some() {
        if let Some(row) = wanted.and_then(line_of) {
            // Two rows of context, and the page's own head while the first rows are selected.
            if row <= at.scroll + 1 { at.scroll = row.saturating_sub(2); }
            else if row + 2 > at.scroll + height { at.scroll = row + 2 - height.min(row + 2); }
        }
        at.focus = wanted;
    }
    at.scroll = at.scroll.min(lines.len().saturating_sub(height));
    for (offset, (index, first, cells)) in lines.iter().skip(at.scroll).take(height).enumerate() {
        let y = body.y + offset as u16;
        let entry = &view.rows[*index];
        let text = Rect::new(body.x + 3, y, total as u16, 1);
        let mut cells = cells.clone();
        if let Some((_, column)) = view.caret.filter(|(row, _)| row == index) {
            // A line longer than the field slides under its caret.
            let skip = (column + 1).saturating_sub(total);
            if skip > 0 { let words = cells.iter().map(|cell| cell.text.as_str()).collect::<String>(); cells = vec![span(&words.chars().skip(skip + 1).collect::<String>(), Role::Text)]; cells.insert(0, span("…", Role::Muted)); }
            frame.set_cursor_position((text.x + (column - skip) as u16, y));
        }
        let (fact, role) = entry.right.as_ref().filter(|_| *first).map_or(("", Role::Muted), |(text, role)| (text, *role));
        frame.render_widget(Paragraph::new(crate::view::line(&app.theme, &crate::sheet::split(cells, fact, role, total))), text);
        if let Some(mark) = entry.mark.as_ref().filter(|_| *first) { frame.render_widget(Paragraph::new(crate::view::line(&app.theme, std::slice::from_ref(mark))), Rect::new(body.x + 1, y, 1, 1)); }
        if view.focus == Some(*index) {
            let label = entry.cells.iter().map(|cell| width(&cell.text)).sum::<usize>().min(total) as u16;
            crate::frame::focus(frame, &app.theme, Rect::new(body.x, y, body.width - 1, 1), Rect { width: label, ..text });
        }
        if let Some(pick) = entry.pick { app.hits.borrow_mut().push((Rect::new(body.x, y, body.width, 1), Action::Pane(PaneKey::Pick(pick)))); }
    }
}

pub fn draw(frame: &mut Frame, app: &App, area: Rect, view: &WorkView) {
    let body = chrome(frame, app, area, view);
    if view.screen.is_empty() { list(frame, app, body, view, &app.page); }
    else { frame.render_widget(Paragraph::new(view.screen.clone()), body); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn drawn(app: &App, view: &WorkView, cols: u16, rows: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(cols, rows)).expect("terminal");
        terminal.draw(|frame| draw(frame, app, frame.area(), view)).expect("page");
        let buffer = terminal.backend().buffer();
        (0..rows).map(|y| (0..cols).map(|x| buffer.cell((x, y)).expect("cell").symbol()).collect()).collect()
    }

    #[test]
    fn a_selected_row_stays_in_view_and_paging_does_not_fight_it() {
        let app = App::recorded(serde_json::json!({}));
        let mut view = WorkView::new("Long").keys("Enter open   Esc close");
        for index in 0..60 { view.push(vec![span(&format!("row {index}"), Role::Text)]).pick = Some(index); }
        view.focus = Some(40);
        let rows = drawn(&app, &view, 40, 20);
        assert!(rows.iter().any(|row| row.starts_with("▎  row 40")), "{rows:#?}");
        assert!(rows[0].starts_with("   Long") && rows[19].trim_end().ends_with("Esc close"), "{rows:#?}");
        scroll(&app.page, -30);
        assert!(drawn(&app, &view, 40, 20)[2].contains("row "), "paging moves the page under a resting selection");
        assert!(!drawn(&app, &view, 40, 20).iter().any(|row| row.contains("row 40")));
        scroll(&app.page, 1_000);
        assert!(drawn(&app, &view, 40, 20).iter().any(|row| row.contains("row 59")));
    }

    #[test]
    fn a_fact_is_flush_prose_wraps_under_its_value_and_a_secret_never_shows() {
        let app = App::recorded(serde_json::json!({}));
        let mut view = WorkView::new("Page");
        view.push(vec![span("src/app.rs", Role::Text)]).right = Some(("+7 -3".into(), Role::Muted));
        view.field("Upstream", "none: this branch has not been pushed yet", Role::Text);
        view.input("Key ", &Draft { text: "hunter2".into(), cursor: 7 }, "", Some('*'));
        let rows = drawn(&app, &view, 40, 14);
        assert!(rows[2].ends_with("+7 -3  "), "{rows:#?}");
        assert!(rows[4].starts_with(&format!("   {}", " ".repeat(LABEL))) && !rows[4].trim().is_empty(), "{rows:#?}");
        assert!(rows.iter().any(|row| row.contains("Key *******")) && !rows.iter().any(|row| row.contains("hunter2")), "{rows:#?}");
    }
}
