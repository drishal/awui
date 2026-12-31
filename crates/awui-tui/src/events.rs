//! One owner for every terminal event. The binary and the scenario tests send keys, clicks and pastes
//! through here, so a test presses exactly what a person presses.
use crate::app::{App, PaneKey, WorkPane};
use crate::input::{Action, Focus, decide};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

pub fn key(app: &mut App, event: &KeyEvent) {
    if event.kind == KeyEventKind::Release { return; }
    // A message has been read once the next key is pressed; that key may leave its own.
    app.notice.clear();
    let viewport = app.viewport.1 as usize;
    // A held key may scroll or edit; it must not answer or leave twice.
    if event.kind == KeyEventKind::Repeat && app.request_route().is_some() && app.focus == Focus::Composer && !app.overlay() { return; }
    if app.pane.is_some() && crate::panes::handle_key(app, event, viewport) || crate::handle_key(app, event, viewport) { app.recompute(false); return; }
    let character = match event.code { KeyCode::Char(character) => Some(character), _ => None };
    let decision = decide(app.key_state(), &crate::key_name(event), character, event.modifiers.contains(KeyModifiers::CONTROL), app.status().working);
    app.focus = decision.focus;
    app.action(decision.action, viewport);
    app.recompute(false);
}

/// What the front-most drawn thing under the pointer does.
fn hit(app: &App, column: u16, row: u16) -> Option<Action> {
    app.hits.borrow().iter().rev().find(|(area, _)| area.contains((column, row).into())).map(|(_, action)| action.clone())
}

pub fn mouse(app: &mut App, event: &MouseEvent, sidebar_width: u16) {
    let viewport = app.viewport.1 as usize;
    let step = match event.kind { MouseEventKind::ScrollUp => -1, MouseEventKind::ScrollDown => 1, _ => 0 };
    if step != 0 {
        if let Some(WorkPane::Terminal(_)) = &app.work_pane { crate::workview::terminal::wheel(app, step < 0); return; }
        if app.palette.is_some() || app.picker.is_some() || app.handoff.is_some() { app.action(if step < 0 { Action::PickerPrevious } else { Action::PickerNext }, viewport); }
        else if app.show_help { app.action(Action::HelpScroll(step * 3), viewport); }
        // The file viewer reads its own window of lines; every other page scrolls under a resting selection.
        else if let Some(WorkPane::Files(_)) = &app.work_pane { app.action(Action::Pane(PaneKey::Move(step * 3)), viewport); }
        else if app.work_pane.is_some() || app.pane.is_some() { crate::page::scroll(&app.page, step as isize * 3); }
        else if app.sidebar_visible && event.column < sidebar_width { app.sidebar_scroll = app.sidebar_scroll.saturating_add_signed(step as i16 * 3); }
        else { app.action(Action::Scroll(step * 3), viewport); }
        return;
    }
    if matches!(event.kind, MouseEventKind::Down(MouseButton::Middle)) {
        match hit(app, event.column, event.row) { Some(Action::SwitchTab(index)) => app.close_tab_at(index), Some(Action::CloseTab) => app.close_tab(), _ => {} }
        return;
    }
    if !matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) { return; }
    if let Some(action) = hit(app, event.column, event.row) {
        if app.leader { app.action(Action::CloseOverlay, viewport); }
        app.action(action, viewport);
    }
}

pub fn paste(app: &mut App, text: &str) {
    if let Some(rooms) = app.rooms.as_mut().filter(|rooms| rooms.composing) {
        rooms.draft.push_str(if rooms.draft.is_empty() { text.trim_start() } else { text });
        rooms.submit_ready = false;
        return;
    }
    // The terminal wants one paste, in the program's bracketed mode, never a
    // character-by-character replay that would type over a full-screen app.
    if let Some(WorkPane::Terminal(state)) = &mut app.work_pane { state.paste(text); return; }
    let viewport = app.viewport.1 as usize;
    if app.work_pane.is_some() {
        for character in text.chars() { app.action(Action::Pane(if character == '\n' { PaneKey::Newline } else { PaneKey::Character(character) }), viewport); }
        return;
    }
    if app.palette.is_some() || app.picker.as_ref().is_some_and(|picker| picker.filter.is_some()) { app.action(Action::PalettePaste(text.into()), viewport); return; }
    if app.find.as_ref().is_some_and(|find| find.editing) { app.action(Action::FindPaste(text.into()), viewport); return; }
    // A paste never answers a request, and never types behind an overlay.
    if app.overlay() || app.pane.is_some() || app.request_route().is_some() { return; }
    app.focus = Focus::Composer;
    app.action(Action::Paste(text.into()), viewport);
}
