//! Restore receipt banner: the original modal may close without losing the single inverse operation.
//! Only exactly returned file names and that receipt's undo tree remain offered.
use rune::{el, row, text, El, Transition};
use crate::{State, theme, ui::{icon_button, icons}};

pub fn notice(s: &State, window: (f32, f32)) -> Option<El> {
    if s.timeline.restore.turn.is_some() { return None; }
    let text = s.timeline.restore.receipt.clone()?;
    let t = &s.theme;
    let action = s.timeline.restore.undo.as_ref()?;
    if action.1.is_empty() { return None; }
    let card = row().key("restore-receipt").w((window.0 - 32.0).min(760.0)).px(17.0).py(10.0).gap(10.0).radius(12.0).fill(t.raised()).border(1.0, t.hairline_strong()).shadow(10.0, 32.0, t.bg.alpha(0.42))
        .on_press(|_s: &mut State| {}).on_escape(|s: &mut State, _tx| { s.timeline.restore.receipt = None; s.timeline.restore.undo = None; })
        .transition(Transition::scale(0.98).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(rune::text(text).font(theme::small()).color(t.text).wrap().grow(1.0).min_w(0.0))
        .child(rune_kit::Button::new("Put back").variant(rune_kit::ButtonVariant::Outline).control_size(rune_kit::ControlSize::Small).on_press(|s: &mut State| s.put_back()).build(&s.kit).key("receipt-put-back"))
        .child(icon_button("receipt-dismiss", icons::X, "Dismiss restore receipt", t.muted, t).on_press(|s: &mut State| { s.timeline.restore.receipt = None; s.timeline.restore.undo = None; }));
    Some(el().absolute(16.0, 80.0).w((window.0 - 32.0).min(760.0)).child(card))
}
