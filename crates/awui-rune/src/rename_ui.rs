//! Rename this chat (`RenameDialog`): a small card over a dim with the current title in a field,
//! Cancel and Save, inside the shared web dialog shell. Enter saves, Escape or the dim closes. A live
//! chat sends the new title to the server and shows the title it kept (trimmed, bounded); a refusal
//! stays under the field in the server's words. A demo window renames the tab locally.

use rune::{El, TextEdit, TextStyle, col, el, row, text};
use rune_kit::TextInput;

use crate::theme;
use crate::ui::SmallTone;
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
        .label("Chat name")
        .width(None)
        .text_style(TextStyle::new(14.0, 400.0).lh(21.0))
        .height(35.0)
        .placeholder("")
        .on_edit(|s: &mut State| &mut s.rename.text)
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| s.rename_chat())
        .build(&s.kit)
        .key("rename-input");
    let mut body = col().key("rename-body").w_full().px(18.0).pb(18.0).child(field);
    if let Some(error) = &s.rename.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).pt(8.0).wrap().role("alert"));
    }
    let actions = row()
        .key("rename-actions")
        .w_full()
        .pt(16.0)
        .gap(8.0)
        .child(el().grow(1.0))
        .child(crate::ui::action(t, "rename-cancel", "Cancel", SmallTone::Neutral, true, None).on_press(close))
        .child(crate::ui::action(t, "rename-go", "Save", SmallTone::Primary, ready, None).on_press(|s: &mut State| s.rename_chat()));
    body = body.child(actions);
    crate::dialog::web_shell(s, "rename", "Rename chat", 480.0, window, close, body)
}
