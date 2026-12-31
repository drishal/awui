//! Full-pane surfaces for delegated work and agents. This is the only shared
//! keyboard router for the new modules; ordinary chat mode remains untouched.
use crate::app::App;
use crate::page::WorkView;
use crate::text::{bold, span};
use crate::theme::Role;
use ratatui::layout::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneKind { Delegated, Board, Team, Undo }

pub fn handle_key(app: &mut App, event: &crossterm::event::KeyEvent, viewport: usize) -> bool {
    if app.work_pane.is_some() || app.palette.is_some() || app.show_help || app.picker.is_some() || app.leader { return false; }
    use crossterm::event::KeyCode;
    if event.modifiers.contains(crossterm::event::KeyModifiers::CONTROL) && matches!(event.code, KeyCode::Char('x' | 'k' | 'p' | 's' | 'v')) { return false; }
    if app.pane.is_none() { return false; }
    if app.rooms.as_ref().is_some_and(|rooms| rooms.composing) {
        match event.code {
            KeyCode::Esc => { if let Some(rooms) = &mut app.rooms { rooms.composing = false; rooms.submit_ready = false; } }
            KeyCode::Enter => crate::board::send(app),
            KeyCode::Char(character) => { if let Some(rooms) = &mut app.rooms { rooms.draft.push(character); rooms.submit_ready = false; } }
            KeyCode::Backspace => { if let Some(rooms) = &mut app.rooms { rooms.draft.pop(); rooms.submit_ready = false; } }
            _ => {}
        }
        return true;
    }
    if event.code == KeyCode::Esc { close(app); return true; }
    match app.pane {
        Some(PaneKind::Delegated) => delegated_key(app, event),
        Some(PaneKind::Board) if app.rooms.as_ref().is_some_and(|rooms| rooms.open.is_some()) => rooms_key(app, event),
        Some(PaneKind::Board) => board_key(app, event),
        Some(PaneKind::Team) => team_key(app, event),
        Some(PaneKind::Undo) => undo_key(app, event, viewport),
        None => {}
    }
    true
}

pub fn close(app: &mut App) {
    if let Some(rooms) = &mut app.rooms {
        if rooms.composing { rooms.composing = false; rooms.submit_ready = false; return; }
        if rooms.open.is_some() { rooms.open = None; rooms.state = None; return; }
    }
    app.pane = None;
    app.pane_delegated = None;
    app.board = None;
    app.rooms = None;
    app.team = None;
    app.undo = None;
}


fn delegated_key(app: &mut App, event: &crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    let Some(pane) = &mut app.pane_delegated else { return };
    if pane.confirming.is_some() {
        if matches!(event.code, KeyCode::Char('y')) { pane.confirming = None; crate::delegated::cancel(app); }
        else { pane.confirming = None; }
        return;
    }
    let count = pane.tasks.as_deref().unwrap_or_default().len();
    match event.code {
        KeyCode::Up | KeyCode::Char('k') => pane.selected = pane.selected.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => pane.selected = (pane.selected + 1).min(count.saturating_sub(1)),
        KeyCode::Home => pane.selected = 0,
        KeyCode::End => pane.selected = count.saturating_sub(1),
        KeyCode::PageUp => crate::page::scroll(&app.page, -10),
        KeyCode::PageDown => crate::page::scroll(&app.page, 10),
        KeyCode::Char('x') => pane.confirming = pane.selected(crate::app::now_ms() as f64, |id| id.into()).filter(|row| !row.finished).map(|row| row.title),
        KeyCode::Char('r') => crate::delegated::refresh(app),
        KeyCode::Char('o') => {
            let child = pane.selected(crate::app::now_ms() as f64, |id| id.into()).and_then(|row| row.task.child_chat_id);
            if let Some(child) = child {
                app.pane = None;
                match awui_view::session::Session::open(&app.base, &child) {
                    Ok(session) => { let beside = !app.blank(); app.set_session_in_tab(session, beside) },
                    Err(error) => app.notice = format!("Could not open the worker's chat: {error}"),
                }
            } else { app.notice = "This worker has no chat of its own yet.".into(); }
        }
        _ => {}
    }
}

fn board_key(app: &mut App, event: &crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    if app.board.as_ref().is_some_and(|board| board.rooms_focus) { rooms_key(app, event); return; }
    let count = crate::board::selected(app).is_some() as usize;
    let cards = crate::board::cards(app);
    let rooms_present = app.rooms.as_ref().is_some_and(|rooms| !rooms.rooms.is_empty());
    let Some(board) = &mut app.board else { return };
    let total = crate::board::for_column(&cards, board.column_id()).len();
    match event.code {
        KeyCode::Tab => if rooms_present { board.rooms_focus = true; },
        KeyCode::Left | KeyCode::Char('h') => board.column = board.column.saturating_sub(1),
        KeyCode::Right | KeyCode::Char('l') => board.column = (board.column + 1).min(2),
        KeyCode::Up | KeyCode::Char('k') => board.cursor = board.cursor.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => board.cursor = (board.cursor + 1).min(total.saturating_sub(1)),
        KeyCode::Char('f') => crate::board::cycle_project(app),
        KeyCode::Char('r') => board.pr = (board.pr + 1) % awui_view::dashboard::PR_FILTERS.len(),
        KeyCode::Enter | KeyCode::Char('o') if count > 0 => crate::board::open_selected(app),
        _ => {}
    }
    crate::board::clamp(app);
}

fn rooms_key(app: &mut App, event: &crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    let Some(rooms) = &mut app.rooms else { return };
    let open = rooms.open.is_some();
    if open {
        match event.code {
            KeyCode::Up | KeyCode::Char('k') => crate::page::scroll(&app.page, -1),
            KeyCode::Down | KeyCode::Char('j') => crate::page::scroll(&app.page, 1),
            KeyCode::Home => crate::page::scroll(&app.page, isize::MIN),
            KeyCode::End => crate::page::scroll(&app.page, isize::MAX),
            KeyCode::PageUp => crate::page::scroll(&app.page, -10),
            KeyCode::PageDown => crate::page::scroll(&app.page, 10),
            KeyCode::Char('m') => { rooms.composing = true; rooms.submit_ready = false; }
            KeyCode::Char('r') => crate::board::open_room(app),
            _ => {}
        }
        return;
    }
    let count = rooms.rooms.len();
    match event.code {
        KeyCode::Tab => if let Some(board) = &mut app.board { board.rooms_focus = false; },
        KeyCode::Up | KeyCode::Char('k') => rooms.selected = rooms.selected.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => rooms.selected = (rooms.selected + 1).min(count.saturating_sub(1)),
        KeyCode::Home => rooms.selected = 0,
        KeyCode::End => rooms.selected = count.saturating_sub(1),
        KeyCode::PageUp => crate::page::scroll(&app.page, -10),
        KeyCode::PageDown => crate::page::scroll(&app.page, 10),
        KeyCode::Enter | KeyCode::Char('o') => crate::board::open_room(app),
        KeyCode::Char('m') if rooms.open.is_some() => { rooms.composing = true; rooms.submit_ready = false; }
        KeyCode::Char('r') => if rooms.open.is_some() { crate::board::open_room(app); } else { crate::board::open(app, true); },
        _ => {}
    }
}

fn team_key(app: &mut App, event: &crossterm::event::KeyEvent) {
    use crossterm::event::KeyCode;
    let rows = crate::team::rows(app);
    let Some(team) = &mut app.team else { return };
    let at = team.selected.min(rows.len().saturating_sub(1));
    let selected = rows.get(at).cloned();
    match event.code {
        KeyCode::Up | KeyCode::Char('k') => team.selected = awui_view::tui_tasks::move_row(rows.len(), at, -1),
        KeyCode::Down | KeyCode::Char('j') => team.selected = awui_view::tui_tasks::move_row(rows.len(), at, 1),
        KeyCode::PageUp => team.selected = awui_view::tui_tasks::move_row(rows.len(), at, -10),
        KeyCode::PageDown => team.selected = awui_view::tui_tasks::move_row(rows.len(), at, 10),
        KeyCode::Home => team.selected = 0,
        KeyCode::End => team.selected = rows.len().saturating_sub(1),
        KeyCode::Left | KeyCode::Char('h') | KeyCode::Right | KeyCode::Char('l') => {
            let open = matches!(event.code, KeyCode::Right | KeyCode::Char('l'));
            if let Some(bot) = selected.map(|row| match row { awui_view::tui_tasks::TeamRow::Bot { bot, .. } | awui_view::tui_tasks::TeamRow::Thread { bot, .. } => bot }) {
                team.folded = awui_view::tui_tasks::team_fold(&team.folded, &awui_view::tui_tasks::team_bot_key(&bot), open);
            }
        }
        KeyCode::Char('r') => crate::team::refresh(app, false),
        KeyCode::Enter => if let Some(row) = selected {
            match row { awui_view::tui_tasks::TeamRow::Bot { .. } => crate::team::toggle(app, &row), awui_view::tui_tasks::TeamRow::Thread { thread, .. } => crate::team::open_thread(app, &thread) }
        },
        _ => {}
    }
    if let Some(team) = &mut app.team { team.selected = team.selected.min(rows.len().saturating_sub(1)); }
}

fn undo_key(app: &mut App, event: &crossterm::event::KeyEvent, _viewport: usize) {
    use crossterm::event::KeyCode;
    let Some(undo) = &mut app.undo else { return };
    match event.code {
        KeyCode::Up | KeyCode::Char('k') => undo.selected = undo.selected.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => undo.selected = (undo.selected + 1).min(undo.files.len().saturating_sub(1)),
        KeyCode::Char(' ') => crate::undo::toggle(app),
        KeyCode::Enter if undo.confirming => crate::undo::restore(app),
        KeyCode::Enter => { undo.confirming = true; }
        KeyCode::Home => undo.selected = 0,
        KeyCode::End => undo.selected = undo.files.len().saturating_sub(1),
        _ => {}
    }
}

/// A click on a row of the open pane's list selects it.
pub fn pick(app: &mut App, index: usize) {
    match app.pane {
        Some(PaneKind::Delegated) => if let Some(pane) = &mut app.pane_delegated { pane.selected = index; },
        Some(PaneKind::Team) => if let Some(team) = &mut app.team { team.selected = index; },
        Some(PaneKind::Undo) => if let Some(undo) = &mut app.undo { undo.selected = index; },
        // Each column numbers its cards from its own thousand, and the rooms come after them.
        Some(PaneKind::Board) => if let Some(board) = &mut app.board {
            board.rooms_focus = index >= ROOMS;
            if board.rooms_focus { if let Some(rooms) = &mut app.rooms { rooms.selected = index - ROOMS; } }
            else { board.column = index / COLUMN; board.cursor = index % COLUMN; }
        },
        None => {}
    }
}
const COLUMN: usize = 1_000;
const ROOMS: usize = 3 * COLUMN;

pub fn draw(frame: &mut ratatui::Frame, app: &mut App, area: Rect) {
    let view = match app.pane {
        Some(PaneKind::Delegated) => delegated_view(app),
        Some(PaneKind::Board) if app.rooms.as_ref().is_some_and(|rooms| rooms.open.is_some()) => room_view(app),
        Some(PaneKind::Board) => { board_draw(frame, app, area); return; }
        Some(PaneKind::Team) => team_view(app),
        Some(PaneKind::Undo) => undo_view(app),
        None => return,
    };
    crate::page::draw(frame, app, area, &view);
}

fn plural(count: usize, one: &str) -> String { format!("{count} {one}{}", if count == 1 { "" } else { "s" }) }

fn delegated_view(app: &App) -> WorkView {
    let mut page = WorkView::new("Delegated work").keys("↑↓ move   o open chat   x cancel   r refresh   Esc back");
    let Some(pane) = &app.pane_delegated else { return page };
    let items = crate::delegated::items(app);
    let now = crate::app::now_ms() as f64;
    let (runs, _, jobs) = crate::delegated::summary(app);
    page.right = [(pane.tasks.as_ref().map_or(0, Vec::len), "worker"), (runs, "agent run"), (jobs, "job")].into_iter().filter(|(count, _)| *count > 0).map(|(count, word)| plural(count, word)).collect::<Vec<_>>().join(" · ");
    if let Some(title) = &pane.confirming { page.note = Some((format!("Cancel {title}? y yes · any other key keeps it"), Role::Warn)); }
    if let Some(progress) = awui_view::job_progress::job_progress(&items, app.status().working) {
        let line = awui_view::job_progress::job_line(&progress);
        page.push(vec![span(&line.label, Role::Accent)]).right = Some((line.meta, Role::Muted));
    }
    page.head("Workers");
    match &pane.tasks {
        None => { page.say("Reading this chat's workers…", Role::Muted); }
        Some(tasks) if tasks.is_empty() => { page.say("This chat has delegated nothing. Its workers appear here when its agent starts one.", Role::Muted); }
        _ => {}
    }
    for (index, task) in pane.rows(now, |id| app.harness_name(id)).into_iter().enumerate() {
        let selected = index == pane.selected;
        if selected { page.focus = Some(page.rows.len()); }
        let row = page.push(vec![span(&task.title, Role::Text), span(&format!("  {}", task.meta), Role::Muted)]).pick_at(index);
        row.right = Some((task.word.to_string(), if task.finished { Role::Muted } else { Role::Accent }));
        for (text, role) in [(task.line, Role::Muted), (task.scope, Role::Muted), (task.guard, Role::Warn)] { if let Some(text) = text { page.push(vec![span(&format!("  {text}"), role)]).wrap = Some(2); } }
        if selected {
            let text = task.task.result.as_ref().and_then(|result| result.error.as_ref().or(Some(&result.final_text))).or(task.task.activity.as_ref()).or(task.task.asking.as_ref()).filter(|text| !text.is_empty()).map_or("Nothing reported yet.", String::as_str);
            for line in text.lines().take(10) { page.push(vec![span("│ ", Role::Muted), span(line, Role::Text)]).wrap = Some(2); }
        }
    }
    let entries = awui_view::context_panel::run_entries(&items);
    if !entries.is_empty() { page.head("Agent runs"); }
    for run in entries {
        let role = if run.failed == Some(true) { Role::Danger } else { Role::Muted };
        page.push(vec![span(if run.label.is_empty() { &run.agent } else { &run.label }, Role::Text), span(&format!("  {}", run.activity.unwrap_or_default()), Role::Muted)]).right = Some((run.status.to_string(), role));
    }
    let jobs = awui_view::jobs::chat_jobs(&items);
    if !jobs.is_empty() { page.head("Background jobs"); }
    for job in jobs {
        let word = |key: &str| job.get(key).and_then(serde_json::Value::as_str);
        let elapsed = awui_view::jobs::job_elapsed(&job, now).map(|span| awui_view::turn_time::format_span(span).to_string());
        let facts = [Some(job.status().to_string()), word("stage").map(str::to_owned), elapsed].into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        page.push(vec![span(word("title").or_else(|| word("label")).unwrap_or(job.id()), Role::Text)]).right = Some((facts, Role::Muted));
        for block in crate::delegated::job_blocks(&job) { page.push(vec![span(&format!("│ {block}"), Role::Muted)]); }
        if let Some(progress) = word("output").and_then(awui_view::output_facts::test_progress) {
            page.push(vec![span(&format!("│ {}{} · {} failed  {}", progress.done, progress.rest(), progress.failed, progress.current.as_deref().unwrap_or_default()), if progress.failed > 0.0 { Role::Danger } else { Role::Muted })]);
        }
    }
    let cards = items.iter().filter_map(|item| match item {
        awui_view::turns::ChatItem::Tool(tool) => awui_view::orchestration_card::orchestration_card(&awui_view::orchestration_card::ToolResult { name: tool.name.clone(), args: tool.args.clone(), output: tool.output.clone(), truncated: tool.truncated }, ""),
        _ => None,
    }).collect::<Vec<_>>();
    if !cards.is_empty() { page.head("What the agent asked for"); }
    for card in cards {
        page.push(vec![span(&card.heading, Role::Text)]).right = Some((card.facts.join(" · "), Role::Muted));
        for line in card.log.iter().flat_map(|log| log.lines()).take(8) { page.push(vec![span(&format!("│ {line}"), Role::Muted)]); }
    }
    page
}

/// Three equal columns, or the chosen one alone where three would not fit, with the rooms under them.
fn board_draw(frame: &mut ratatui::Frame, app: &App, area: Rect) {
    let Some(board) = &app.board else { return };
    let cards = crate::board::cards(app);
    let pr = awui_view::dashboard::PR_FILTER_LABELS.get(board.pr).map_or("", |(_, label)| label);
    let mut page = WorkView::new("Agents").keys("←→ column   ↑↓ card   Enter open   f project   r pull requests   Tab rooms   Esc back");
    page.right = format!("{} · {pr}", board.project.as_deref().map_or("every project".into(), |id| crate::board::project_name(app, id)));
    let body = crate::page::chrome(frame, app, area, &page);
    let rooms = app.rooms.as_ref().filter(|rooms| !rooms.rooms.is_empty()).map(|rooms| {
        let mut view = WorkView::new("rooms");
        view.head("Rooms").right = Some((rooms.rooms.len().to_string(), Role::Muted));
        for (index, room) in rooms.rooms.iter().enumerate() {
            if board.rooms_focus && index == rooms.selected { view.focus = Some(view.rows.len()); }
            let row = view.push(vec![span(&room.name, Role::Text), span(&format!("  {}", room.topic.as_deref().unwrap_or("")), Role::Muted)]).pick_at(ROOMS + index);
            row.right = Some((format!("{} · {}{}", plural(room.member_count as usize, "member"), room.status, if room.pending_count > 0.0 { format!(" · {} waiting", room.pending_count) } else { String::new() }), if room.status == "waiting" { Role::Warn } else { Role::Muted }));
        }
        view
    });
    let below = rooms.as_ref().map_or(0, |view| (view.rows.len() as u16).min(body.height / 3));
    let above = Rect { height: body.height.saturating_sub(below + u16::from(below > 0)), ..body };
    let columns = awui_view::dashboard::BOARD_COLUMNS.into_iter().enumerate().filter(|(index, _)| area.width >= 96 || *index == board.column).collect::<Vec<_>>();
    let gaps = columns.len() as u16 - 1;
    let each = above.width.saturating_sub(gaps) / columns.len() as u16;
    let mut x = above.x;
    let extra = above.width.saturating_sub(gaps) % columns.len() as u16;
    let (alone, parked) = (columns.len() == 1, Default::default());
    for (index, column) in columns {
        let title = awui_view::dashboard::BOARD_TITLES[column as usize].1;
        let list = crate::board::for_column(&cards, column);
        let mut view = WorkView::new(title);
        let name = |at: usize| awui_view::dashboard::BOARD_TITLES.get(at).map_or(String::new(), |(_, title)| title.to_string());
        let head = view.push(vec![bold(title, if list.is_empty() { Role::Muted } else { Role::Text })]);
        head.right = Some((if alone { format!("{} · {}", list.len(), [index.checked_sub(1).map(|at| format!("‹ {}", name(at))), (index < 2).then(|| format!("{} ›", name(index + 1)))].into_iter().flatten().collect::<Vec<_>>().join("  ")) } else { list.len().to_string() }, Role::Muted));
        for (at, card) in list.iter().enumerate() {
            if at > 0 { view.blank(); }
            if !board.rooms_focus && board.column == index && board.cursor == at { view.focus = Some(view.rows.len()); }
            let asking = card.session.asking == Some(true);
            view.push(vec![span(&crate::board::session_title(&card.session), Role::Text)]).pick_at(index * COLUMN + at);
            view.push(vec![span(&[app.harness_name(&card.session.harness_id), crate::board::project_name(app, &card.session.workspace_id)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · "), Role::Muted)]);
            if let Some(detail) = crate::board::card_detail(&card.session).lines().next().filter(|text| !text.is_empty()) { view.push(vec![span(detail, if asking { Role::Warn } else { Role::Muted })]); }
            for (last, child) in card.children.iter().enumerate().map(|(at, child)| (at + 1 == card.children.len(), child)) {
                view.push(vec![span(if last { "└ " } else { "├ " }, Role::Muted), span(&crate::board::session_title(child), Role::Muted)]).right = child.lineage.as_ref().and_then(|lineage| lineage.role.clone()).map(|role| (role, Role::Muted));
            }
        }
        if list.is_empty() { view.say(awui_view::dashboard::BOARD_EMPTY[column as usize].1, Role::Muted); }
        let width = each + u16::from((index as u16) < extra);
        // Each column keeps its own place; only the chosen one follows the selection.
        crate::page::list(frame, app, Rect { x, width, ..above }, &view, if board.column == index { &app.page } else { &parked });
        x += width + 1;
    }
    if let Some(view) = rooms { crate::page::list(frame, app, Rect::new(body.x, body.bottom() - below, body.width, below), &view, &Default::default()); }
}

fn room_view(app: &App) -> WorkView {
    let Some(rooms) = &app.rooms else { return WorkView::default() };
    let mut page = WorkView::new("Room").keys("↑↓ scroll   m message   r refresh   Esc rooms");
    let word = |record: &serde_json::Value, key: &str| record.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
    if let Some(state) = &rooms.state {
        page.title = state.room.get("name").and_then(serde_json::Value::as_str).unwrap_or(&state.room_id).to_owned();
        if !state.queued.is_empty() { page.right = format!("{} queued", state.queued.len()); }
        for record in &state.records {
            page.blank();
            match word(record, "kind").as_str() {
                "user" => for line in word(record, "text").lines() { page.say(line, Role::Text).mark("❯", Role::Accent); },
                "bot_run" => {
                    let member = awui_view::room_state::find_member(Some(&state.room), &word(record, "memberId"));
                    page.push(vec![bold(member.as_ref().and_then(|member| member.get("name")).and_then(serde_json::Value::as_str).unwrap_or("worker"), Role::Text)]).right = Some((word(record, "status"), Role::Muted));
                    for item in record.get("items").and_then(serde_json::Value::as_array).into_iter().flatten() {
                        for line in word(item, "text").lines() { page.say(line, Role::Text); }
                        for line in word(item, "output").lines().take(8) { page.push(vec![span(&format!("│ {line}"), Role::Muted)]); }
                    }
                }
                "notice" => { page.say(&word(record, "text"), Role::Warn).mark("!", Role::Warn); }
                "consultation" => { page.say(&format!("Asked the room: {}", word(record, "question")), Role::Muted); }
                _ => {}
            }
        }
        if let Some(turn) = &state.active_turn { page.blank(); page.push(vec![span("Answering now", Role::Accent)]).right = Some((word(turn, "state"), Role::Muted)); }
    }
    if rooms.composing {
        page.blank();
        page.input("Message: ", &crate::config::Draft { text: rooms.draft.clone(), cursor: rooms.draft.len() }, "@name asks one member", None);
        page.keys = "Enter review   Esc cancel".into();
        if rooms.submit_ready { page.note = Some(("Enter again posts this message · Esc cancels".into(), Role::Warn)); }
    }
    page
}

fn team_view(app: &App) -> WorkView {
    let mut page = WorkView::new("Team").keys("↑↓ move   Enter open   ←→ fold   r refresh   Esc back");
    let Some(team) = &app.team else { return page };
    match &team.model { Some(model) => page.right = awui_view::tui_tasks::team_counts(model), None => { page.say("Reading this server's bots and threads…", Role::Muted); } }
    let rows = crate::team::rows(app);
    if team.model.is_some() && rows.is_empty() { page.say(awui_view::team::TEAM_EMPTY_WORDS, Role::Muted); }
    for (index, item) in rows.into_iter().enumerate() {
        match item {
            awui_view::tui_tasks::TeamRow::Bot { key, bot } => {
                page.blank();
                if index == team.selected { page.focus = Some(page.rows.len()); }
                let row = page.push(vec![span(if team.folded.contains(&key) { "▸ " } else { "▾ " }, Role::Muted), bold(&bot.name, Role::Text), span(&bot.role.as_deref().map(|role| format!("  {role}")).unwrap_or_default(), Role::Muted)]).pick_at(index);
                row.right = Some((plural(bot.threads.len(), "thread"), Role::Muted));
                let facts = awui_view::tui_tasks::bot_facts(&bot);
                if !facts.is_empty() { page.push(vec![span(&format!("  {facts}"), Role::Muted)]); }
            }
            awui_view::tui_tasks::TeamRow::Thread { thread, .. } => {
                if index == team.selected { page.focus = Some(page.rows.len()); }
                let (state, role) = if thread.session.asking == Some(true) { ("needs you", Role::Warn) } else if awui_view::session_groups::is_working(thread.session.status.as_ref()) { ("working", Role::Accent) } else { ("", Role::Muted) };
                let facts = [state.to_owned(), awui_view::tui_tasks::thread_facts(&thread)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
                page.push(vec![span("  ", Role::Muted), span(&awui_view::tui_tasks::thread_name(&thread), Role::Text)]).pick_at(index).right = Some((facts, role));
            }
        }
    }
    page
}

fn undo_view(app: &App) -> WorkView {
    let Some(undo) = &app.undo else { return WorkView::default() };
    let mut page = WorkView::new(format!("Undo file changes from message {} on", undo.turn)).keys("↑↓ move   Space tick   Enter review   Esc back");
    if undo.files.is_empty() { page.say("No file differs from how it was before that message.", Role::Muted); return page.keys("Esc back"); }
    page.right = format!("{} of {}", crate::undo::ticked(undo).len(), undo.files.len());
    page.say("These files go back to how they were before it. The agent is not told.", Role::Muted);
    page.blank();
    for (index, file) in undo.files.iter().enumerate() {
        let tick = !undo.skipped.contains(&file.path);
        if index == undo.selected { page.focus = Some(page.rows.len()); }
        page.push(vec![span(if tick { "[x] " } else { "[ ] " }, if tick { Role::Accent } else { Role::Muted }), span(&file.path, if tick { Role::Text } else { Role::Muted })]).pick_at(index)
            .right = Some((crate::undo::change_words(&file.change).to_string(), if tick && file.change == "delete" { Role::Danger } else { Role::Muted }));
    }
    if undo.confirming { page.note = Some((format!("Enter again restores {} · Esc cancels", plural(crate::undo::ticked(undo).len(), "file")), Role::Warn)); }
    page
}

#[cfg(test)]
mod server_tests {
    use super::*;
    use std::io::{Read, Write};

    fn respond(listener: std::net::TcpListener, bodies: Vec<String>) -> Vec<String> {
        let out = bodies.into_iter().filter_map(|body| {
            let (mut socket, _) = listener.accept().expect("scripted accept");
            socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok()?;
            let mut request = Vec::new();
            loop {
                let mut part = [0_u8; 4096];
                let bytes = socket.read(&mut part).expect("request read");
                request.extend_from_slice(&part[..bytes]);
                let delimiter = request.windows(4).position(|window| window == b"\r\n\r\n");
                let Some(header_end) = delimiter else { if bytes == 0 || request.len() >= 64_768 { break; } else { continue; } };
                let header = String::from_utf8_lossy(&request[..header_end]);
                let body_len = header.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok()).flatten()
                }).unwrap_or(0);
                if bytes == 0 || request.len() >= header_end + 4 + body_len || request.len() >= 64_768 { break; }
            }
            let head = String::from_utf8_lossy(&request).to_string();
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            socket.write_all(response.as_bytes()).ok()?;
            Some(head)
        }).collect::<Vec<_>>();
        out
    }
    #[test]
    fn cancellation_posts_the_selected_worker_once() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let reader = std::thread::spawn(move || respond(listener, vec![r#"{"task":{"id":"t1","state":"result_available","outcome":"cancelled"}}"#.into()]));
        let mut app = { let value = serde_json::json!({"status":"idle","items":[]}); let mut app = App::recorded(value.clone()); app.session = Some(awui_view::session::Session::recorded(&base, "recorded", value)); app.client = awui_client::Client::new(&base).unwrap(); app };
        app.base = base;
        app.pane = Some(PaneKind::Delegated);
        app.pane_delegated = Some(crate::delegated::Delegated { tasks:Some(vec![awui_view::delegated_tasks::DelegatedTaskView { id:"t1".into(), title:"Worker".into(), state:"working".into(), ..Default::default() }]), ..Default::default() });
        for key in ['x', 'y'] { handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Char(key), crossterm::event::KeyModifiers::NONE), 20); }
        let requests = reader.join().unwrap();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].starts_with("POST /api/chats/recorded/tasks/t1/cancel "), "{}", requests[0]);
        assert!(app.notice.contains("Cancellation requested"), "notice={}", app.notice);
    }

    #[test]
    fn room_messages_carry_resolved_member_ids_not_text_mentions() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let snapshot = serde_json::json!({"room":{"id":"r1","name":"Parser review","members":[{"id":"m1","handle":"atlas","enabled":true,"rank":0}]},"records":[],"lastEventId":1});
        let reader = std::thread::spawn(move || respond(listener, vec![r#"{"id":"turn1","state":"queued"}"#.into(), serde_json::to_string(&snapshot).unwrap()]));
        let mut app = { let value = serde_json::json!({"status":"idle","items":[]}); let mut app = App::recorded(value.clone()); app.session = Some(awui_view::session::Session::recorded(&base, "recorded", value)); app.client = awui_client::Client::new(&base).unwrap(); app };
        app.base = base;
        app.pane = Some(PaneKind::Board);
        let initial = serde_json::json!({"room":{"id":"r1","name":"Parser review","members":[{"id":"m1","handle":"atlas","enabled":true,"rank":0}]},"records":[],"lastEventId":1});
        app.rooms = Some(crate::board::Rooms { rooms:vec![awui_view::dashboard::RoomSummary { id:"r1".into(), ..Default::default() }], open:Some("r1".into()), state:awui_view::room_state::apply_events(None, &[serde_json::json!({"type":"snapshot", "snapshot":initial})]), draft:"inspect @atlas".into(), composing:true, submit_ready:true, ..Default::default() });
        handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE), 20);
        let requests = reader.join().unwrap();
        assert!(requests[0].starts_with("POST /api/rooms/r1/messages "), "{}", requests[0]);
        assert!(requests[0].contains("\"text\":\"inspect @atlas\""), "{}", requests[0]);
        assert!(requests[0].contains("\"mentions\":[\"m1\"]"), "{}", requests[0]);
        assert!(requests[0].contains("idempotency-key:"), "{}", requests[0]);
    }

    #[test]
    fn a_checkpoint_restore_posts_selected_paths_and_keeps_its_unchecked_ones_out() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let reader = std::thread::spawn(move || respond(listener, vec![r#"{"files":[{"path":"src/a.rs","change":"restore"}],"undo":"tree-123"}"#.into(), r#"{"files":[{"path":"src/a.rs","change":"restore"}]}"#.into()]));
        let mut app = { let value = serde_json::json!({"status":"idle","items":[]}); let mut app = App::recorded(value.clone()); app.session = Some(awui_view::session::Session::recorded(&base, "recorded", value)); app.client = awui_client::Client::new(&base).unwrap(); app };
        app.base = base;
        app.pane = Some(PaneKind::Undo);
        app.undo = Some(crate::undo::Undo { turn:4, files:vec![crate::undo::CheckpointFile { path:"src/a.rs".into(), change:"restore".into() }, crate::undo::CheckpointFile { path:"src/b.rs".into(), change:"delete".into() }], skipped:["src/b.rs".into()].into(), confirming:true, ..Default::default() });
        crate::undo::restore(&mut app);
        assert_eq!(app.undo_receipt.as_ref().map(|receipt| receipt.tree.as_str()), Some("tree-123"), "notice={}", app.notice);
        crate::undo::put_back(&mut app);
        let requests = reader.join().unwrap();
        assert!(requests[0].starts_with("POST /api/chats/recorded/checkpoints/4/restore "), "{}", requests[0]);
        assert!(requests[0].contains("\"paths\":[\"src/a.rs\"]"), "{}", requests[0]);
        assert!(!requests[0].contains("src/b.rs"), "{}", requests[0]);
        assert!(requests[1].starts_with("POST /api/chats/recorded/checkpoints/put-back "), "{}", requests[1]);
        assert!(requests[1].contains("\"tree\":\"tree-123\""), "{}", requests[1]);
        assert!(app.undo_receipt.is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| crate::view::draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height).map(|row| (0..buffer.area.width).map(|col| buffer.cell((col, row)).map(|cell| cell.symbol()).unwrap_or(" ")).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn team_draws_bots_threads_and_refuses_web_only_chats() {
        let model = awui_view::team::build_team(&awui_view::team::BuildTeamInput {
            bots: Some(vec![awui_view::session_groups::BotProfile { id:"bot".into(), name:"Scout".into(), harness_id:Some("fake".into()), role:Some("researcher".into()), ..Default::default() }]),
            sessions: vec![awui_view::session_groups::ProjectSession { id:"thread".into(), title:"Review the parser".into(), harness_id:"fake".into(), workspace_id:"w".into(), bot:Some("bot".into()), ..Default::default() }], ..Default::default()
        });
        let mut app = App::recorded(serde_json::json!({}));
        app.team = Some(crate::team::Team { model:Some(model), ..Default::default() });
        app.pane = Some(PaneKind::Team);
        let text = screen(&mut app, 115, 20);
        assert!(text.contains("Scout  researcher") && text.contains("1 thread"), "{text}");
        assert!(text.contains("Review the parser"), "{text}");
        handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Enter, crossterm::event::KeyModifiers::NONE), 20);
        assert!(app.team.as_ref().unwrap().folded.contains("bot:bot"));
        let text = screen(&mut app, 115, 14);
        assert!(!text.contains("Review the parser"), "a folded bot hides its thread: {text}");
        let mut thread = app.team.as_ref().unwrap().model.as_ref().unwrap().bots[0].threads[0].clone();
        thread.session.harness_id = "awui".into();
        let harnesses: Vec<awui_client::HarnessStatus> = serde_json::from_value(serde_json::json!([{"id":"awui", "displayName":"Awui", "available":true, "capabilities":{"webOnly":true}, "accent":"link"}])).unwrap();
        let reason = awui_view::tui_tasks::open_thread_reason(&harnesses, &thread);
        assert_eq!(reason.as_deref(), Some("Awui chats open in the web UI"));
    }

    #[test]
    fn a_work_pane_keeps_its_keys_when_another_pane_is_open_under_it() {
        let mut app = App::recorded(serde_json::json!({}));
        app.work_pane = Some(crate::app::WorkPane::Git(crate::git_pane::State { status: Some(awui_view::git_words::GitStatus::default()), ..Default::default() }));
        app.pane = Some(PaneKind::Undo);
        app.undo = Some(crate::undo::Undo::default());
        assert!(!handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE), 20));
        assert!(app.undo.is_some());
    }
    #[test]
    fn room_transcript_and_mentions_draw_and_confirm_before_sending() {
        let mut app = App::recorded(serde_json::json!({}));
        app.pane = Some(PaneKind::Board);
        let snapshot = serde_json::json!({"room":{"id":"r1","name":"Parser review","members":[{"id":"m1","handle":"atlas","enabled":true,"rank":0}]},"records":[
            {"kind":"user","id":"u1","seq":1,"text":"please inspect the parser @atlas"},
            {"kind":"bot_run","id":"run1","seq":2,"memberId":"m1","invocationId":"i1","status":"running","items":[{"kind":"assistant","id":"a1","text":"I found the issue","thinking":"","streaming":false}]}
        ]});
        app.rooms = Some(crate::board::Rooms { rooms: vec![Default::default()], open: Some("r1".into()), state: awui_view::room_state::apply_events(None, &[serde_json::json!({"type":"snapshot", "snapshot":snapshot})]), composing: true, draft: "review @atlas".into(), submit_ready: true, ..Default::default() });
        let text = screen(&mut app, 112, 24);
        assert!(text.contains("please inspect the parser @atlas"), "{text}");
        assert!(text.contains("I found the issue"), "{text}");
        assert!(text.contains("Enter again posts"), "{text}");
        handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE), 20);
        assert!(!app.rooms.as_ref().unwrap().composing);
        assert_eq!(app.rooms.as_ref().unwrap().draft, "review @atlas");
        for _ in 0..7 { handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Down, crossterm::event::KeyModifiers::NONE), 20); }

        handle_key(&mut app, &crossterm::event::KeyEvent::new(crossterm::event::KeyCode::Esc, crossterm::event::KeyModifiers::NONE), 20);
        assert!(app.rooms.as_ref().unwrap().open.is_none());
    }

    #[test]
    fn board_rooms_and_undo_draw_their_current_states() {
        let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").unwrap(), serde_json::from_value(serde_json::json!({
            "workspaces":[{"id":"w","name":"alpha","path":"/tmp/p"}],
            "sessions":[{"id":"s","harnessId":"fake","title":"Needs a review","workspaceId":"w","asking":true,"liveChatId":"parent"}]
        })).unwrap(), crate::theme::Theme::default(), String::new());
        app.board = Some(crate::board::Board::default());
        app.pane = Some(PaneKind::Board);
        app.rooms = Some(crate::board::Rooms { rooms: vec![awui_view::dashboard::RoomSummary { id:"r".into(), name:"Parser".into(), status:"running".into(), workspace_id:"w".into(), member_count:2.0, ..Default::default() }], ..Default::default() });
        let text = screen(&mut app, 110, 27);
        assert!(text.contains("Needs a review"), "{text}");
        assert!(text.contains("Parser"), "{text}");
        app.undo = Some(crate::undo::Undo { turn:2, files:vec![crate::undo::CheckpointFile { path:"src/parser.rs".into(), change:"restore".into() }], ..Default::default() });
        app.pane = Some(PaneKind::Undo);
        let text = screen(&mut app, 110, 14);
        assert!(text.contains("Undo file changes from message 2"), "{text}");
        assert!(text.contains("[x] src/parser.rs") && text.contains("put back"), "{text}");
    }
}
