//! Shared native modal shell: scrim, card, focusable close, spring entrance, fast exit.
//! The outer layer owns dismissal; the card absorbs clicks so content never dismisses accidentally.
//!
//! The anatomy follows the web's `Dialog.tsx` and final `banners-dialogs.css`:
//! the body insets 16 px top / 18 px sides / 18 px bottom (or the legacy 20 px
//! horizontal inset other Rune dialogs still carry in their own bodies), the
//! title is 16/600 on a 24 px line, Close is 34 px (38 px at <= 640 px), and the
//! whole dialog body scrolls inside the viewport's 32 px margin. The web's
//! dialog is a native modal: focus is trapped, the background is inert, Escape
//! and the backdrop dismiss it, and focus returns to the opener on close.
use rune::{El, TextStyle, Transition, col, el, row, text};
use crate::theme;
use crate::ui::{icon_button, icons};
use crate::State;

/// The dialog width at a window width, as the web's `min(cap, calc(100vw - 32px))`.
/// The 280 px floor is the native client's minimum legible card, not a web cap.
pub fn width(cap: f32, window: (f32, f32)) -> f32 {
    cap.min((window.0 - 32.0).max(280.0)).max(280.0)
}

/// The shared dialog shell used by existing Rune dialogs whose bodies carry their own 20 px inset.
pub fn shell(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El) -> El {
    shell_at(s, key, title, width, window, close, body, 20.0)
}

/// The shared dialog shell with the web `Dialog`'s 18 px horizontal inset. A dialog whose body
/// supplies the web's 16/18/18 padding itself uses this so header, body and Close share one edge.
pub fn web_shell(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El) -> El {
    shell_at(s, key, title, width, window, close, body, 18.0)
}

fn shell_at(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El, inset: f32) -> El {
    let t = &s.theme;
    // responsive.css: `.icon-btn` is 34 px on a desk and 38 px at <= 640 px.
    let close_size = if window.0 <= 640.0 { 38.0 } else { 34.0 };
    // banners-dialogs.css: max-height: calc(100dvh - 32px).
    let max_h = (window.1 - 32.0).max(160.0);
    let title_el = text(title.to_string()).key(format!("{key}-title")).font(TextStyle::new(16.0, 600.0).lh(24.0)).color(t.text).truncate().grow(1.0).min_w(0.0);
    let head = row().key(format!("{key}-head")).w_full().px(inset).pt(16.0).pb(8.0).gap(8.0).center_y()
        .child(title_el)
        .child(icon_button(format!("{key}-close"), icons::X, "Close", t.muted, t).size(close_size, close_size).on_press(close.clone()));
    // The whole card scrolls (header and actions included, as the web's native <dialog> does).
    let scroll = col().key(format!("{key}-scroll")).w_full().max_h(max_h).scroll(rune::ScrollSpec { stick_bottom: false })
        .child(head).child(body);
    let room = col().key(format!("{key}-room")).w(width.clamp(280.0, (window.0 - 32.0).max(280.0))).max_h(max_h)
        .radius(14.0).clip_rounded(14.0).fill(t.card()).border(1.0, t.hairline())
        .on_press(|_s: &mut State| {}).on_escape({ let close = close.clone(); move |s: &mut State, _tx| close(s) })
        .transition(Transition::scale(0.98).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(scroll);
    let room = crate::ui::float_shadow(room, t);
    col().key(format!("{key}-scrim")).absolute(0.0, 0.0).w(window.0).h(window.1).center().fill(rune::Color::BLACK.alpha(0.40)).backdrop_blur(6.0)
        .role("dialog").label(title.to_string())
        .modal(false, { let close = close.clone(); move |s: &mut State| close(s) })
        .on_press(close).child(room)
}

pub fn choice(s: &State, key: String, label: &str, hint: &str, selected: bool, disabled: bool, choose: impl Fn(&mut State) + 'static) -> El {
    let t = &s.theme;
    row().key(key).w_full().px(10.0).py(8.0).gap(10.0).radius(8.0).items_start()
        .role("radio").label(label.to_string()).checked(selected).focusable(true).hover(if disabled { t.card() } else { t.hover() }).fill(if selected { t.accent.alpha(0.08) } else { t.card() })
        .on_press(move |s: &mut State| if !disabled { choose(s) })
        .child(el().size(15.0, 15.0).mt(2.0).radius(8.0).border(1.0, if selected { t.accent } else { t.hairline_strong() }).center()
            .child(if selected { el().size(7.0, 7.0).radius(4.0).fill(t.accent) } else { el() }))
        .child(col().gap(3.0).child(text(label.to_string()).font(theme::small()).color(if disabled { t.muted } else { t.text }))
            .child(text(hint.to_string()).font(theme::label()).color(t.muted).wrap()))
}

pub fn foot(s: &State, cancel: fn(&mut State), submit: String, enabled: bool, action: fn(&mut State)) -> El {
    row().w_full().gap(8.0).pt(3.0).child(el().grow(1.0))
        .child(rune_kit::Button::new("Cancel").variant(rune_kit::ButtonVariant::Ghost).on_press(cancel).build(&s.kit).key("dialog-cancel"))
        .child(rune_kit::Button::new(submit).variant(rune_kit::ButtonVariant::Contrast).disabled(!enabled).on_press(action).build(&s.kit).key("dialog-submit"))
}
