//! Shared native modal shell: scrim, card, focusable close, spring entrance, fast exit.
//! The outer layer owns dismissal; the card absorbs clicks so content never dismisses accidentally.
use rune::{El, Transition, col, el, row, text};
use crate::theme;
use crate::ui::{hairline, icon_button, icons};
use crate::State;

pub fn shell(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El) -> El {
    let t = &s.theme;
    let room = col().key(format!("{key}-room")).w(width.clamp(280.0, (window.0 - 40.0).max(280.0))).max_h((window.1 - 36.0).max(160.0))
        .radius(14.0).clip_rounded(14.0).fill(t.card()).border(1.0, t.hairline())
        .on_press(|_s: &mut State| {}).on_escape({ let close = close.clone(); move |s: &mut State, _tx| close(s) })
        .transition(Transition::scale(0.98).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(row().w_full().h(56.0).px(20.0).gap(8.0).center_y()
            .child(text(title).font(theme::title()).color(t.text).truncate().grow(1.0).min_w(0.0))
            .child(icon_button(format!("{key}-close"), icons::X, "Close dialog", t.muted, t).on_press(close.clone())))
        .child(hairline(t))
        .child(col().key(format!("{key}-scroll")).w_full().max_h((window.1 - 140.0).max(72.0)).scroll(rune::ScrollSpec { stick_bottom: false }).child(body));
    let room = crate::ui::float_shadow(room, t);
    col().key(format!("{key}-scrim")).absolute(0.0, 0.0).w(window.0).h(window.1).center().fill(rune::Color::BLACK.alpha(0.40)).backdrop_blur(6.0)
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
