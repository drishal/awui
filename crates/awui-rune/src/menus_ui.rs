//! The composer's popovers: the model list, the effort slider and the permission modes, each anchored
//! above its own chip.
//!
//! A picker glides in from 8 px toward its chip and leaves back toward it (the web's `usePopupMorph`), and
//! a menu list unclips from its anchor (`pop-down`); neither scales. Escape or a choice closes it. They share one face (`--raised` with the hairline and the menu shadow) and one row
//! (`menu-list`: 36 px, an 8 px radius, a hover wash, the current choice washed in the accent with a
//! check), so a new menu is a list of rows and nothing else. The effort popover holds the liquid slider,
//! the one control here that is not a list.

use crate::icons::Glyph;
use rune::{Align, Color, El, Side, col, el, row, text};

use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

/// The popover face: raised, hairlined, shadowed, anchored above `chip` and aligned to its start, gliding
/// as the web's composer pickers do (`theme::picker`). A menu list built on it takes `theme::pop_up` instead.
pub(crate) fn popup(t: &Theme, key: &str, chip: &str, width: f32) -> El {
    popup_fit(t, key, chip).w(width)
}

/// Like `popup`, without a fixed width so callers may hug content between `min_w` and `max_w`.
pub(crate) fn popup_fit(t: &Theme, key: &str, chip: &str) -> El {
    let box_el = col()
        .key(key.to_string())
        .anchored(chip.to_string(), Side::Top, Align::Start, 8.0)
        .padding(6.0)
        .gap(2.0)
        .radius(12.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.close_pops())
        .transition(theme::picker(8.0))
        .transition_motion(theme::PICK_IN, theme::PICK_OUT);
    crate::ui::float_shadow(box_el, t)
}

/// A `menu-list` anchored beside `anchor` that opens on the web's pop-down: a clip from the anchor's side and 6 px on
/// the spring. Placed with `El::anchored_fit` (kept inside the window, as the kit's placement does), not the kit's
/// `popover::anchored`, whose own fade and overlay motion token would win over it. `leaves` is whether the web keeps the list mounted through `pop-down-leave` (`.is-leaving`,
/// 0.12 s on `--ease-out`); a list the web unmounts at once (the tab, row, filter and view menus) goes at once here too.
pub(crate) fn anchored(menu: El, anchor: &str, side: Side, align: Align, gap: f32, leaves: bool) -> El {
    let exit: rune::Anim = if leaves { theme::LEAVE.into() } else { rune::Anim::INSTANT };
    // Its rows land on a changed layout at once (a fold opened inside it), as a menu list's do.
    menu.anchored_fit(anchor.to_string(), side, align, gap)
        .instant_changes()
        .transition(theme::pop_down())
        .transition_motion(theme::SPRING_ANIM, exit)
        .transition_opacity_motion(theme::SPRING_ANIM, exit)
}

/// A menu list (`menu-list`) built on the popover face above its anchor: it unclips upward from the anchor and
/// settles 6 px (`pop-up`, as the stash and "Then" menus), and furls back down into it (`pop-up-leave`).
pub(crate) fn menu_up(el: El) -> El {
    el.transition(theme::pop_up()).transition_motion(theme::SPRING_ANIM, theme::LEAVE)
}

/// Reuse the same row as generic action menus: named label, optional note and current check.
pub(crate) fn item(t: &Theme, key: String, label: &str, note: &str, current: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let mut r = row()
        .key(key.clone())
        .role("menuitem")
        .label(if note.is_empty() { label.to_string() } else { format!("{label}; {note}") })
        .focusable(true)
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .fill(if current { t.accent.alpha(0.14) } else { Color::TRANSPARENT })
        .hover(t.hover())
        .on_press(on_press)
        .child(text(label.to_string()).font(theme::body_medium_13()).color(if current { t.accent } else { t.text }).truncate().shrink())
        .child(el().grow(1.0).min_w(0.0));
    if !note.is_empty() {
        r = r.child(text(note.to_string()).font(theme::label()).color(t.muted).truncate().shrink_by(0.5));
    }
    if current {
        r = r.child(icon("check", icons::CHECK, 14.0, t.accent));
    }
    crate::ripple::row(r, &key, 8.0, t.text, 0.16)
}

/// A permission option: name over its normal description, with the check held in the row.
/// `PermissionPicker.tsx` wraps all of this text under the 300px menu instead of extending it.
pub(crate) fn permission_item(t: &Theme, key: String, label: &str, note: &str, current: bool, caution: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let name_ink = if caution { t.warn } else { t.text };
    let mut r = row()
        .key(key.clone())
        .role("option")
        .label(label.to_string())
        .checked(current)
        .focusable(true)
        .w_full()
        .min_h(36.0)
        .px(8.0)
        .py(7.0)
        .gap(9.0)
        .radius(10.0)
        .center_y()
        .fill(if current { t.hover() } else { Color::TRANSPARENT })
        .hover(t.hover())
        .on_press(on_press)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(label.to_string()).font(theme::body_medium_13()).color(name_ink).wrap_anywhere())
                .child(if note.is_empty() { el() } else { text(note.to_string()).font(rune::TextStyle::new(12.0, 400.0).lh(16.2)).color(t.muted).wrap_anywhere() }),
        );
    if current {
        r = r.child(icon("check", icons::CHECK, 13.0, t.accent));
    }
    crate::ripple::row(r, &key, 10.0, t.text, 0.16)
}

/// A menu row that uses the frame's real transaction for a send or another async action.
pub(crate) fn item_tx(t: &Theme, key: String, label: &str, note: &str, current: bool, enabled: bool, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    let mut r = row()
        .key(key.clone())
        .role("menuitem")
        .label(label.to_string())
        .focusable(enabled)
        .disabled(!enabled)
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .fill(if current { t.accent.alpha(0.14) } else { Color::TRANSPARENT })
        .hover(t.hover())
        .on_press(rune::TxHandler::new(on_press))
        .child(text(label.to_string()).font(theme::body_medium_13()).color(if current { t.accent } else { t.text }).truncate().shrink())
        .child(el().grow(1.0).min_w(0.0));
    if !note.is_empty() {
        r = r.child(text(note.to_string()).font(theme::label()).color(t.muted).truncate().shrink_by(0.5));
    }
    crate::ripple::row(r.press_on_return(), &key, 8.0, t.text, 0.16)
}

/// Whichever popover is open, pushed onto the overlay layer; the returned element is the zero-size anchor
/// the composer keeps in its tree.
pub fn menus(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    // The real model picker and the agent listbox replace the stand-in flat list: search, provider
    // groups, favorites/recents, prefs and refresh (picker_ui.rs, ModelPicker.tsx/AgentOptions.tsx).
    if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model && p.host == crate::picker_ui::PickerHost::Chat) {
        let source = crate::picker_ui::chat_source(s);
        let pop = crate::picker_ui::model_popup(crate::picker_ui::PickerHost::Chat);
        layer.push(crate::picker_ui::model_menu(s, &source, pop));
    }
    if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Agent && p.host == crate::picker_ui::PickerHost::Chat) {
        let (agents, current) = s.agents_and_current();
        let pop = crate::picker_ui::popup(t, "agent-menu", "agent-chip", 420.0).padding(6.0);
        layer.push(crate::picker_ui::agent_menu(s, &agents, current.as_deref(), false, pop));
    }
    if s.effort_open {
        let title = awui_view::model_label::level_title(&s.effort_label());
        // `.effort-pop`: 280 wide, 10 px over and under, 12 px at the sides.
        let m = popup(t, "effort-menu", "effort-chip", crate::ui::TRACK_W + 24.0)
            .px(12.0)
            .py(10.0)
            .child(crate::ui::effort_body(s, s.effort_last_stop, crate::ui::level_count(&s.levels), crate::ui::TRACK_W, &title, State::set_effort_stop));
        layer.push(m);
    }
    if s.perm_open {
        let mut m = popup(t, "perm-menu", "permission-chip", 300.0);
        let stand_ins: Vec<(String, String, String)> = [("Ask first", "every write and command"), ("Auto-edit", "edits, asks for commands"), ("Plan only", "reads, never writes"), ("Full access", "no prompts")]
            .into_iter()
            .map(|(id, note)| (id.to_string(), id.to_string(), note.to_string()))
            .collect();
        let options = if s.perm_options.is_empty() { &stand_ins } else { &s.perm_options };
        for (i, (id, label, note)) in options.iter().enumerate() {
            let (id2, label2) = (id.clone(), label.clone());
            m = m.child(permission_item(t, format!("perm-{i}"), label, note, *label == s.permission, false, move |s: &mut State| {
                s.permission = label2.clone();
                s.patch_config(serde_json::json!({ "permissionMode": id2 }));
                s.close_pops();
            }));
        }
        layer.push(m);
    }
    if s.composer.send_menu {
        crate::running_send_menu::menu(s, layer);
    }
    if s.more_open {
        // The start screen keeps its own More button; a chat header's More is the last icon slot.
        let anchor = if s.session.is_none() && s.opening.is_none() && s.turns.is_empty() { "more" } else { "head-tool-menu" };
        let mut m = col()
            .key("more-menu")
            .anchored(anchor.to_string(), Side::Bottom, Align::End, 6.0)
            .w(240.0)
            .padding(6.0)
            .gap(2.0)
            .radius(12.0)
            .fill(t.raised())
            .border(1.0, t.hairline())
            .shadow(16.0, 28.0, t.bg.alpha(0.55))
            .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.close_pops())
            .transition(theme::pop_down())
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
        if crate::ui::header_narrow() {
            m = m
                .child(tool_item(t, "more-files", icons::FILE, "Read a project document", |s| s.toggle_document()))
                .child(tool_item(t, "more-terminal", icons::TERMINAL, "Terminal", |s| s.toggle_terminal()))
                .child(tool_item(t, "more-github", icons::BRANCH, "GitHub and pull requests", |s| s.toggle_github()))
                .child(tool_item(t, "more-commands", icons::SEARCH, "Commands", crate::palette_ui::open))
                .child(el().key("more-rule").w_full().h(1.0).my(4.0).fill(t.hairline()));
        }
        if s.session.as_ref().is_some_and(|session| session.value["sessionId"].is_string()) {
            m = m.child(tool_item(t, "more-beside", icons::SPLIT, "Open a chat beside", |s| crate::side_ui::toggle(s)));
            m = m.child(if crate::popout::is_child() { tool_item(t, "more-popout", icons::NEW_TAB, crate::popout::BACK, crate::popout::give_back) }
                else { tool_item(t, "more-popout", icons::NEW_TAB, crate::popout::OUT, crate::popout::out_shown) });
            m = m.child(tool_item(t, "more-timeline", icons::CLOCK, "File timeline", |s| s.open_file_timeline(false)));
            m = m.child(tool_item(t, "more-share", icons::LINK, "Share as guest link", crate::guest_ui::open));
            m = m.child(tool_item(t, "more-handoff", icons::SWAP, "Hand off", |s| s.open_handoff_menu()));
            // A chat continued on a linked computer: its work comes back as one ref, never a checkout.
            if s.session.as_ref().is_some_and(|session| session.value["chatId"].as_str().is_some_and(|id| id.starts_with("r-")) && session.value["computer"].is_object()) {
                m = m.child(tool_item(t, "more-bring-back", icons::LINK, awui_view::handoff::BRING_BACK, |s| s.bring_back()));
            }
        }
        if s.session.as_ref().is_some_and(|session| session.value["capabilities"]["supportsResumeCommand"].as_bool().unwrap_or(false)) {
            m = m.child(tool_item(t, "more-hand-terminal", icons::TERMINAL, "Continue in terminal", |s| s.hand_to_terminal()));
        }
        m = m
            .child(tool_item(t, "more-usage", icons::GAUGE, "Usage", |s| s.open_usage()))
            .child(tool_item(t, "more-shortcuts", icons::MENU, "Shortcuts", |s| crate::shortcuts_ui::open(s)))
            .child(tool_item(t, "more-settings", icons::SETTINGS, "Settings", |s| s.open_settings()));
        layer.push(m);
    }
    el().key("menu-anchor")
}

/// A header-menu row: a 16 px glyph and the label on `menu-list`'s 36 px row; it runs its action and closes the menu.
fn tool_item(t: &Theme, key: &str, glyph: Glyph, label: &str, act: impl Fn(&mut State) + 'static) -> El {
    let r = row()
        .key(key.to_string())
        .role("menuitem")
        .label(label.to_string())
        .focusable(true)
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(10.0)
        .radius(8.0)
        .center_y()
        .hover(t.hover())
        .on_press(move |s: &mut State| {
            s.close_pops();
            act(s);
        })
        .child(icon(&format!("{key}-glyph"), glyph, 16.0, t.muted))
        .child(text(label.to_string()).font(theme::body_medium_13()).color(t.text).truncate().shrink())
        .child(el().grow(1.0).min_w(0.0));
    crate::ripple::row(r, key, 8.0, t.text, 0.16)
}
