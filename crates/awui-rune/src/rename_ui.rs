//! Rename this chat (`RenameDialog`): a small card over a dim with the current title in a field, Cancel and Rename. Enter
//! renames, Escape or the dim closes. A live chat sends the new title to the server and shows the title it kept (trimmed,
//! bounded); a refusal stays under the field in the server's words. A demo window renames the tab locally.

use rune::{Color, El, TextEdit, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};

use crate::theme;
use crate::State;

/// What the dialog keeps: open, the field, whether a request is out, and the server's refusal.
pub struct RenameState {
    pub open: bool,
    pub text: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
}

impl Default for RenameState {
    fn default() -> Self {
        RenameState { open: false, text: TextEdit::new(""), busy: false, error: None }
    }
}

/// What the worker sends back: the title the server kept, or its refusal.
pub type Reply = Result<String, String>;

pub fn open(s: &mut State) {
    let title = s.tabs.get(s.active_tab).cloned().unwrap_or_default();
    s.rename.text = TextEdit::new(&title);
    s.rename.text.focused = true;
    s.rename.error = None;
    s.rename.busy = false;
    s.rename.open = true;
}

pub fn close(s: &mut State) {
    s.rename.open = false;
    s.draft.focused = true;
}

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let ready = !s.rename.text.text.trim().is_empty() && !s.rename.busy;
    let field = TextInput::new(&s.rename.text)
        .label("Chat title")
        .width(None)
        .placeholder("Chat title")
        .on_edit(|s: &mut State| &mut s.rename.text)
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| s.rename_chat())
        .build(&s.kit)
        .key("rename-input");
    let mut body = col().key("rename-body").w_full().px(20.0).pb(16.0).gap(12.0).child(field);
    if let Some(error) = &s.rename.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    let actions = row()
        .key("rename-actions")
        .w_full()
        .px(20.0)
        .pb(18.0)
        .gap(8.0)
        .child(el().grow(1.0))
        .child(crate::ripple::on(
            Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut State| close(s)).build(&s.kit).key("rename-cancel"),
            "rename-cancel",
            8.0,
            t.text,
            0.12,
        ))
        .child(crate::ripple::on(
            Button::new(if s.rename.busy { "Renaming" } else { "Rename" })
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut State| s.rename_chat())
                .build(&s.kit)
                .key("rename-go")
                .opacity(if ready { 1.0 } else { 0.45 }),
            "rename-go",
            8.0,
            t.inverse_fg,
            0.20,
        ));
    let room = col()
        .key("rename-room")
        .w(((window.0 - 64.0).clamp(320.0, 460.0)).min(460.0))
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .shadow(2.0, 6.0, t.shadow_near()).shadow(16.0, 40.0, t.shadow_far())
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(theme::dialog())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(row().key("rename-head").w_full().h(52.0).px(20.0).center_y().child(text("Rename chat").font(theme::title()).color(t.text)))
        .child(body)
        .child(actions);
    let scrim = col()
        .key("rename-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .on_press(|s: &mut State| close(s))
        .child(room);
    crate::dialog::modal(scrim, "rename", window, Color::p3(0.0, 0.0, 0.0).alpha(0.40))
}
