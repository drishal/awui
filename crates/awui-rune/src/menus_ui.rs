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
fn popup(t: &Theme, key: &str, chip: &str, width: f32) -> El {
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
fn item(t: &Theme, key: String, label: &str, note: &str, current: bool, on_press: impl Fn(&mut State) + 'static) -> El {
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
    if s.menu_open {
        let mut m = popup(t, "model-menu", "model-chip", 260.0);
        for (i, (id, note)) in [("deepseek-v4.1-flash", "fast, cheap"), ("opus-4.6", "deep reasoning"), ("sonnet-4.6", "balanced"), ("local-qwen", "on device")]
            .into_iter()
            .enumerate()
        {
            m = m.child(item(t, format!("model-{i}"), id, note, id == s.model, move |s: &mut State| {
                s.model = id;
                s.close_pops();
            }));
        }
        layer.push(m);
    }
    if s.effort_open {
        let label = crate::EFFORT_LABELS[s.effort_last_stop.min(4)];
        let m = popup(t, "effort-menu", "effort-chip", crate::ui::TRACK_W + 36.0)
            .padding(12.0)
            .gap(10.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(text("Effort").font(theme::heading()).color(t.text))
                    .child(el().grow(1.0))
                    .child(text(label).font(theme::label()).color(t.muted)),
            )
            .child(crate::ui::effort_track(s));
        layer.push(m);
    }
    if s.perm_open {
        let mut m = popup(t, "perm-menu", "permission-chip", 280.0);
        for (i, (id, note)) in [("Ask first", "every write and command"), ("Auto-edit", "edits, asks for commands"), ("Plan only", "reads, never writes"), ("Full access", "no prompts")]
            .into_iter()
            .enumerate()
        {
            m = m.child(item(t, format!("perm-{i}"), id, note, id == s.permission, move |s: &mut State| {
                s.permission = id;
                s.close_pops();
            }));
        }
        layer.push(m);
    }
    el().key("menu-anchor")
}
