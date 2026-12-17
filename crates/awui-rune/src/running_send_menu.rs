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

const RUNNING_HANDOFFS: &str = "running-handoffs";

/// The menu’s own close also folds rather than switching a flat child list on or off.
fn close(s: &mut State, tx: &mut rune::Tx) {
    if s.composer.then_menu { crate::fold_give::start(s, RUNNING_HANDOFFS, false, tx); }
    s.close_pops();
}

fn toggle_then(s: &mut State, tx: &mut rune::Tx) {
    let open = !s.composer.then_menu;
    s.composer.then_menu = open;
    s.composer.send_menu_index = if open { 3 } else { 2 };
    crate::fold_give::start(s, RUNNING_HANDOFFS, open, tx);
}

/// A keyboard Enter must do exactly what the corresponding pointer press does.
pub fn activate(s: &mut State, tx: &mut rune::Tx) {
    let Some((_, _, _, enabled, action)) = actions(s).get(s.composer.send_menu_index).cloned() else { return; };
    if !enabled { return; }
    match action {
        Action::Send(mode) => { s.send_mode(mode, tx); close(s, tx); }
        Action::Handoffs => toggle_then(s, tx),
        Action::Then => { crate::chain_ui::add_then(s); close(s, tx); }
        Action::Handoff(id) => { crate::chain_ui::add_handoff(s, &id); close(s, tx); }
        Action::StopAndSend => { s.send_stop_and_send(tx); close(s, tx); }
    }
}

/// One roving-key table for both the parent list and its nested hand-off children.
fn key_navigation(s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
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
            if s.composer.then_menu {
                toggle_then(s, tx);
                s.composer.send_menu = true;
                tx.return_focus("send-action-then", true);
            } else {
                close(s, tx);
                tx.return_focus("seg-send-more", true);
            }
        })
        .on_key(key_navigation)
}

pub fn menu(s: &State, layer: &mut Vec<El>) {
    let t = &s.theme;
    let actions = actions(s);
    let mut m = surface(s, "running-send-menu", "composer-card");
    let mut then_row: Option<(El, Option<El>)> = None;
    // Stop and send is drawn after Then's fold, as the web menu orders it.
    let mut stop_row: Option<El> = None;
    let mut children = Vec::new();
    for (index, (key, label, note, enabled, action)) in actions.iter().cloned().enumerate() {
        let selected = index == s.composer.send_menu_index;
        let next_action = action.clone();
        let row = item_tx(t, key.clone(), &label, note, false, enabled, move |s: &mut State, tx: &mut rune::Tx| {
            if !enabled { return; }
            match &next_action {
                Action::Send(mode) => { s.send_mode(*mode, tx); close(s, tx); }
                Action::Handoffs => toggle_then(s, tx),
                Action::Then => { crate::chain_ui::add_then(s); close(s, tx); }
                Action::Handoff(id) => { crate::chain_ui::add_handoff(s, id); close(s, tx); }
                Action::StopAndSend => { s.send_stop_and_send(tx); close(s, tx); }
            }
        }).focus_selected(selected);
        let row = if let Action::Handoffs = &action {
            row.child(crate::ui::icon("then-arrow", icons::CHEVRON_RIGHT, 13.0, t.muted)
                .rotate(if s.composer.then_menu { crate::fold_give::turn(s, RUNNING_HANDOFFS).map_or(std::f32::consts::FRAC_PI_2, |share| crate::fold_give::angle(0.0, std::f32::consts::FRAC_PI_2, share)) } else { 0.0 })
                .rotate_motion(theme::FOLD_TURN))
        } else { row };
        if key == "send-action-then" {
            let hint = (!s.composer.then_menu).then(|| rune::row().key("then-note").w_full().px(10.0).pb(4.0)
                .child(text("After the run, even with the page closed").font(theme::label()).color(t.muted)));
            then_row = Some((row, hint));
        } else if matches!(action, Action::Then) {
            children.push(col().key(format!("nested-{key}")).child(row));
        } else if matches!(action, Action::Handoff(_)) {
            children.push(col().key(format!("nested-{key}")).child(row));
        } else if matches!(action, Action::StopAndSend) {
            stop_row = Some(row);
        } else {
            m = m.child(row);
        }
    }
    let (disclosure, hint) = then_row.expect("Then is always on the running-send menu");
    let mut wrapper = col().key("then-fold").child(disclosure);
    if let Some(hint) = hint { wrapper = wrapper.child(hint); }
    let shown = s.composer.then_menu || crate::fold_give::shutting(s, RUNNING_HANDOFFS);
    if shown {
        let inner_key = RUNNING_HANDOFFS.to_string();
        let mut nested = col().key("then-children").role("menu").label("Then hand off to").w_full().px(12.0).pt(6.0).pb(6.0)
            .focus_group()
            .on_escape(|s: &mut State, tx: &mut rune::Tx| {
                // Closing only the child returns to Then without closing its parent menu.
                toggle_then(s, tx);
                s.composer.send_menu = true;
                tx.return_focus("send-action-then", true);
            })
            .on_key(key_navigation)
            .fill(s.theme.card()).border(1.0, t.hairline()).radius(8.0);
        if s.composer.then_menu {
            nested = nested.child(col().key("after-run-note").w_full().pb(4.0)
                .child(text("After the run, even with the page closed, hand off to…").font(theme::label()).color(t.muted)));
        }
        for child in children { nested = nested.child(child); }
        let inner = if s.composer.then_menu { nested } else { nested.inert() };
        let inner = crate::fold_give::measured(inner, &inner_key);
        let body = col().key("then-children-body").w_full()
            .h(crate::fold_give::height(s, RUNNING_HANDOFFS).unwrap_or(if s.composer.then_menu { f32::NAN } else { 0.0 }))
            .fold_glide(crate::fold_give::spring(s, s.composer.then_menu)).clip_rounded(8.0)
            .child(inner);
        wrapper = wrapper.child(body);
    }
    m = m.child(wrapper);
    if let Some(stop) = stop_row { m = m.child(stop); }
    layer.push(anchored(menu_up(m), "composer-card", Side::Top, Align::End, 6.0, true));
}
