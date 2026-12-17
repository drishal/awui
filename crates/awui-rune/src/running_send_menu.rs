//! The running composer's caret menu (`RunningSendRow.tsx`). One list of
//! choices feeds both pointer and keyboard activation, with a real frame Tx.
use rune::{Align, El, Side, col, text};
use crate::{State, icons, theme, menus_ui::{anchored, item_tx, menu_up}};
use crate::composer_send::{SendMode, MAX_MESSAGE_CHARS};

#[derive(Clone)]
enum Action {
    Send(SendMode),
    Handoffs,
    Then,
    Handoff(String),
    StopAndSend,
}

/// Every action is one row; a separate Handoffs submenu keeps the main list tidy.
fn actions(s: &State) -> Vec<(String, String, &'static str, bool, Action)> {
    let enabled = s.composer.sending == false && s.session.as_ref().and_then(|session| session.value["status"].as_str()) != Some("stopping");
    let mut rows = Vec::new();
    for (id, label, mode) in [("steer", "Steer now", SendMode::Steer), ("queue", "Queue (follow-up)", SendMode::FollowUp)] {
        let supported = mode == SendMode::Steer && s.supports_steer() || mode == SendMode::FollowUp && s.supports_follow_up();
        let note = if !supported { "Unavailable" } else if s.effective_followup() == mode { "Default" } else { "One time" };
        rows.push((format!("send-action-{id}"), label.into(), note, enabled && supported, Action::Send(mode)));
    }
    let visible_prose = crate::composer_send::image_only_text(&s.draft.text, &s.composer.refs);
    let draft = !visible_prose.is_empty() && s.draft.text.len() <= MAX_MESSAGE_CHARS;
    // Then expands the choices; only its after-run send owns Ctrl+Shift+Enter.
    rows.push(("send-action-then".into(), "Then…".into(), "", enabled && draft, Action::Handoffs));
    if s.composer.then_menu {
        let name = s.composer.last_handoff.as_ref().map_or_else(|| "Then, after the run".into(), |id| format!("Then, after the run → {}", crate::chain_ui::harness_name(s, id)));
        rows.push(("send-action-chain".into(), name, "Ctrl+Shift+Enter", enabled && draft, Action::Then));
        for h in &s.harnesses {
            if !h.available || Some(h.id.as_str()) == s.session.as_ref().and_then(|session| session.value["harnessId"].as_str()) || h.capabilities.read_only_harness { continue; }
            rows.push((format!("send-handoff-{}", h.id), h.display_name.clone(), "With this message", true, Action::Handoff(h.id.clone())));
        }
    }
    rows.push(("send-action-stop-send".into(), "Stop and send".into(), "Interrupt this run", enabled && draft, Action::StopAndSend));
    rows
}

/// A keyboard Enter must do exactly what the corresponding pointer press does.
pub fn activate(s: &mut State, tx: &mut rune::Tx) {
    let Some((_, _, _, enabled, action)) = actions(s).get(s.composer.send_menu_index).cloned() else { return; };
    if !enabled { return; }
    match action {
        Action::Send(mode) => { s.send_mode(mode, tx); s.close_pops(); }
        Action::Handoffs => { s.composer.then_menu = !s.composer.then_menu; s.composer.send_menu_index = 3; }
        Action::Then => { crate::chain_ui::add_then(s); s.close_pops(); }
        Action::Handoff(id) => { crate::chain_ui::add_handoff(s, &id); s.close_pops(); }
        Action::StopAndSend => { s.send_stop_and_send(tx); s.close_pops(); }
    }
}

/// One menu surface at a time, both stacked on the caret as the web's hand-off submenu is.
fn surface(s: &State, key: &str, anchor: &str) -> El {
    col().key(key.to_string()).role("menu").label(if key == "running-send-menu" { "Send actions" } else { "Then hand off to" })
        .anchored(anchor.to_string(), Side::Top, Align::End, 6.0)
        .w((crate::ui::window_width() - 24.0).min(340.0)).padding(6.0).gap(2.0).radius(12.0)
        .fill(s.theme.raised()).border(1.0, s.theme.hairline())
        .shadow(16.0, 28.0, s.theme.bg.alpha(0.55))
        .focus_group()
        .on_escape(|s: &mut State, tx: &mut rune::Tx| {
            if s.composer.then_menu { s.composer.then_menu = false; s.composer.send_menu_index = 2; }
            else { s.close_pops(); }
            tx.return_focus(if s.composer.send_menu { "send-action-then" } else { "seg-send-more" }, true);
        })
        .on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| {
            let last = actions(s).len().saturating_sub(1);
            match key.key {
                rune::Key::Down => { s.composer.send_menu_index = (s.composer.send_menu_index + 1).min(last); }
                rune::Key::Up => { s.composer.send_menu_index = s.composer.send_menu_index.saturating_sub(1); }
                rune::Key::Home => { s.composer.send_menu_index = 0; }
                rune::Key::End => { s.composer.send_menu_index = last; }
                rune::Key::Enter => activate(s, tx),
                _ => return false,
            }
            true
        })
}

pub fn menu(s: &State, layer: &mut Vec<El>) {
    let t = &s.theme;
    let actions = actions(s);
    let mut m = surface(s, "running-send-menu", "composer-card");
    for (index, (key, label, note, enabled, action)) in actions.iter().cloned().enumerate() {
        let selected = index == s.composer.send_menu_index;
        let next_action = action.clone();
        let row = item_tx(t, key, &label, note, false, enabled, move |s: &mut State, tx: &mut rune::Tx| {
            if !enabled { return; }
            match &next_action {
                Action::Send(mode) => { s.send_mode(*mode, tx); s.close_pops(); }
                Action::Handoffs => { s.composer.then_menu = !s.composer.then_menu; s.composer.send_menu_index = 3; }
                Action::Then => { crate::chain_ui::add_then(s); s.close_pops(); }
                Action::Handoff(id) => { crate::chain_ui::add_handoff(s, &id); s.close_pops(); }
                Action::StopAndSend => { s.send_stop_and_send(tx); s.close_pops(); }
            }
        }).focus_selected(selected);
        let row = if let Action::Handoffs = &action {
            row.child(crate::ui::icon("then-arrow", icons::CHEVRON_RIGHT, 13.0, t.muted))
        } else { row };
        let row = if matches!(action, Action::Handoffs) && !s.composer.then_menu {
            col().child(row).child(rune::row().key("then-note").w_full().px(10.0).pb(4.0)
                .child(text("After the run, even with the page closed").font(theme::label()).color(t.muted)))
        } else if matches!(action, Action::Then) {
            // The submenu's complete explanation belongs to the send following Then. Its wrapper
            // carries the sidebar's own inset; the label and helper share one left text edge.
            col().child(row).child(rune::row().key("then-note").w_full().px(10.0).pb(4.0)
                .child(text("After the run, even with the page closed, hand off to…").font(theme::label()).color(t.muted)))
        } else { col().child(row) };
        m = m.child(row);
    }
    layer.push(anchored(menu_up(m), "composer-card", Side::Top, Align::End, 6.0, true));
}
