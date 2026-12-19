//! Snooze until a picked time (`SnoozeUntil.tsx`): a datetime-local field seeded tomorrow at nine, the
//! hint, and a past-time refusal in the dialog. The native field is text in the same `YYYY-MM-DDTHH:mm`
//! shape the web input reads; `awui_view::session_groups::snooze_input_at` is the one validator.

use rune::{El, TextStyle, col, el, row, text};
use rune_kit::TextInput;

use crate::session_nav;
use crate::theme;
use crate::ui::SmallTone;
use crate::State;

pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let t = &s.theme;
    let _ = s.nav.snooze_dialog.as_ref()?;
    let field = TextInput::new(&s.nav.snooze_value)
        .label("Wake it at")
        .width(None)
        .text_style(TextStyle::new(13.0, 400.0).lh(19.5))
        .height(36.0)
        .placeholder("2026-12-16T09:00")
        .on_edit(|s: &mut State| &mut s.nav.snooze_value)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| s.nav.snooze_error = None)
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| session_nav::submit_snooze_until(s))
        .build(&s.kit)
        .key("snooze-input");
    let mut body = col().key("snooze-body").w_full().px(18.0).pt(4.0).pb(20.0).gap(8.0)
        .child(text("Wake it at").font(TextStyle::new(12.0, 400.0).lh(18.0)).color(t.muted))
        .child(field);
    if let Some(error) = &s.nav.snooze_error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap().role("alert"));
    }
    body = body.child(text("It comes back then, or as soon as it fails or asks for you.").font(TextStyle::new(12.0, 400.0).lh(18.0)).color(t.muted).wrap());
    body = body.child(row().key("snooze-actions").w_full().gap(8.0).pt(16.0)
        .child(el().grow(1.0))
        .child(crate::ui::action(t, "snooze-cancel", "Cancel", SmallTone::Ghost, true, None).on_press(|s: &mut State| session_nav::close_snooze_until(s)))
        .child(crate::ui::action(t, "snooze-go", "Snooze", SmallTone::Primary, true, None).on_press(|s: &mut State| session_nav::submit_snooze_until(s))));
    Some(crate::dialog::web_shell(s, "snooze-until", "Snooze until", 480.0, window, session_nav::close_snooze_until, body))
}
