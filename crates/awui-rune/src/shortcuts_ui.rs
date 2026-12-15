//! The shortcut sheet (`ShortcutSheet.tsx`, `shortcuts.css`): every key this window answers, grouped, each as keycaps. It lists
//! only keys `on_key` and the dialogs really handle, never the web's whole table, so a row here is a promise this client keeps.
//! Opened by Ctrl+/ or the palette's Shortcuts row; Escape or the scrim closes it.

use rune::{Color, El, TextStyle, Transition, col, el, row, text};

use crate::palette_ui::keycap;
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon_button, icons};
use crate::State;

/// One shortcut: the combos that do it (several ways are separate entries) and what it does.
struct Entry(&'static [&'static [&'static str]], &'static str);

const GROUPS: &[(&str, &[Entry])] = &[
    (
        "Anywhere",
        &[
            Entry(&[&["Ctrl", "K"]], "Commands, sessions, models, and settings"),
            Entry(&[&["Ctrl", "N"]], "New chat"),
            Entry(&[&["Ctrl", ","]], "Settings"),
            Entry(&[&["Ctrl", "F"]], "Find in this chat (Enter: next, Shift+Enter: previous)"),
            Entry(&[&["Ctrl", "/"]], "These shortcuts"),
            Entry(&[&["Esc"]], "Close a dialog, menu, or panel"),
        ],
    ),
    (
        "Tabs",
        &[
            Entry(&[&["\u{2190}"], &["\u{2192}"], &["Home"], &["End"]], "Move focus between tabs"),
            Entry(&[&["Enter"]], "Open the focused tab"),
            Entry(&[&["Alt", "Shift", "\u{2190}"], &["Alt", "Shift", "\u{2192}"]], "Move the focused tab left or right (inside its group, pinned or not)"),
            Entry(&[&["Delete"]], "Close the focused tab (a pinned one stays)"),
            Entry(&[&["Ctrl", "["]], "Show the previous tab"),
            Entry(&[&["Ctrl", "]"]], "Show the next tab"),
            Entry(&[&["Ctrl", "W"]], "Close the shown tab"),
            Entry(&[&["Alt", "Shift", "T"]], "Reopen the last closed tab"),
        ],
    ),
    (
        "Composer",
        &[Entry(&[&["Enter"]], "Send (while the agent works: steer)")],
    ),
    (
        "Command palette",
        &[
            Entry(&[&["↑"], &["↓"]], "Move between rows"),
            Entry(&[&["Enter"]], "Run the highlighted row"),
        ],
    ),
];

pub fn open(s: &mut State) {
    s.shortcuts_open = true;
}

fn combo(t: &Theme, keys: &[&str]) -> El {
    let mut r = row().gap(3.0).center_y();
    for k in keys {
        r = r.child(keycap(k, t));
    }
    r
}

fn entry(t: &Theme, e: &Entry, last: bool) -> El {
    let mut keys = row().gap(6.0).center_y();
    for (i, c) in e.0.iter().enumerate() {
        if i > 0 {
            keys = keys.child(text("or").font(theme::small()).color(t.muted));
        }
        keys = keys.child(combo(t, c));
    }
    let mut r = row()
        .key(format!("short-{}", e.1))
        .w_full()
        .min_h(44.0)
        .px(16.0)
        .py(8.0)
        .gap(16.0)
        .center_y()
        .child(text(e.1.to_string()).font(TextStyle::new(13.5, 400.0).lh(19.0)).color(t.text_2).wrap().grow(1.0).min_w(0.0))
        .child(keys);
    if !last {
        r = r.child(el().w_full().absolute(0.0, 43.0).h(1.0).fill(t.hairline()));
    }
    r
}

/// The overlay: the dim, and the room over it.
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let w = (window.0 - 64.0).clamp(480.0, 640.0);
    let mut groups = col().w_full().px(24.0).py(20.0).gap(22.0);
    for (title, entries) in GROUPS {
        let mut rows = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            rows.push(entry(t, e, i + 1 == entries.len()));
        }
        groups = groups.child(
            col()
                .key(format!("short-group-{title}"))
                .w_full()
                .gap(10.0)
                .child(text(title.to_string()).font(TextStyle::new(12.0, 600.0).lh(16.0)).color(t.muted))
                .child(crate::settings_ui::card(t, rows)),
        );
    }
    let room = col()
        .key("shortcuts-room")
        .w(w)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(t.card())
        .border(1.0, t.hairline_strong())
        .shadow(16.0, 48.0, Color::p3(0.0, 0.0, 0.0).alpha(0.45))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.shortcuts_open = false)
        .transition(Transition::opacity())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(
            row()
                .key("shortcuts-head")
                .w_full()
                .h(56.0)
                .px(20.0)
                .center_y()
                .child(text("Keyboard shortcuts").font(theme::title()).color(t.text))
                .child(el().grow(1.0))
                .child(icon_button("shortcuts-close", icons::X, "Close shortcuts", t.muted, t).on_press(|s: &mut State| s.shortcuts_open = false)),
        )
        .child(hairline(t))
        .child(groups);
    col()
        .key("shortcuts-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.30))
        .on_press(|s: &mut State| s.shortcuts_open = false)
        .child(room)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_key_has_a_label_and_a_combo() {
        for (_, entries) in GROUPS {
            for e in *entries {
                assert!(!e.1.is_empty() && !e.0.is_empty() && e.0.iter().all(|c| !c.is_empty()));
            }
        }
    }
}
