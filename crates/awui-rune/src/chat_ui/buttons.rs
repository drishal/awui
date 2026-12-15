//! The awui-styled button shared by the chat, request cards and plan card (`Tone`, `button`, `button_tx`, `primary_tx`).

use rune::{Color, El, el, text};

use crate::theme::{self, Theme};
use crate::State;

/// The three faces awui's `.btn` wears: the accent for the answer you want, an outline for the other,
/// and a quiet text button for a side path.
#[derive(Clone, Copy)]
pub enum Tone {
    Primary,
    Outline,
    Quiet,
}

/// A 38 px, 10 px-radius button in awui's own face (`controls.css` `.btn`), drawn here rather than by
/// the kit so its height, radius and weight match the web's.
pub fn button(t: &Theme, key: &str, label: &str, tone: Tone, on_press: impl Fn(&mut State) + 'static) -> El {
    let (fill, hover, ink, edge) = match tone {
        Tone::Primary => (t.accent, t.accent_hover, t.accent_fg, Color::TRANSPARENT),
        Tone::Outline => (Color::TRANSPARENT, t.hover(), t.text, t.hairline_strong()),
        Tone::Quiet => (Color::TRANSPARENT, t.hover(), t.text_2, t.hairline_strong()),
    };
    el()
        .key(format!("btn-{key}"))
        .role("button")
        .label(label)
        .focusable(true)
        .h(38.0)
        .px(16.0)
        .radius(10.0)
        .center()
        .fill(fill)
        .hover(hover)
        .border(1.0, edge)
        .motion(theme::PRESS)
        .press_scale(0.97)
        .on_press(on_press)
        .child(text(label).font(rune::TextStyle::new(13.5, 600.0).lh(18.0)).color(ink))
}

/// The same button with a transaction: Implement must use the ordinary send path, not a second sender.
pub fn button_tx(t: &Theme, key: &str, label: &str, tone: Tone, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    let (fill, hover, ink, edge) = match tone {
        Tone::Primary => (t.accent, t.accent_hover, t.accent_fg, Color::TRANSPARENT),
        Tone::Outline => (Color::TRANSPARENT, t.hover(), t.text, t.hairline_strong()),
        Tone::Quiet => (Color::TRANSPARENT, t.hover(), t.text_2, t.hairline_strong()),
    };
    el()
        .key(format!("btn-{key}"))
        .role("button")
        .label(label)
        .focusable(true)
        .h(38.0)
        .px(16.0)
        .radius(10.0)
        .center()
        .fill(fill)
        .hover(hover)
        .border(1.0, edge)
        .motion(theme::PRESS)
        .press_scale(0.97)
        .on_press(rune::TxHandler::new(on_press))
        .child(text(label).font(rune::TextStyle::new(13.5, 600.0).lh(18.0)).color(ink))
}

/// The primary 38 px Submit with a transaction (`ApprovalStack`'s `type=submit`): it never starts a
/// send of its own; `request_ui::submit` is the only path an input/editor/form answer takes.
pub fn primary_tx(t: &Theme, key: &str, label: &str, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    button_tx(t, key, label, Tone::Primary, on_press)
}
