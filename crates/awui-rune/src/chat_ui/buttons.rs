//! The awui-styled button shared by the chat, request cards and plan card (`Tone`, `Size`, `button`,
//! `button_tx`, `sized_button_tx`). Request buttons explicitly choose their size; transcript and plan
//! buttons keep their existing 38 px / 16 px / r10 geometry.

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

/// The request's answer and its quieter secondary action, in the web's measured metrics.
/// The quiet face is `.btn-ghost`, not `.btn`, so only the decisions carry a hairline.
#[derive(Clone, Copy)]
pub enum Size {
    /// The 38 px / r8 decisions, with 18 px horizontal padding. Approve is 13.5/650.
    Decision,
    /// A 32 px / r8 secondary word, as `.approval-reason-open` and the question footer.
    Quiet,
    /// An input or form's 38 px / r8 Submit, at ordinary primary-button weight.
    Submit,
    /// Existing card actions: 38 px / r10 with 16 px horizontal padding.
    Card,
}

fn face(t: &Theme, label: &str, tone: Tone, size: Size) -> El {
    let (fill, hover, ink, edge) = match tone {
        Tone::Primary => (t.accent, t.accent_hover, t.accent_fg, Color::TRANSPARENT),
        Tone::Outline => (Color::TRANSPARENT, t.hover(), t.text, t.hairline_strong()),
        Tone::Quiet => (Color::TRANSPARENT, t.hover(), t.text_2, Color::TRANSPARENT),
    };
    let (height, padding, font) = match size {
        Size::Decision => (38.0, 18.0, rune::TextStyle::new(13.5, 600.0).lh(20.25)),
        Size::Quiet => (32.0, 10.0, rune::TextStyle::new(13.0, 500.0).lh(19.5)),
        Size::Submit => (38.0, 18.0, rune::TextStyle::new(13.5, 600.0).lh(20.25)),
        Size::Card => (38.0, 16.0, rune::TextStyle::new(13.5, 600.0).lh(20.25)),
    };
    let font = if matches!(tone, Tone::Primary) && matches!(size, Size::Decision) { rune::TextStyle { weight: 650.0, ..font } } else { font };
    el()
        .h(height)
        .px(padding)
        .radius(if matches!(size, Size::Card) { 10.0 } else { 8.0 })
        .center()
        .fill(fill)
        .hover(hover)
        .border(1.0, edge)
        .motion(theme::PRESS)
        .press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .child(text(label).font(font).color(ink))
}

/// An ordinary chat action. Request cards call `button_sized` so the choice and the quiet
/// secondary word do not inherit one another's shape.
pub fn button(t: &Theme, key: &str, label: &str, tone: Tone, on_press: impl Fn(&mut State) + 'static) -> El {
    button_sized(t, key, label, tone, Size::Card, on_press)
}

pub fn button_sized(t: &Theme, key: &str, label: &str, tone: Tone, size: Size, on_press: impl Fn(&mut State) + 'static) -> El {
    let control = face(t, label, tone, size)
        .key(format!("btn-{key}"))
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press);
    crate::ripple::on(control, &format!("btn-{key}"), if matches!(size, Size::Card) { 10.0 } else { 8.0 }, match tone { Tone::Primary => t.accent_fg, _ => t.text }, if matches!(tone, Tone::Primary) { 0.26 } else { 0.16 })
}

/// The same button with a transaction: Implement must use the ordinary send path, not a second sender.
pub fn button_tx(t: &Theme, key: &str, label: &str, tone: Tone, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    sized_button_tx(t, key, label, tone, Size::Card, on_press)
}

/// A request submit path; `button_tx` stays the card action for its other caller, Implement.
pub fn sized_button_tx(t: &Theme, key: &str, label: &str, tone: Tone, size: Size, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    let control = face(t, label, tone, size)
        .key(format!("btn-{key}"))
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(rune::TxHandler::new(on_press));
    crate::ripple::on(control, &format!("btn-{key}"), if matches!(size, Size::Card) { 10.0 } else { 8.0 }, match tone { Tone::Primary => t.accent_fg, _ => t.text }, if matches!(tone, Tone::Primary) { 0.26 } else { 0.16 })
}
