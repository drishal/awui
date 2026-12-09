//! One sidebar session row, shared by the unified inbox, Recent, and Projects. Menus are siblings
//! to the real button, not nested controls. This keeps pointer targets unambiguous and lets Shift+F10
//! reach the same menu from the row's roving focus group.
use rune::{El, col, el, row, text};
use crate::{State, theme};

use crate::feed::{Row, RowState};
use crate::ui::{icon, icons};

pub const ROW_H: f32 = 56.0;
const HEAD_H: f32 = 32.0;

pub fn badge(t: &crate::theme::Theme, name: &str) -> El {
    let palette = [t.accent, t.ok, t.orange, t.info, t.thinking, t.danger, t.warn];
    let hash = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    let hue = palette[(hash as usize) % palette.len()];
    let letter = name.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default();
    el().key("badge").size(16.0, 16.0).radius(4.0).center().fill(hue.alpha(0.22)).child(text(letter).font(theme::monogram()).color(hue))
}

fn status(s: &State, r: &Row) -> (String, El) {
    let t = &s.theme;
    let (word, end) = match r.state {
        RowState::Working => ("working", row().key("end").gap(5.0).center_y().child(icon("rays", icons::RAYS, 12.0, t.accent).looping(rune::LoopSpec::rotation(theme::PULSE_SECONDS))).child(text("Working").font(theme::label()).color(t.accent))),
        RowState::Asking => ("needs you", row().key("end").gap(6.0).center_y().child(el().size(7.0, 7.0).radius(3.5).fill(t.warn).looping(crate::pulse())).child(text(r.time.as_str()).font(theme::label()).color(t.muted))),
        RowState::Done => ("done", text(r.time.as_str()).font(theme::label()).color(t.muted)),
        RowState::Idle => ("idle", text(r.time.as_str()).font(theme::label()).color(t.muted)),
    };
    (word.into(), end)
}

fn selection_checkbox(s: &State, index: usize) -> El {
    if !s.nav.selecting { return el() };
    let Some(row) = s.rows.get(index) else { return el() };
    let checked = s.nav.selection.contains(&row.id);
    let mark: El = if checked { icon("selection-check", icons::CHECK, 12.0, s.theme.accent) } else { el() };
    el().key(format!("selection-{index}")).size(16.0, 16.0).mr(6.0).radius(6.0).fill(s.theme.surface).border(1.0, s.theme.accent).center().child(mark)
}

pub fn session_row(s: &State, position: usize, index: usize) -> El {
    let t = &s.theme;
    let Some(r) = s.rows.get(index) else { return el() };
    let open = index == s.active_tab_row();
    let (status, end) = status(s, r);
    let marker_position = position;
    let mut line = row()
        .key(format!("session-{marker_position}"))
        .w_full()
        .h(ROW_H - 2.0)
        .px(10.0)
        .radius(10.0)
        .role("button")
        .label(format!("{} — {}, {}", r.title, r.subtitle, status))
        .description("Enter open, Shift F10 session actions")
        .focusable(true)
        .hover(t.hover())
        .focus_fill(t.active())
        .no_focus_ring()
        .motion(theme::SPRING)
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
            if inside { crate::session_nav::queue_preview(s, index); }
            else if s.nav.hover == Some(index) { s.nav.hover = None; }
        })
        .on_key(move |s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx| {
            if key.mods.shift && key.key == rune::Key::Function(10) { s.nav.row_menu = Some(index); true } else { false }
        })
        .on_press(move |s: &mut State| {
            if s.nav.selecting {
                let id = s.rows.get(index).map(|row| row.id.clone()).unwrap_or_default();
                if !s.nav.selection.remove(&id) { s.nav.selection.insert(id); }
            } else { s.open_row(index); }
        })
        .child(col().grow(1.0).min_w(0.0).gap(3.0).justify_center()
            .child({ let title = text(r.title.as_str()).font(theme::row_title()).color(t.text).truncate(); if s.nav.selecting { row().gap(6.0).center_y().child(selection_checkbox(s, index)).child(title) } else { row().center_y().child(title) } })
            .child(row().w_full().gap(6.0).center_y().child(badge(t, &r.subtitle)).child(text(r.subtitle.as_str()).font(theme::label()).color(t.muted).truncate().grow(1.0)).child(end)));
    if !s.nav.selecting {
        line = line.child(el().key(format!("session-menu-anchor-{index}")).size(28.0, 28.0).role("button").label("Session actions").focusable(true).radius(8.0).hover(t.active()).motion(theme::SPRING).center()
            .child(icon(format!("session-menu-{index}"), icons::MORE, 16.0, t.muted))
            .on_press(move |s: &mut State| s.nav.row_menu = Some(index)));
    }
    if open {
        line = line.fill(t.accent.alpha(0.14)).child(el().key("rule").absolute(0.0, 10.0).w(2.0).h(ROW_H - 22.0).radius(1.0).fill(t.accent));
    }
    let mut housing = col().key(format!("slot-{index}")).w_full().h(ROW_H).child(line);
    housing
}

pub fn project_head(s: &State, id: &str, count: usize, current: bool) -> El {
    let t = &s.theme;
    let name = s.sessions.workspaces.iter().find(|workspace| workspace.id == id).map(|workspace| workspace.name.clone()).unwrap_or_else(|| id.into());
    row().key(format!("project-{id}")).w_full().h(HEAD_H).px(10.0).gap(7.0).radius(10.0).center_y()
        .role("button").label(format!("{name}, {count} sessions; {}", if current { "current project; Shift F10 folds" } else { "focus project" })).focusable(true).fill(if current { t.hover() } else { t.surface }).hover(t.active())
        .on_key({ let id = id.to_string(); move |s: &mut State, key: &rune::KeyEvent, _tx: &mut rune::Tx| {
            if key.mods.shift && key.key == rune::Key::Function(10) { crate::session_nav::toggle_project(s, &id); true } else { false }
        } })
        .on_press({ let id = id.to_string(); move |s: &mut State| crate::session_nav::focus_project(s, Some(id.clone())) })
        .child(badge(t, &name)).child(text(if current { format!("{name} · current") } else { name }).font(theme::row_title()).color(t.text).truncate().grow(1.0))
        .child(text(count.to_string()).font(theme::label()).color(t.muted))
}

pub fn show_more(s: &State) -> El {
    row().key("recent-more").w_full().h(38.0).px(10.0).center_y().role("button").label("Show more recent sessions").focusable(true).hover(s.theme.hover()).radius(8.0)
        .on_press(|s: &mut State| s.nav.recent_page += awui_view::recent_view::SHOW_MORE)
        .child(text("Show more").font(theme::small()).color(s.theme.accent))
}
