//! The drawing half of the terminal client: rectangles and styled rows only.
//! Keyboard and server decisions live in `app`, `input` and `transcript`, not here.
use crate::app::App;
use crate::input::{Action, Focus, Route};
use crate::sheet::{Item, Place, Row, Sheet, hints, split};
use crate::text::{Cell, bold, clip, span, style, width as text_width};
use crate::theme::{Role, Theme};
use awui_view::chat_width::ChatWidth;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

/// Every rectangle of one frame. `tabs` through `footer` share the band's columns.
#[derive(Clone, Copy, Debug, Default)]
pub struct Areas { pub sidebar: Rect, pub chat: Rect, pub tabs: Rect, pub body: Rect, pub dock: Rect, pub request: Rect, pub composer: Rect, pub footer: Rect }

/// What wants rows this frame, measured before the screen is divided.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wants { pub sidebar: bool, pub tabs: usize, pub dock: u16, pub request: u16, pub draft: u16, pub composer: bool }

/// Divide the screen from the bottom up; the transcript keeps what is left. A short screen gives up air,
/// extra dock rows, the input's settings row and the tabs, in that order.
pub fn areas(screen: Rect, wants: Wants, choice: ChatWidth) -> Areas {
    let sidebar = crate::frame::sidebar(screen, wants.sidebar);
    let left = if screen.width >= crate::frame::WIDE { sidebar.width } else { 0 };
    let chat = Rect::new(screen.x + left, screen.y, screen.width - left, screen.height);
    let band = crate::frame::band(chat, choice);
    let (tall, mut room) = (screen.height >= 24, screen.height);
    let mut take = |rows: u16| { let rows = rows.min(room); room -= rows; rows };
    let footer = take(u16::from(screen.height >= 4));
    let composer = if wants.composer { take(if screen.height < 8 { 1 } else if tall { (wants.draft + crate::composer::Inset::FULL).min(screen.height / 3) } else { (wants.draft + 1).clamp(2, 3) }) } else { 0 };
    let request = take((wants.request + if tall && wants.request > 0 { 2 } else { 0 }).min(screen.height / 2));
    let dock = take(if screen.height < 10 { 0 } else { wants.dock.min(if tall { 3 } else { 1 }) });
    let tabs = take(u16::from(wants.tabs >= 2 && screen.height >= 8));
    let air = take(u16::from(tall));
    let gap = take(u16::from(tall));
    let mut y = screen.y;
    let mut row = |height: u16| { let area = Rect::new(band.x, y, band.width, height); y += height; area };
    let tabs = row(tabs);
    row(air);
    let body = row(room);
    row(gap);
    let (dock, request, composer, footer) = (row(dock), row(request), row(composer), row(footer));
    Areas { sidebar, chat, tabs, body, dock, request, composer, footer }
}

fn current_workview(app: &App) -> Option<crate::app::WorkView> {
    match &app.work_pane {
        Some(crate::app::WorkPane::Review(_)) => Some(crate::review::view(app)),
        Some(crate::app::WorkPane::Git(_)) => Some(crate::git_pane::view(app)),
        Some(crate::app::WorkPane::Github(_)) => Some(crate::github_pane::view(app)),
        Some(crate::app::WorkPane::Info(state)) => Some(crate::workview::info::view(state, app)),
        Some(crate::app::WorkPane::Active(state)) => Some(crate::workview::active::view(state)),
        Some(crate::app::WorkPane::Terminal(state)) => Some(crate::workview::terminal::view(state, app)),
        Some(crate::app::WorkPane::Files(state)) => Some(crate::workview::files::view(state)),
        Some(crate::app::WorkPane::Request(state)) => Some(crate::request_pane::view(state)),
        Some(crate::app::WorkPane::Answer(state)) => Some(crate::request_answer::view(state)),
        None => None,
    }
}

/// The wide sidebar's choice comes back when the window does; a narrow one opens only on demand.
fn follow_width(app: &mut App, wide: bool) {
    if app.wide == Some(wide) { return; }
    if wide { if app.wide.is_some() { app.sidebar_visible = app.sidebar_kept; } }
    else { app.sidebar_kept = app.sidebar_visible; app.sidebar_visible = app.focus == Focus::Sessions; }
    app.wide = Some(wide);
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    app.hits.borrow_mut().clear();
    app.link_cells.clear();
    let screen = frame.area();
    if screen.is_empty() { return; }
    follow_width(app, screen.width >= crate::frame::WIDE);
    let choice = app.chat_width.unwrap_or(ChatWidth::Comfortable);
    let left = if app.sidebar_visible && screen.width >= crate::frame::WIDE { crate::frame::sidebar_width(screen.width) } else { 0 };
    let text = crate::frame::text(crate::frame::band(Rect::new(0, 0, screen.width - left, 1), choice)).width as usize;
    let dock = crate::dock::lines(app, crate::app::now_ms().max(0));
    let request = request_card(app, text);
    let areas = areas(screen, Wants {
        sidebar: app.sidebar_visible, tabs: app.tabs.tabs.len(), dock: dock.len() as u16, request: request.len() as u16,
        // A request takes the input's place until a draft is there to be seen.
        draft: crate::composer::rows(app, text), composer: request.is_empty() || !app.composer.draft.text.is_empty(),
    }, choice);
    crate::frame::fill(frame, screen, app.theme.background);
    if screen.width >= crate::frame::WIDE && app.sidebar_visible { crate::sidebar::draw(frame, app, areas.sidebar, crate::app::now_ms()); }
    app.viewport = (crate::frame::text(areas.body).width as usize, areas.body.height, areas.sidebar.height);
    if app.pane.is_some() { crate::panes::draw(frame, app, areas.chat); }
    else if app.work_pane.is_some() { work_pane(frame, app, areas.chat); }
    else if app.session.is_none() {
        crate::tabs::draw(frame, app, areas.tabs);
        let top = areas.tabs.bottom().max(areas.chat.y);
        crate::start::page(frame, app, Rect::new(areas.chat.x, top, areas.chat.width, areas.footer.y.saturating_sub(top)));
        if !app.notice.is_empty() { footer(frame, app, areas.footer); }
    }
    else {
        app.ensure_process_visible();
        crate::tabs::draw(frame, app, areas.tabs);
        transcript(frame, app, areas.body);
        crate::dock::draw(frame, app, &dock, areas.dock);
        request_draw(frame, app, &request, areas.request);
        crate::composer::draw(frame, app, areas.composer);
        footer(frame, app, areas.footer);
        find_sheet(frame, app, areas);
    }
    if screen.width < crate::frame::WIDE && app.sidebar_visible {
        crate::frame::overlay(frame, areas.sidebar, app.theme.background);
        crate::sidebar::draw(frame, app, areas.sidebar, crate::app::now_ms());
    }
    palette_sheet(frame, app);
    picker_sheet(frame, app);
    crate::handoff::draw(frame, app);
    leader_sheet(frame, app);
    help_sheet(frame, app);
}

fn transcript(frame: &mut Frame, app: &mut App, area: Rect) {
    if area.is_empty() { return; }
    let width = app.viewport.0;
    if width == 0 { return; }
    if app.folded.as_ref().is_none_or(|folded| folded.turns.is_empty()) { crate::start::draw(frame, app, area); return; }
    let lines = app.transcript(width);
    let scroll = app.visible_scroll(area.height as usize, width);
    let minimap = crate::minimap::draw(app, &lines, area, scroll);
    let face = crate::frame::face(area);
    let paper = crate::frame::paper(area);
    let focused = match app.focus {
        Focus::Processes => app.selected_process_id(),
        _ => None,
    };
    for (at, visible) in lines.iter().skip(scroll).take(area.height as usize).enumerate() {
        let y = area.y + at as u16;
        let row = Rect::new(area.x, y, area.width.saturating_sub(1), 1);
        match visible.face {
            Some(crate::transcript::Face::Prompt) => crate::frame::fill(frame, Rect { y, height: 1, ..paper }, app.theme.prompt),
            Some(crate::transcript::Face::Code(from)) => crate::frame::fill(frame, Rect::new(area.x + from, y, face.right().saturating_sub(area.x + from), 1), app.theme.code_bg),
            Some(face_at @ (crate::transcript::Face::Added(from) | crate::transcript::Face::Removed(from))) => {
                let wash = app.theme.changed(matches!(face_at, crate::transcript::Face::Added(_)));
                crate::frame::fill(frame, Rect::new(area.x + from, y, face.right().saturating_sub(area.x + from), 1), wash);
            }
            _ => {}
        }
        frame.render_widget(Paragraph::new(line(&app.theme, &visible.cells)), row);
        // Over the row's own text, whose gap after the stroke would leave a notch in the half row.
        if visible.face == Some(crate::transcript::Face::PromptFoot) { crate::frame::foot(frame, Rect { y, height: 1, ..paper }, app.theme.prompt); }
        let mut x = area.x;
        for cell in &visible.cells {
            let width = text_width(&cell.text) as u16;
            if let Some(target) = &cell.link { app.link_cells.push(crate::links::Hot { y, left: x, right: x.saturating_add(width), target: target.clone() }); }
            x = x.saturating_add(width);
        }
        if let Some(target) = &visible.process {
            app.hits.borrow_mut().push((row, Action::Toggle(target.clone())));
            // One mark for the whole call, on its head or on the first of its rows still in view.
            let first = at == 0 || lines.get(scroll + at - 1).is_none_or(|above| above.process.as_ref() != Some(target));
            if first && focused.as_deref() == Some(target.as_str()) { crate::frame::focus(frame, &app.theme, row, Rect::new(area.x + 5, y, 7, 1)); }
        }
        if let Some(run) = &visible.run {
            app.hits.borrow_mut().push((Rect { width: 3, ..row }, Action::Toggle(run.clone())));
            if focused.as_deref() == Some(run.as_str()) && visible.process != focused { crate::frame::focus(frame, &app.theme, row, Rect::new(area.x + 1, y, 1, 1)); }
        }
        if let Some(started) = visible.live {
            let now = crate::app::now_ms();
            let words = if now - started < 1000 { String::new() } else { clip(&awui_view::words::format_duration((now - started) as f64), crate::turn_cards::CLOCK) };
            let wide = text_width(&words) as u16;
            let end = area.x + 3 + width as u16;
            frame.render_widget(Paragraph::new(line(&app.theme, &[span(&words, Role::Muted)])), Rect::new(end.saturating_sub(wide).max(area.x), y, wide.min(area.width), 1));
        }
        for (x, wide, key) in &visible.actions { app.hits.borrow_mut().push((Rect::new(area.x + x, y, *wide, 1), Action::TurnKey(*key))); }
        if app.focus == Focus::Turns && visible.turn_index == Some(app.selected_turn) && !visible.cells.is_empty() {
            if let Some(cell) = frame.buffer_mut().cell_mut((area.x, y)) { cell.set_symbol("▎").set_style(style(&app.theme, Role::Accent, true)); }
        }
    }
    // A picture's own line is its first row, which may already be above the view.
    let above = scroll.min(crate::images::PAGE_ROWS as usize);
    for (at, visible) in lines.iter().skip(scroll - above).take(area.height as usize + above).enumerate() {
        let Some(item) = visible.image.as_ref().filter(|item| item.height > 0) else { continue };
        let column = Rect { x: area.x + 3 + item.x, width: area.width.saturating_sub(item.x + 5), ..area };
        app.images.draw(item, at as i16 - above as i16, column, frame);
    }
    frame.render_widget(Paragraph::new(minimap), Rect { x: area.right() - 1, width: 1, ..area });
}

/// The request's rows: what is asked in full, then the keys that answer it.
fn request_card(app: &App, width: usize) -> Vec<Vec<Cell>> {
    use awui_view::model::RequestKind;
    use crate::text::wrap;
    if width == 0 || app.pane.is_some() || app.work_pane.is_some() { return Vec::new(); }
    let Some(folded) = &app.folded else { return Vec::new() };
    let mut rows = Vec::new();
    let armed = app.request_route().is_some();
    let Some(request) = folded.requests.first() else {
        let Some(notice) = crate::fallback::pending(folded) else { return rows };
        return crate::fallback::rows(notice, width, crate::app::now_ms());
    };
    let more = folded.requests.len() - 1;
    rows.extend(wrap(&[bold(&request.title, Role::Warn)], width));
    for text in [&request.subject, &request.detail] {
        if !text.is_empty() && *text != request.title { rows.extend(wrap(&[span(text, Role::Text)], width)); }
        if !request.subject.is_empty() && request.detail == request.subject { break; }
    }
    if let RequestKind::Question { choices } = &request.kind {
        for (index, choice) in choices.iter().enumerate() {
            let chosen = armed && index == app.request_selection;
            for (at, cells) in wrap(&[span(choice, Role::Text)], width.saturating_sub(4)).into_iter().enumerate() {
                let mut row = vec![span(&if at == 0 { format!("{}{:<3}", if chosen { "› " } else { "  " }, index + 1) } else { "     ".into() }, if chosen { Role::Accent } else { Role::Muted })];
                row.extend(cells.into_iter().map(|cell| if chosen { bold(&cell.text, Role::Accent) } else { cell }));
                rows.push(row);
            }
            if let Some(detail) = request.details.get(index).filter(|detail| !detail.is_empty()) {
                rows.extend(wrap(&[span(detail, Role::Muted)], width.saturating_sub(5)).into_iter().map(|cells| [vec![span("     ", Role::Muted)], cells].concat()));
            }
        }
    }
    rows.push(Vec::new());
    let queue = if more > 0 { format!("{more} more waiting   ") } else { String::new() };
    let keys = if !armed { "C-x D answer it   your draft is kept" } else { match app.request_route() {
        Some(Route::Approval) => "y approve   n deny",
        Some(Route::Question(_)) => "↑↓ choose   Enter answer",
        _ => match request.kind { RequestKind::Text { secret: true } => "Enter type the secret", _ => "Enter answer" },
    } };
    rows.push(split(hints(keys), &format!("{queue}{}", if armed { "C-x ! deny with a note" } else { "" }), Role::Muted, width));
    rows
}

/// The request keeps its first and last rows on screen; what does not fit between them is one keypress away.
fn request_draw(frame: &mut Frame, app: &App, rows: &[Vec<Cell>], area: Rect) {
    if area.is_empty() { return; }
    // The input's own air, where the rows it was given allow for it.
    let air = if area.height as usize >= rows.len().min(4) + 2 { 1 } else { 0 };
    crate::frame::card(frame, &app.theme, area, air, ["┃", "╹"], Role::Warn);
    let text = crate::frame::text(area);
    let height = (area.height - 2 * air) as usize;
    for at in 0..height {
        let cells = if at + 1 == height { rows.last().cloned() } else if rows.len() > height && at + 2 == height { Some(vec![span(&format!("… {} more lines", rows.len() - height), Role::Muted)]) } else { rows.get(at).cloned() };
        frame.render_widget(Paragraph::new(line(&app.theme, &cells.unwrap_or_default())), Rect { y: area.y + air + at as u16, height: 1, ..text });
    }
}

/// Where this chat works on the left; what the keys do now on the right. A notice takes the whole row.
fn footer(frame: &mut Frame, app: &App, area: Rect) {
    if area.is_empty() { return; }
    // Under the input's own edges: from its stroke to the end of its face.
    let text = crate::frame::face(area);
    let total = text.width as usize;
    if !app.notice.is_empty() {
        frame.render_widget(Paragraph::new(line(&app.theme, &[span(&clip(app.notice.lines().next().unwrap_or(""), total), Role::Warn)])), text);
        return;
    }
    let vim = app.vim.style == crate::vim::KeybindStyle::Vim;
    let (mode, keys) = match app.focus {
        Focus::Sessions => ("", "Enter open   t tab   Space fold   Esc back"),
        Focus::Turns => ("", "↑↓ turn   Esc back"),
        Focus::Processes => ("", "↑↓ step   Enter open   Esc back"),
        Focus::Composer if vim && app.vim.normal() => ("NORMAL", "i type   SPC actions   ? keys"),
        Focus::Composer if vim => ("INSERT", "Esc normal   C-x actions"),
        Focus::Composer if !app.composer.draft.text.is_empty() => ("", "C-j newline   Enter send   C-x actions"),
        Focus::Composer => ("", "C-x actions   ? keys"),
    };
    let mut pairs = keys.split("   ").collect::<Vec<_>>();
    // Narrow windows drop hints from the left: the way out and the full list are last.
    while pairs.len() > 1 && text_width(&pairs.join("   ")) + mode.len() + 38 > total { pairs.remove(0); }
    let value = app.session.as_ref().map(|session| &session.value);
    let context: Option<awui_view::usage::ContextUsage> = value.and_then(|value| value.get("context").cloned()).and_then(|value| serde_json::from_value(value).ok());
    let mut right = Vec::new();
    if let Some(percent) = context.as_ref().and_then(|context| context.percent) { right.extend([span(&format!("{}% context", awui_view::words::js_round(percent)), app.composer.size_role(context.as_ref())), span("   ", Role::Muted)]); }
    if !mode.is_empty() { right.extend([bold(mode, Role::Accent), span("   ", Role::Muted)]); }
    right.extend(hints(&pairs.join("   ")));
    let used = right.iter().map(|cell| text_width(&cell.text)).sum::<usize>();
    let room = total.saturating_sub(used + 3);
    let path = value.and_then(|value| value.pointer("/workspace/path")).and_then(serde_json::Value::as_str).map(str::to_owned).or_else(|| app.overview.workspaces.iter().find(|workspace| Some(&workspace.id) == app.workspace_id.as_ref()).map(|workspace| workspace.path.clone())).unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    let path = if !home.is_empty() && path.starts_with(&home) { format!("~{}", &path[home.len()..]) } else { path };
    // The folder's own name is the part worth keeping of a long path.
    let path = if text_width(&path) > (room / 2).max(12) { path.rsplit_once('/').map_or_else(|| path.clone(), |(_, name)| format!("…/{name}")) } else { path };
    let mut left = vec![span(&path, Role::Muted)];
    if let Some(git) = app.dock_git() {
        left.push(span(&format!("  {}", awui_view::git_words::branch_words(git.branch.as_deref(), git.head.as_deref())), Role::Text));
        if !git.files.is_empty() { left.push(span(&format!(" +{}", git.files.len()), Role::Warn)); }
    }
    if let Some(title) = value.and_then(|value| value.get("title")).and_then(serde_json::Value::as_str).filter(|title| !title.is_empty() && app.tabs.tabs.len() < 2) { left.push(span(&format!(" · {title}"), Role::Muted)); }
    if room > 0 { frame.render_widget(Paragraph::new(line(&app.theme, &split(left, "", Role::Muted, room))), text); }
    let x = text.right().saturating_sub(used as u16).max(text.x);
    frame.render_widget(Paragraph::new(line(&app.theme, &right)), Rect::new(x, text.y, text.right() - x, 1));
}

fn work_pane(frame: &mut Frame, app: &mut App, area: Rect) {
    // The terminal is a fixed grid: fit the PTY and the emulator to the body before drawing.
    if let Some(crate::app::WorkPane::Terminal(state)) = &mut app.work_pane { state.fit(area.width, area.height.saturating_sub(2)); }
    let Some(view) = current_workview(app) else { return };
    crate::page::draw(frame, app, area, &view);
    // The program's cursor is the host terminal's own, so the rows stay exactly the screen's text.
    if let Some(crate::app::WorkPane::Terminal(state)) = &app.work_pane { if let Some((col, row)) = state.cursor_cell() { if col < area.width && row + 2 < area.height { frame.set_cursor_position((area.x + col, area.y + 1 + row)); } } }
}

fn picker_sheet(frame: &mut Frame, app: &App) {
    use crate::picker::PickerKind;
    let Some(picker) = &app.picker else { return };
    let mut rows = Vec::new();
    let mut group = "";
    for (index, choice) in picker.choices.iter().enumerate() {
        if picker.kind == PickerKind::Model && choice.detail != group { if !rows.is_empty() { rows.push(Row::Blank); } group = &choice.detail; rows.push(Row::Head(group.into())); }
        let applied = choice.id == picker.applied;
        rows.push(Row::Item(Item { index, label: choice.label.clone(), right: if applied { "current".into() } else { String::new() }, applied, off: false }));
    }
    let mut notes = Vec::new();
    if rows.is_empty() { notes.push((format!("Nothing matches “{}”.", picker.filter.as_deref().unwrap_or("")), Role::Muted)); }
    if picker.kind == PickerKind::Permission { if let Some(choice) = picker.selected().filter(|choice| !choice.detail.is_empty()) { notes.push((choice.detail.clone(), Role::Muted)); } }
    let filtering = picker.filter.is_some();
    crate::sheet::draw(frame, app, &Sheet {
        title: picker.kind.title().into(), right: format!("{} of {}", (picker.selected + 1).min(picker.choices.len()), picker.choices.len()),
        filter: Some(("/", picker.filter.clone().unwrap_or_default())), rows, selected: Some(picker.selected), notes,
        keys: "↑↓ move   Enter apply".into(), keys_right: if filtering { "Esc clear filter" } else { "Esc close" }.into(), ..Default::default()
    }, Place::Centre);
}

fn palette_sheet(frame: &mut Frame, app: &App) {
    let Some(palette) = &app.palette else { return };
    let current = app.session.as_ref().and_then(|session| session.value.pointer("/config/model")).and_then(serde_json::Value::as_str);
    let mut rows = Vec::new();
    let mut section = "";
    for (index, entry) in palette.matches().iter().enumerate() {
        if palette.scope.is_none() && !palette.content && !palette.ranked() && entry.item.section != section {
            if !rows.is_empty() { rows.push(Row::Blank); }
            section = &entry.item.section;
            if !section.is_empty() { rows.push(Row::Head(section.into())); }
        }
        let applied = match &entry.action {
            crate::palette::PaletteAction::SwitchTab(tab) => *tab as i64 == app.tabs.active,
            crate::palette::PaletteAction::PickModel(model) => Some(model.as_str()) == current,
            _ => false,
        };
        // Without its heading a bare model or level name would not say what it is.
        let filed = palette.ranked() && matches!(entry.item.section.as_str(), "Model" | "Effort" | "Sessions" | "New chat with");
        let right = entry.item.hint.clone().or_else(|| filed.then(|| entry.item.section.clone())).unwrap_or_default();
        rows.push(Row::Item(Item { index, label: entry.item.label.clone(), right, applied, off: entry.disabled.is_some() }));
    }
    let mut notes = Vec::new();
    if let Some(reason) = palette.selected().and_then(|entry| entry.disabled.clone()) { notes.push((reason, Role::Warn)); }
    if rows.is_empty() { notes.push((if palette.query.is_empty() { "Nothing here yet.".into() } else { format!("Nothing matches “{}”.", palette.query) }, Role::Muted)); }
    if !app.notice.is_empty() { notes.push((app.notice.clone(), Role::Warn)); }
    let (keys, right) = if palette.content { ("↑↓ scroll", format!("{} lines", palette.matches().len())) }
        else if let Some(scope) = &palette.scope { (if scope.all { "Tab this project   Enter open   M-Enter new tab" } else { "Tab all projects   Enter open   M-Enter new tab" }, format!("{} of {}", palette.matches().len(), palette.total())) }
        else { ("↑↓ move   Enter run", String::new()) };
    crate::sheet::draw(frame, app, &Sheet { title: palette.title.clone(), right, filter: Some((">", palette.query.clone())), rows, selected: Some(palette.selected), notes, keys: keys.into(), keys_right: "Esc close".into(), ..Default::default() }, Place::Centre);
}

/// Find sits on the input, not over the answer it is looking through.
fn find_sheet(frame: &mut Frame, app: &App, areas: Areas) {
    let Some(find) = app.find.as_ref().filter(|find| find.editing) else { return };
    let rows = find.matches.iter().enumerate().map(|(index, found)| Row::Item(Item { index, label: format!("Turn {:<4} {}", found.index + 1, found.snippet), right: if found.in_work { "in work".into() } else { String::new() }, applied: false, off: false })).collect::<Vec<_>>();
    let notes = if rows.is_empty() && !find.query.is_empty() { vec![(format!("Nothing here contains “{}”.", find.query), Role::Muted)] } else { Vec::new() };
    let base = crate::frame::face(if areas.request.height > 0 { areas.request } else { areas.composer });
    crate::sheet::draw(frame, app, &Sheet { title: "Find in chat".into(), right: if find.query.is_empty() { String::new() } else { format!("{} match{}", find.matches.len(), if find.matches.len() == 1 { "" } else { "es" }) }, filter: Some((">", find.query.clone())), rows, selected: Some(find.selected), notes, keys: "↑↓ choose   Enter land   M-n next   M-p previous".into(), keys_right: "Esc close".into(), ..Default::default() }, Place::Above(base, 5));
}

fn leader_sheet(frame: &mut Frame, app: &App) {
    if !app.leader { return; }
    let space = app.vim.pending == "SPC";
    let total = (crate::sheet::INNER).min(frame.area().width.saturating_sub(8)).saturating_sub(3) as usize;
    let columns = (total / 15).clamp(1, 4);
    let keys = |list: &[(&str, &str)], columns: usize| list.chunks(columns).map(|row| row.iter().flat_map(|(key, label)| [bold(key, Role::Accent), span(&format!(" {:<13}", clip(label, 12)), Role::Text)]).collect::<Vec<_>>()).collect::<Vec<_>>();
    let mut rows = Vec::new();
    if space {
        rows.extend(keys(crate::palette::SPACE_KEYS, columns).into_iter().map(Row::Cells));
        rows.push(Row::Blank);
        rows.push(Row::Head("Vim".into()));
        rows.extend(keys(&[("o", "New, type"), ("h", "Sidebar"), ("jk", "Scroll"), ("[]", "Turns"), ("g", "Go"), ("z", "Folds"), ("q", "Close tab"), ("?", "Help")], columns).into_iter().map(Row::Cells));
        rows.push(Row::Blank);
        rows.push(Row::Cells(vec![bold(";", Role::Accent), span(" all C-x commands", Role::Text)]));
    } else {
        let groups = crate::palette::LEADER_GROUPS.iter().map(|group| (group, crate::palette::LEADER_KEYS.iter().filter(|(of, _, _)| of == group).map(|(_, key, label)| (*key, *label)).collect::<Vec<_>>())).collect::<Vec<_>>();
        if columns == 4 {
            for pair in groups.chunks(2) {
                if !rows.is_empty() { rows.push(Row::Blank); }
                rows.push(Row::Head(pair.iter().map(|(name, _)| format!("{name:<30}")).collect()));
                let sides = pair.iter().map(|(_, list)| keys(list, 2)).collect::<Vec<_>>();
                for at in 0..sides.iter().map(Vec::len).max().unwrap_or(0) {
                    let mut cells = Vec::new();
                    for side in &sides {
                        let row = side.get(at).cloned().unwrap_or_default();
                        let used = row.iter().map(|cell| text_width(&cell.text)).sum::<usize>();
                        cells.extend(row);
                        cells.push(span(&" ".repeat(30usize.saturating_sub(used)), Role::Muted));
                    }
                    rows.push(Row::Cells(cells));
                }
            }
        } else {
            for (name, list) in &groups { rows.push(Row::Head((**name).into())); rows.extend(keys(list, columns).into_iter().map(Row::Cells)); }
        }
    }
    crate::sheet::draw(frame, app, &Sheet { title: if space { "Space" } else { "C-x" }.into(), right: "Esc cancel".into(), rows, ..Default::default() }, Place::Bottom);
}

fn help_sheet(frame: &mut Frame, app: &App) {
    if !app.show_help { return; }
    let vim = app.vim.style == crate::vim::KeybindStyle::Vim;
    let total = crate::sheet::INNER.min(frame.area().width.saturating_sub(8)).saturating_sub(3) as usize;
    let mut rows = Vec::new();
    if vim {
        rows.push(Row::Head("NORMAL".into()));
        for (words, keys) in crate::vim::NORMAL_KEYS { rows.push(Row::Cells(split(vec![span(words, Role::Text)], keys, Role::Accent, total))); }
        rows.push(Row::Blank);
    }
    rows.push(Row::Head("Everywhere".into()));
    let mut leader = false;
    for binding in crate::input::bindings() {
        if !leader && matches!(binding.action, Action::Leader(_)) { leader = true; rows.push(Row::Blank); rows.push(Row::Head(if vim { "C-x, or Space ;" } else { "C-x" }.into())); }
        rows.push(Row::Cells(split(vec![span(binding.help, Role::Text)], &binding.printed(), Role::Accent, total)));
    }
    rows.push(Row::Blank);
    rows.push(Row::Head("On a turn (C-x R)".into()));
    for (words, keys) in [("Copy the answer", "y"), ("Its files", "f"), ("Open its rendered page", "o"), ("Retry", "r"), ("Fork from it", "b"), ("Undo its file changes", "u"), ("Everything else", "Enter")] { rows.push(Row::Cells(split(vec![span(words, Role::Text)], keys, Role::Accent, total))); }
    let room = frame.area().height.saturating_sub(8) as usize;
    let scroll = (app.help_scroll as usize).min(rows.len().saturating_sub(room));
    crate::sheet::draw(frame, app, &Sheet { title: format!("Keys · {}", if vim { "Vim" } else { "Emacs" }), right: format!("C-x v for {}", if vim { "Emacs" } else { "Vim" }), rows, scroll, keys: "↑↓ scroll   PgUp/PgDn page".into(), keys_right: "Esc close".into(), ..Default::default() }, Place::Centre);
}

pub fn line(theme: &Theme, cells: &[Cell]) -> Line<'static> {
    Line::from(cells.iter().map(|cell| {
        let mut style = style(theme, cell.role, cell.bold);
        if cell.link.is_some() { style = style.add_modifier(ratatui::style::Modifier::UNDERLINED); }
        Span::styled(cell.text.clone(), style)
    }).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn screen(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height).map(|row| (0..buffer.area.width).map(|col| buffer.cell((col, row)).map(|cell| cell.symbol()).unwrap_or(" ")).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn fenced_code_uses_the_server_surface_not_an_invented_colour() {
        let theme = Theme::from_server_at(Some(&awui_client::ServerTheme { vars: [("--surface".into(), "#010203".into()), ("--link".into(), "#abcdef".into())].into(), ..Default::default() }), crate::theme::Depth::Truecolor);
        let rows = line(&theme, &[crate::text::code("let x = 1;", Role::CodeKeyword)]);
        assert_eq!(rows.spans[0].style.bg, None, "a code block is indented, never painted");
        assert_eq!(theme.colour(Role::Link), Some(ratatui::style::Color::Rgb(0xab, 0xcd, 0xef)));
        let rows = line(&Theme::default(), &[crate::text::code("plain", Role::CodePlain)]);
        assert_eq!(rows.spans[0].style.bg, None);
    }

    #[test]
    fn markdown_changes_word_diffs_and_the_gutter_are_drawn_in_real_cells() {
        let value = serde_json::json!({
            "title":"Rich answer", "status":"idle", "items":[
                {"kind":"user", "id":"u", "text":"show rich output", "at":1},
                {"kind":"assistant", "id":"a", "text":"## Done\n\n- [x] Test\n\nUse `cargo test`.\n\n```rust\nlet answer = 42;\n```\n"},
                {"kind":"tool", "id":"edit", "name":"edit", "category":"edit", "args":"{\"path\":\"src/main.rs\"}", "status":"done", "paths":["src/main.rs"],
                 "diff":{"added":1,"removed":1,"lines":[{"kind":"del","line":1,"text":"let answer = 1;"},{"kind":"add","line":1,"text":"let answer = 2;"}]}}
            ]
        });
        let mut app = App::recorded_snapshot(value);
        app.open.insert("edit".into());
        let mut terminal = Terminal::new(TestBackend::new(100, 50)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw rich answer");
        assert!(screen(&terminal).contains("Done"));
        assert!(screen(&terminal).contains("[x] Test"));
        assert!(screen(&terminal).contains("let answer = 42;"));
        assert!(screen(&terminal).contains("+ let answer = 2;"));
        app.viewport = (80, 12, 20);
        crate::minimap::jump(&mut app, ratatui::layout::Rect::new(0, 0, 82, 12), 10);
        assert!(!app.follow);
        terminal.draw(|frame| draw(frame, &mut app)).expect("diff only redraw");
        assert!(screen(&terminal).contains("Done"));
    }

    #[test]
    fn every_part_of_a_turn_starts_in_the_same_column() {
        let mut app = crate::shot::app(crate::shot::Scene::Showcase, false).expect("fixture");
        crate::shot::prepare(&mut app, 160, 45).expect("prepare fixture");
        let terminal = crate::shot::draw(&mut app, 160, 45).expect("draw fixture");
        let buffer = terminal.backend().buffer();
        let row = |words: &str| (0..45u16).find(|&y| (0..160u16).map(|x| buffer.cell((x, y)).expect("cell").symbol()).collect::<String>().contains(words)).unwrap_or_else(|| panic!("{words}"));
        let left = |words: &str| { let y = row(words); (34..160u16).find(|&x| buffer.cell((x, y)).expect("cell").symbol() != " ").expect("ink") };
        // The band is 104 wide from column 44: marks at 45, text at 47, and the last text cell at 145.
        assert_eq!((left("┃ showcase"), left("● Edit"), left("● Echo: showcase"), left("Σ 8 calls"), left("fake · Echo")), (45, 45, 45, 45, 45));
        // A call is a branch, a mark and its words; what an edit changed is washed from the number column to the edge.
        let y = row("● Edit");
        assert_eq!([45, 47, 49].map(|x| buffer.cell((x, y)).unwrap().symbol()), ["┌", "●", "E"]);
        assert_eq!(buffer.cell((47, y)).unwrap().style().fg, app.theme.orange);
        for (y, added) in [(y + 1, false), (y + 2, true)] {
            let wash = app.theme.changed(added);
            assert!(wash.is_some() && [51, 146].iter().all(|x| buffer.cell((*x, y)).unwrap().style().bg == wash) && buffer.cell((50, y)).unwrap().style().bg != wash);
        }
        // A sent prompt is a card like the input: air above the words, half a row under them, and no notch beside the stroke.
        let y = row("┃ showcase");
        for y in [y - 1, y] { assert!((46..147).all(|x| buffer.cell((x, y)).unwrap().style().bg == app.theme.prompt) && buffer.cell((45, y)).unwrap().symbol() == "┃", "the face runs from the stroke to the edge"); }
        assert!((46..147).all(|x| buffer.cell((x, y + 1)).unwrap().symbol() == "▀" && buffer.cell((x, y + 1)).unwrap().style().fg == app.theme.prompt));
    }

    #[test]
    fn a_menu_continues_the_input_and_a_focused_row_keeps_its_fact_off_the_edge() {
        let mut app = crate::shot::app(crate::shot::Scene::Plain, false).expect("fixture");
        crate::shot::prepare(&mut app, 147, 37).expect("prepare fixture");
        let find = |buffer: &ratatui::buffer::Buffer, words: &str| {
            let (y, row) = (0..37u16).map(|y| (y, (33..147u16).map(|x| buffer.cell((x, y)).expect("cell").symbol()).collect::<String>())).find(|(_, row)| row.contains(words)).unwrap_or_else(|| panic!("{words}"));
            (33 + row.chars().count() as u16 - row[row.find(words).expect("words")..].chars().count() as u16, y)
        };
        app.composer.paste("/");
        let terminal = crate::shot::draw(&mut app, 147, 37).expect("draw");
        let buffer = terminal.backend().buffer();
        let ((title, top), (first, y), (settings, foot)) = (find(buffer, "Commands"), find(buffer, "/new "), find(buffer, "fake · Echo"));
        assert_eq!((title, first), (settings, settings), "the menu's words share the input's text column");
        assert!((top..=foot).all(|y| buffer.cell((settings - 2, y)).unwrap().symbol() == "┃"), "one stroke from the menu to the input");
        let faced = |y: u16| (33..147u16).filter(|x| ![None, app.theme.background].contains(&buffer.cell((*x, y)).unwrap().style().bg)).collect::<Vec<_>>();
        assert_eq!(faced(y), faced(foot), "the focused row is as wide as the input");
        app.composer.clear();
        crate::palette::open(&mut app);
        let terminal = crate::shot::draw(&mut app, 147, 37).expect("draw");
        let buffer = terminal.backend().buffer();
        let (x, y) = find(buffer, "C-x n");
        let end = (x..147).take_while(|x| buffer.cell((*x, y)).unwrap().style().bg == app.theme.focused).last().expect("focused row");
        assert_eq!(end - (x + 4), 2, "the key stands two cells off the row's end");
        let (label, heading) = (find(buffer, "New chat").0, find(buffer, "Suggested").0);
        assert_eq!(label, heading);
        app.palette.as_mut().expect("palette").paste("mo");
        let terminal = crate::shot::draw(&mut app, 147, 37).expect("draw");
        let buffer = terminal.backend().buffer();
        let (_, field) = find(buffer, "> mo");
        let inside = |y: u16| (label..label + 61).map(|x| buffer.cell((x, y)).unwrap().symbol()).collect::<String>().trim().to_owned();
        assert_eq!(inside(field + 1), "", "the field keeps a row of air however much is found");
        let found = (field + 2..).map(inside).take_while(|row| !row.is_empty()).collect::<Vec<_>>();
        assert!(found.len() >= 10 && !found.iter().any(|row| matches!(row.as_str(), "View" | "More" | "Agent" | "Project")), "one list, best match first: {found:?}");
        assert!(found.iter().any(|row| row.starts_with("Echo") && row.ends_with("Model")), "a bare model name says what it is: {found:?}");
    }

    #[test]
    fn recorded_chat_is_visible_text_not_an_implementation_assertion() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase JSON");
        let mut app = App::recorded_snapshot(value);
        let mut terminal = Terminal::new(TestBackend::new(100, 44)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw showcase");
        let text = screen(&terminal);
        assert!(text.contains("showcase"));
        assert!(text.contains("Echo: showcase"));
        assert!(text.contains("8 calls · ") && text.contains("2 files +"), "{text}");
        assert!(text.contains("Edit src/server.ts · +3 −2") && text.contains("Read src/net.ts"), "every call keeps its row: {text}");
        app.action(crate::input::Action::ToggleWork, 40);
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw folded runs");
        let text = screen(&terminal);
        assert!(!text.contains("src/net.ts") && text.contains("› Worked 1s · 8 calls"), "{text}");
    }
    #[test]
    fn palette_and_find_draw_their_records_and_actions() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase JSON");
        let mut app = App::recorded(value);
        app.session = Some(crate::app::fixture_session());
        app.action(crate::input::Action::OpenPalette, 36);
        for ch in "Find in chat".chars() { app.action(crate::input::Action::PaletteInsert(ch), 36); }
        let mut terminal = Terminal::new(TestBackend::new(110, 38)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw palette");
        let text = screen(&terminal);
        assert!(text.contains("Find in chat"), "{text}");
        assert!(text.contains("Commands"), "{text}");
        app.action(crate::input::Action::PickerAccept, 36);
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw find");
        let text = screen(&terminal);
        assert!(text.contains("Find in chat"), "{text}");
        for character in "src/server.ts".chars() { app.action(crate::input::Action::FindChar(character), 36); }
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw match");
        let text = screen(&terminal);
        assert!(text.contains("src/server.ts"), "{text}");
        assert!(text.contains("1 match "), "{text}");
        app.action(crate::input::Action::FindLand, 36);
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw landed match");
        let text = screen(&terminal);
        assert!(text.contains("Edit src/server.ts"), "{text}");
    }

    #[test]
    fn the_help_draws_shared_bindings_and_scrolls_to_the_last_one() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase JSON");
        let mut app = App::recorded(value);
        app.action(crate::input::Action::Help, 16);
        let mut terminal = Terminal::new(TestBackend::new(110, 30)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw help");
        let first = screen(&terminal);
        assert!(first.contains("Keys · Emacs"), "{first}");
        assert!(first.contains("Open help"), "{first}");
        app.action(crate::input::Action::HelpScroll(i32::MAX), 16);
        terminal.draw(|frame| draw(frame, &mut app)).expect("scroll help");
        let last = screen(&terminal);
        assert!(!last.contains("Open help (empty draft"), "{last}");
    }
    #[test]
    fn an_open_model_picker_is_a_centred_visible_list() {
        let value = serde_json::from_str(include_str!("../../../tests/fixtures/chats/showcase.json")).expect("showcase JSON");
        let mut app = App::recorded(value);
        let actual: awui_client::ChatConfig = serde_json::from_value(serde_json::json!({
            "model":"fake/slow", "thinkingLevel":"high", "permissionMode":"build",
            "models":[{"key":"fake/echo","id":"echo","provider":"fake","name":"Echo"},{"key":"fake/slow","id":"slow","provider":"fake","name":"Slow"}],
            "thinkingLevels":["low","high"], "permissionModes":[{"id":"build","label":"Build","description":"Build mode"}]
        })).expect("config");
        app.picker = crate::picker::Picker::from_config(&actual, crate::picker::PickerKind::Model);
        assert!(app.picker.is_some());
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).expect("test terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw open picker");
        let text = screen(&terminal);
        assert!(text.contains("2 of 2"), "{text}");
        assert!(text.contains("Echo"), "{text}");
        assert!(text.contains("Slow"), "{text}");
        assert!(text.contains("Enter apply"), "{text}");
    }
    #[test]
    fn clipping_never_adds_a_cell_beyond_its_budget() {
        assert_eq!(clip("ééé", 3), "ééé");
        assert_eq!(clip("éééé", 3), "éé…");
        assert_eq!(text_width(&clip("wide text", 3)), 3);
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("wide", 0), "");
    }
}
