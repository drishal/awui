//! Shared native modal shell: scrim, card, focusable close, the web's `dialog-in` on the spring and
//! `dialog-out` on the quick exit, with the scrim's own `scrim-in` (`modal`).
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
use crate::sheet_pour::{self, SheetPour};

/// A dialog card's corner.
pub const RADIUS: f32 = 14.0;

/// The dialog width at a window width, as the web's `min(cap, calc(100vw - 32px))`.
/// The 280 px floor is the native client's minimum legible card, not a web cap.
pub fn width(cap: f32, window: (f32, f32)) -> f32 {
    cap.min((window.0 - 32.0).max(280.0)).max(280.0)
}

/// The shared dialog shell used by existing Rune dialogs whose bodies carry their own 20 px inset.
pub fn shell(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El) -> El {
    shell_at(s, key, title, width, window, close, body, 20.0, None, None)
}

/// The same shell for a dialog that can come out of what was pressed (sheet_pour.rs).
pub fn shell_poured(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El, pour: &SheetPour) -> El {
    shell_at(s, key, title, width, window, close, body, 20.0, Some(pour).filter(|pour| pour.poured()), None)
}

/// The shared dialog shell with the web `Dialog`'s 18 px horizontal inset. A dialog whose body
/// supplies the web's 16/18/18 padding itself uses this so header, body and Close share one edge.
pub fn web_shell(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El) -> El {
    shell_at(s, key, title, width, window, close, body, 18.0, None, None)
}

/// `web_shell` whose actions stay in reach under a long body (the web's sticky `.dialog-actions`): `foot` and its height.
pub fn web_shell_foot(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El, foot: (El, f32)) -> El {
    shell_at(s, key, title, width, window, close, body, 18.0, None, Some(foot))
}

fn shell_at(s: &State, key: &str, title: &str, width: f32, window: (f32, f32), close: impl Fn(&mut State) + Clone + 'static, body: El, inset: f32, pour: Option<&SheetPour>, foot: Option<(El, f32)>) -> El {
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
    let (foot, foot_h) = foot.map_or((None, 0.0), |(foot, h)| (Some(foot.h(h).shrink_by(0.0)), h));
    let mut scroll = col().key(format!("{key}-scroll")).w_full().max_h(max_h - foot_h).scroll(rune::ScrollSpec { stick_bottom: false })
        .child(head).child(body);
    if let Some(foot) = foot { scroll = col().w_full().child(scroll).child(foot); }
    let room = col().key(format!("{key}-room")).w(width.clamp(280.0, (window.0 - 32.0).max(280.0))).max_h(max_h)
        .on_press(|_s: &mut State| {}).on_escape({ let close = close.clone(); move |s: &mut State, _tx| close(s) })
        .transition(if pour.is_some() { Transition::none() } else if window.0 <= 640.0 { theme::phone_dialog() } else { theme::dialog() }).transition_motion(theme::SPRING_ANIM, theme::LEAVE);
    let at = pour.and_then(|pour| { pour.seen(key); pour.frame(key, RADIUS, s.now) });
    let room = match &at {
        Some(at) => sheet_pour::poured(s, room, scroll, at),
        None => {
            let (room, scroll) = if pour.is_some() { (sheet_pour::still(room), sheet_pour::rested(scroll)) } else { (room, scroll) };
            crate::ui::float_shadow(room.radius(RADIUS).clip_rounded(RADIUS).fill(t.card()).border(1.0, t.hairline()), t).child(scroll)
        }
    };
    let scrim = col().key(format!("{key}-scrim")).absolute(0.0, 0.0).w(window.0).h(window.1).center()
        .role("dialog").label(title.to_string())
        .modal(false, { let close = close.clone(); move |s: &mut State| close(s) })
        .on_press(close).child(room);
    if pour.is_none() { return modal(scrim, key, window, rune::Color::BLACK.alpha(0.40)); }
    // What was pressed stays in sight while the card leaves it and comes back: dimmed with the card, but not blurred, which
    // would cut in and out. The card has melted away by the time it goes, so nothing is left to leave.
    let dim = rune::Color::BLACK.alpha(0.40 * at.map_or(1.0, |at| at.open));
    modal_as(scrim, key, window, dim, 0.0, (Transition::identity(), theme::LEAVE), (rune::Curve::tween(0.0, theme::EASE_OUT), rune::Curve::tween(0.0, theme::EASE_OUT)))
}

/// The window's layer modals mount into (`ui::view`'s root declares it), so a dialog and its dim are two
/// overlays side by side, each with its own entrance and exit, as the web's `<dialog>` and its `::backdrop`.
pub const MODALS: &str = "modals";

/// A modal's motion, as the web's `<dialog>` and its `::backdrop` run it: `scrim` is the full-window
/// layer that holds the dialog (its layout, role, modal and press-outside handlers, and the card); this
/// moves its dim and blur into a layer of their own under it and gives the holder the dialog's exit.
///
/// The card rises 18 px in on the spring and drops 8 px out on the quick exit (`dialog-in`, `dialog-out`), while
/// the scrim dims in over 0.22 s on `ease` (`scrim-in`) and out over 0.12 s on `ease-out` (`scrim-out`). Rune plays
/// only a removed node's own exit (what it holds rides it), so both go into the window's modal layer as portals
/// of a still owner: there each leaves on its own curve. The holder enters still, so the card's own entrance plays.
pub fn modal(scrim: El, key: &str, window: (f32, f32), dim: rune::Color) -> El {
    let leave = Transition::offset(0.0, 8.0).combined(Transition::opacity());
    modal_as(scrim, key, window, dim, 6.0, (leave, theme::LEAVE), (theme::SCRIM_IN, theme::SCRIM_OUT))
}

/// `modal` with a modal's own exit and dim clocks: a sheet that leaves through its edge (the run panel's
/// `is-closing`) or a backdrop that fades on its own curve. `leave` is the holder's removal and its curve,
/// `dim_motion` the dim's in and out; `blur` is the dim's backdrop blur (0 for none).
pub fn modal_as(scrim: El, key: &str, window: (f32, f32), dim: rune::Color, blur: f32, leave: (Transition, rune::Curve), dim_motion: (rune::Curve, rune::Curve)) -> El {
    // The holder covers the window over it and takes a press outside the card, so the dim needs no handler.
    let mut layer = el().key(format!("{key}-dim")).absolute(0.0, 0.0).w(window.0).h(window.1).fill(dim)
        .transition(Transition::opacity()).transition_motion(dim_motion.0, dim_motion.1)
        .transition_opacity_motion(dim_motion.0, dim_motion.1);
    if blur > 0.0 {
        layer = layer.backdrop_blur(blur);
    }
    let held = Transition::asymmetric(Transition::identity(), leave.0);
    let holder = scrim.transition(held).transition_motion(theme::SPRING_ANIM, leave.1);
    el().key(format!("{key}-modal")).absolute(0.0, 0.0).size(0.0, 0.0).portal(MODALS, layer).portal(MODALS, holder)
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
