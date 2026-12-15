//! The prompt bubble and its meta row: retry, edit, copy, link, copy feedback, and the inline prompt editor.

use crate::icons::Glyph;
use rune::{El, Transition, col, el, row, text};

use crate::appearance_ui;
use crate::model::Turn;
use crate::theme::{self, Theme};
use crate::ui::{chat_col, icon, icons};
use crate::State;

use super::buttons::{Tone, button};

/// The prompt's bubble, right-aligned, and under it the meta row: when it was sent and what you can
/// do with it (retry, edit, copy, link). The actions sit on the quiet ink and brighten on hover.
pub(super) fn prompt(s: &State, t: &Turn) -> El {
    let th = &s.theme;
    let branch = s.can_branch(t);
    let can_edit = branch && s.transcript.editing.is_none();
    let bubble = row().key(format!("prompt-bubble-row-{}", t.id)).w_full().justify_end().child(
        col()
            .key(format!("bubble-{}", t.id))
            .max_w(640.0)
            .px(16.0)
            .py(10.0)
            .radius(14.0)
            .fill(th.bubble())
            .border(1.0, th.hairline_strong())
            .child(text(t.prompt.as_str()).font(appearance_ui::scale_text(theme::body(), s.appearance.text_scale)).color(th.text).wrap()),
    );
    let meta = row()
        .key(format!("meta-{}", t.id))
        .w_full()
        .justify_end()
        .center_y()
        .gap(2.0)
        .child(text(t.time.as_str()).font(theme::label()).color(th.muted))
        .child(el().w(8.0))
        .children(branch.then(|| ghost_icon(format!("retry-{}", t.id), icons::UNDO, "Retry", th)
            .key(format!("retry-{}-handle-{}", t.id, s.retry_count(&t.id)))
            .rotate(if s.retry_count(&t.id) > 0 { -std::f32::consts::PI } else { 0.0 })
            .motion(theme::PRESS)
            .on_press({ let id = t.id.clone(); move |s: &mut State| s.retry_prompt(&id) })))
        .children(can_edit.then(|| ghost_icon(format!("edit-{}", t.id), icons::EDIT, "Edit", th).on_press({ let t = t.clone(); move |s: &mut State| s.start_prompt_edit(&t) })))
        .child(copy_icon(s, format!("copy-{}", t.id), icons::COPY, "Copy message", "Copied", t.prompt.clone()))
        .child(copy_icon(s, format!("link-{}", t.id), icons::LINK, "Copy prompt link", "Link copied", s.copy_prompt_link(t)));
    // The prompt's own pictures, numbered, above the bubble they came with; the count line says
    // how many the server no longer lists, exactly as the web's `bubble-images` does.
    let (images, image_count) = crate::image_store::prompt_images(s, &t.id);
    let mut stack = col().w_full().gap(4.0);
    if let Some(thumbs) = crate::image_store::thumbs(s, &t.id, &images, chat_col(s), crate::image_store::Place::Prompt) { stack = stack.child(thumbs); }
    if let Some(edit) = s.transcript.editing.as_ref().filter(|edit| edit.id == t.id) {
        stack = stack.child(bubble).child(prompt_editor(s, edit));
        if let Some(count) = crate::image_store::count_line(s, &t.id, &images, image_count) { stack = stack.child(row().w_full().justify_end().child(count)); }
        return stack;
    }
    stack = stack.child(bubble);
    if let Some(count) = crate::image_store::count_line(s, &t.id, &images, image_count) { stack = stack.child(row().w_full().justify_end().child(count)); }
    stack.child(meta)
}

/// A 32 px ghost button with a 16 px mark (`.ghost-icon`: 8 px radius, a hover wash).
pub(super) fn ghost_icon(key: String, path: Glyph, label: &str, t: &Theme) -> El { ghost_icon_h(key, path, label, t, 32.0) }

/// The same ghost at a caller's height: a 30 px code head takes 28 px marks, its neighbour's size.
fn ghost_icon_h(key: String, path: Glyph, label: &str, t: &Theme, h: f32) -> El {
    el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .size(h, h)
        .radius(8.0)
        .hover(t.hover())
        .center()
        .child(icon("glyph", path, 16.0, t.muted))
}

/// A CopyButton's native equivalent: the clipboard's acceptance swaps the glyph and accessible name
/// for 1.5 s, then it returns. Another copy supersedes the last one; the OS failure is not called Copied.
pub(crate) fn copy_icon(s: &State, key: String, path: Glyph, label: &str, done: &str, content: String) -> El { copy_icon_h(s, key, path, label, done, content, 32.0) }

/// `copy_icon` at a caller's height (a code head's 28 px), with the same check swap and tooltip.
pub(crate) fn copy_icon_h(s: &State, key: String, path: Glyph, label: &str, done: &str, content: String, h: f32) -> El {
    let t = &s.theme;
    let feedback = s.copy_state(&key);
    let name = s.copy_button_label(&key, label, done);
    // The key carries the feedback state (as the retry handle carries its count): a transcript row is
    // memoized by turn, so without it the check would never swap in until the row next rebuilds.
    let control_key = match feedback { Some(true) => format!("{key}-check"), Some(false) => format!("{key}-fail"), None => key.clone() };
    let control = ghost_icon_h(control_key, if feedback == Some(false) { icons::X } else if feedback == Some(true) { icons::CHECK } else { path }, &name, t, h).help(label)
        .on_press(move |_s: &mut State, tx: &mut rune::Tx| {
            let key = key.clone();
            tx.copy_then(content.clone(), move |s: &mut State, result, _tx| s.copy_feedback(key, result.is_ok()));
        });
    match feedback {
        // The icon checks in with the same entrance spring; reduced motion leaves a plain semantic swap.
        Some(_) => control.transition(Transition::scale(0.85).combined(Transition::opacity())).transition_motion(theme::ENTER, theme::LEAVE),
        None => control,
    }
}

/// The prompt editor replaces only the bubble's actions, not its already-recorded message.
fn prompt_editor(s: &State, edit: &crate::prompt_actions::PromptEdit) -> El {
    let th = &s.theme;
    let editing = edit.id.clone();
    let field = rune_kit::TextInput::new(&edit.draft)
        .label("Edit message")
        .on_edit(|s: &mut State| {
            let Some(edit) = s.transcript.editing.as_mut() else { return &mut s.draft };
            &mut edit.draft
        })
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| {
            s.submit_prompt_edit();
        })
        .build(&s.kit)
        .key(format!("prompt-editor-{editing}"))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.cancel_prompt_edit());
    let mut foot = row().w_full().gap(8.0).center_y();
    if s.session.is_some() {
        foot = foot.child(crate::controls::switch(s, format!("undo-files-{editing}"), edit.undo_files, "Undo file changes from here too", |s: &mut State| {
            if let Some(edit) = s.transcript.editing.as_mut() { edit.undo_files = !edit.undo_files; }
        })).child(text("Undo file changes from here too").font(theme::label()).color(th.muted));
    }
    let note = if s.session.as_ref().is_some_and(|session| session.capability("supportsRewind")) {
        "Replaces this message and everything after it"
    } else {
        "Sends as a new branch; this chat stays as it is"
    };
    col().key(format!("prompt-edit-wrap-{editing}")).w_full().px(12.0).py(10.0).radius(14.0).fill(th.card()).border(1.0, th.hairline_strong()).gap(8.0)
        .child(field)
        .child(foot.child(el().grow(1.0))
            .children(s.session.is_none().then(|| text(note).font(theme::label()).color(th.muted)))
            .child(button(th, "cancel-edit", "Cancel", Tone::Quiet, |s: &mut State| s.cancel_prompt_edit()))
            .child(button(th, "send-edit", if edit.busy { "Sending…" } else { "Send" }, Tone::Primary, |s: &mut State| s.submit_prompt_edit())))
}
