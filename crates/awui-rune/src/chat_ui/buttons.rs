//! The awui-styled button shared by the chat, request cards and plan card (`Tone`, `Size`, `button`,
//! `button_tx`, `sized_button_tx`). Request buttons explicitly choose their size; transcript and plan
//! buttons keep their existing 38 px / 16 px / r10 geometry.

use rune::{Color, El, el, text};

use crate::theme::{self, Theme};
use crate::State;

/// The faces awui's `.btn` wears: accent for Approve, contrast (`--text`/`--bg`) for `.btn-primary`
/// (Implement, input Submit), outline for Deny/Cancel/Revise, bordered quiet for "Add reason…", and
/// unbordered quiet for side paths.
#[derive(Clone, Copy)]
pub enum Tone {
    Primary,
    Contrast,
    Outline,
    QuietBordered,
    Quiet,
}

/// Button sizes in the web's measured metrics.
#[derive(Clone, Copy)]
pub enum Size {
    /// The 38 px / r8 decisions, with 18 px horizontal padding. Approve is 13.5/650.
    Decision,
    /// A 34 px / r8 ordinary `.btn`, with 14 px horizontal padding at 14/500 (input Cancel/Submit).
    Button,
    /// A 32 px / r8 secondary word, as `.approval-reason-open`.
    Quiet,
    /// A 28 px / r8 `.btn-small`, with 10 px horizontal padding at 13/500 (plan Revise/Implement).
    Small,
    /// Existing card actions: 38 px / r10 with 16 px horizontal padding.
    Card,
}

fn face(t: &Theme, label: &str, tone: Tone, size: Size) -> El {
    let (fill, hover, ink, edge) = match tone {
        Tone::Primary => (t.accent, t.accent_hover, t.accent_fg, Color::TRANSPARENT),
        Tone::Contrast => (t.text, theme::srgb_mix(t.bg, t.text, 0.85), t.bg, Color::TRANSPARENT),
        Tone::Outline => (Color::TRANSPARENT, t.hover(), t.text, t.hairline_strong()),
        Tone::QuietBordered => (Color::TRANSPARENT, t.hover(), t.muted, t.hairline_strong()),
        Tone::Quiet => (Color::TRANSPARENT, t.hover(), t.text_2, Color::TRANSPARENT),
    };
    let (height, padding, font) = match size {
        Size::Decision => (38.0, 18.0, rune::TextStyle::new(13.5, 600.0).lh(20.25)),
        Size::Button => (34.0, 14.0, rune::TextStyle::new(14.0, 500.0).lh(21.0)),
        Size::Quiet => (32.0, 10.0, rune::TextStyle::new(13.0, 500.0).lh(19.5)),
        Size::Small => (28.0, 10.0, rune::TextStyle::new(13.0, 500.0).lh(19.5)),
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
    let ripple_ink = match tone { Tone::Primary => t.accent_fg, Tone::Contrast => t.bg, _ => t.text };
    let ripple_alpha = if matches!(tone, Tone::Primary | Tone::Contrast) { 0.26 } else { 0.16 };
    crate::ripple::on(control, &format!("btn-{key}"), if matches!(size, Size::Card) { 10.0 } else { 8.0 }, ripple_ink, ripple_alpha)
}

/// The same button with a transaction: Implement must use the ordinary send path, not a second sender.
#[allow(dead_code)]
pub fn button_tx(t: &Theme, key: &str, label: &str, tone: Tone, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    sized_button_tx(t, key, label, tone, Size::Card, on_press)
}

/// A sized button with a transaction (request Submit, plan Implement, approval Add reason…).
pub fn sized_button_tx(t: &Theme, key: &str, label: &str, tone: Tone, size: Size, on_press: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
    let control = face(t, label, tone, size)
        .key(format!("btn-{key}"))
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(rune::TxHandler::new(on_press));
    let ripple_ink = match tone { Tone::Primary => t.accent_fg, Tone::Contrast => t.bg, _ => t.text };
    let ripple_alpha = if matches!(tone, Tone::Primary | Tone::Contrast) { 0.26 } else { 0.16 };
    crate::ripple::on(control, &format!("btn-{key}"), if matches!(size, Size::Card) { 10.0 } else { 8.0 }, ripple_ink, ripple_alpha)
}
