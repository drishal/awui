//! The composer's popovers: the model list, the effort slider and the permission modes, each anchored
//! above its own chip.
//!
//! A popover pops from its anchor (scale 0.96 and a fade on awui's spring) and leaves quickly; Escape or a
//! choice closes it. They share one face (`--raised` with the hairline and the menu shadow) and one row
//! (`menu-list`: 36 px, an 8 px radius, a hover wash, the current choice washed in the accent with a
//! check), so a new menu is a list of rows and nothing else. The effort popover holds the liquid slider,
//! the one control here that is not a list.

use crate::icons::Glyph;
use rune::{Align, Color, El, Side, Transition, col, el, row, text};

use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

/// The popover face: raised, hairlined, shadowed, anchored above `chip` and aligned to its start.
pub(crate) fn popup(t: &Theme, key: &str, chip: &str, width: f32) -> El {
    col()
        .key(key.to_string())
        .anchored(chip.to_string(), Side::Top, Align::Start, 8.0)
        .w(width)
        .padding(6.0)
        .gap(2.0)
        .radius(14.0)
        .fill(t.raised())
        .border(1.0, t.hairline())
        .shadow(16.0, 28.0, t.bg.alpha(0.55))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.close_pops())
        .transition(Transition::scale(0.96).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
}

/// One menu row: the label, a quiet note after it, and a check on the current choice.
pub(crate) fn item(t: &Theme, key: String, label: &str, note: &str, current: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let mut r = row()
        .key(key)
        .role("menuitem")
        .label(label.to_string())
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
        .child(text(label.to_string()).font(theme::body_medium_13()).color(if current { t.accent } else { t.text }))
        .child(el().grow(1.0));
    if !note.is_empty() {
        r = r.child(text(note.to_string()).font(theme::label()).color(t.muted));
    }
    if current {
        r = r.child(icon("check", icons::CHECK, 14.0, t.accent));
    }
    r
}

/// Whichever popover is open, pushed onto the overlay layer; the returned element is the zero-size anchor
/// the composer keeps in its tree.
pub fn menus(s: &State, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    // The real model picker and the agent listbox replace the stand-in flat list: search, provider
    // groups, favorites/recents, prefs and refresh (picker_ui.rs, ModelPicker.tsx/AgentOptions.tsx).
    if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Model && p.host == crate::picker_ui::PickerHost::Chat) {
        let source = crate::picker_ui::chat_source(s);
        let pop = crate::picker_ui::popup(t, "model-menu", "model-chip", 440.0);
        layer.push(crate::picker_ui::model_menu(s, &source, pop));
    }
    if s.picker.as_ref().is_some_and(|p| p.kind == crate::picker_ui::PickKind::Agent && p.host == crate::picker_ui::PickerHost::Chat) {
        let (agents, current) = s.agents_and_current();
        let pop = crate::picker_ui::popup(t, "agent-menu", "agent-chip", 420.0).padding(6.0);
        layer.push(crate::picker_ui::agent_menu(s, &agents, current.as_deref(), false, pop));
    }
    if s.effort_open {
        let label = s.effort_label();
        let m = popup(t, "effort-menu", "effort-chip", crate::ui::TRACK_W + 36.0)
            .padding(12.0)
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(text("Effort").font(theme::heading()).color(t.text))
                    .child(el().grow(1.0))
                    .child(text(label.clone()).font(theme::label()).color(t.muted)),
            )
            .child(crate::ui::effort_track(s, s.effort_last_stop, &label, State::set_effort_stop));
        layer.push(m);
    }
    if s.perm_open {
        let mut m = popup(t, "perm-menu", "permission-chip", 280.0);
        let stand_ins: Vec<(String, String, String)> = [("Ask first", "every write and command"), ("Auto-edit", "edits, asks for commands"), ("Plan only", "reads, never writes"), ("Full access", "no prompts")]
            .into_iter()
            .map(|(id, note)| (id.to_string(), id.to_string(), note.to_string()))
            .collect();
        let options = if s.perm_options.is_empty() { &stand_ins } else { &s.perm_options };
        for (i, (id, label, note)) in options.iter().enumerate() {
            let (id2, label2) = (id.clone(), label.clone());
            m = m.child(item(t, format!("perm-{i}"), label, note, *label == s.permission, move |s: &mut State| {
                s.permission = label2.clone();
                s.patch_config(serde_json::json!({ "permissionMode": id2 }));
                s.close_pops();
            }));
        }
        layer.push(m);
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
            .radius(14.0)
            .fill(t.raised())
            .border(1.0, t.hairline())
            .shadow(16.0, 28.0, t.bg.alpha(0.55))
            .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.close_pops())
            .transition(Transition::scale(0.96).combined(Transition::opacity()))
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE);
        if crate::ui::header_narrow() {
            m = m
                .child(tool_item(t, "more-files", icons::FILE, "Read a project document", |s| s.toggle_file()))
                .child(tool_item(t, "more-terminal", icons::TERMINAL, "Terminal", |s| s.toggle_terminal()))
                .child(tool_item(t, "more-github", icons::BRANCH, "GitHub and pull requests", |s| s.toggle_github()))
                .child(tool_item(t, "more-context", icons::SIDEBAR, if s.ctx_open { "Collapse context panel" } else { "Active work" }, |s| s.open_context()))
                .child(tool_item(t, "more-commands", icons::SEARCH, "Commands", crate::palette_ui::open))
                .child(el().key("more-rule").w_full().h(1.0).my(4.0).fill(t.hairline()));
        }
        if s.session.as_ref().is_some_and(|session| session.value["sessionId"].is_string()) {
            m = m.child(tool_item(t, "more-beside", icons::SPLIT, "Open a chat beside", |s| crate::open_beside(s)));
            m = m.child(tool_item(t, "more-timeline", icons::CLOCK, "File timeline", |s| s.open_file_timeline(false)));
            m = m.child(tool_item(t, "more-handoff", icons::SWAP, "Hand off", |s| s.open_handoff_menu()));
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
    row()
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
        .child(text(label.to_string()).font(theme::body_medium_13()).color(t.text))
}
