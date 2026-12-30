//! The prompt bubble and its meta row: retry, edit, copy, link, copy feedback, and the inline prompt editor.

use crate::icons::Glyph;
use rune::{El, Transition, col, el, row, text};

use crate::appearance_ui;
use crate::model::Turn;
use crate::theme::{self, Theme};
use crate::ui::{chat_col, icon, icons};
use crate::State;

/// The thread-width share a prompt's column takes (web `.bubble-stack`: `min(72%, 560px)`).
const STACK_SHARE: f32 = 0.72;
/// The stack's fixed ceiling (web `.bubble-stack`) and the bubble's own body cap (the old
/// native 640, kept inside the stack the web sizes).
const STACK_CAP: f32 = 560.0;
const BODY_CAP: f32 = 640.0;

use super::buttons::{Tone, button};

/// The prompt's bubble, right-aligned, and under it the meta row: when it was sent and what you can
/// do with it (retry, edit, copy, link). The row comes with the pointer over the message, as the answer's does.
pub(super) fn prompt(s: &State, t: &Turn) -> El {
    if t.prompt.is_empty() {
        // A preamble has no prompt to bubble (`Conversation.tsx` `turn-preamble`): its row is
        // empty, and its items stand plain below.
        return el().w_full().h(0.0);
    }
    let th = &s.theme;
    let branch = s.can_branch(t);
    let can_edit = branch && s.transcript.editing.is_none();
    let body = prompt_bubble(s, t);
    let body = if let Some(key) = s.queue_arrivals.get(&t.id) {
        body.matched(key.as_str()).matched_crop().matched_motion(theme::SPRING_ANIM)
    } else {
        body
    };
    let bubble = row().key(format!("prompt-bubble-row-{}", t.id)).w_full().justify_end().child(body);
    let when = s.source.iter().find(|web| web.id == t.id).and_then(|web| web.prompt.as_ref()).and_then(|prompt| crate::timeline_ui::when(s, prompt.at)).unwrap_or_else(|| t.time.clone());
    let meta = row()
        .key(format!("meta-{}", t.id))
        .w_full()
        .justify_end()
        .center_y()
        .gap(2.0)
        .group_opacity(0.0, 1.0)
        .child(text(when).font(theme::label()).color(th.muted))
        .children(t.prompt_source.as_ref().map(|source| source_badge(s, t, source)))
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
    let mut stack = col().key(format!("bubble-stack-{}", t.id)).items_end().max_w(stack_width(s)).gap(4.0);
    if let Some(thumbs) = crate::image_store::thumbs(s, &t.id, &images, stack_width(s), crate::image_store::Place::Prompt) { stack = stack.child(thumbs); }
    let stack = if let Some(edit) = s.transcript.editing.as_ref().filter(|edit| edit.id == t.id) {
        stack = stack.child(bubble).child(prompt_editor(s, edit));
        if let Some(count) = crate::image_store::count_line(s, &t.id, &images, image_count) { stack = stack.child(row().w_full().justify_end().child(count)); }
        stack
    } else {
        stack = stack.child(bubble);
        if let Some(count) = crate::image_store::count_line(s, &t.id, &images, image_count) { stack = stack.child(row().w_full().justify_end().child(count)); }
        stack.child(meta)
    };
    // The part's root spans the thread (the web's `.turn-prompt` flex row) and its key is what the
    // virtual row's rename addresses; the stack inside hugs right at its own capped width.
    let part = row().key(format!("prompt-part-{}", t.id)).w_full().justify_end().hover_group().hover_motion(theme::HOVER, theme::HOVER).child(stack);
    // The model changed with this turn: the separator stands over its prompt, inside the prompt's
    // own row, so the virtual and eager columns draw it in the same place.
    match &t.model_switch {
        Some(model) => col().w_full().child(model_switch_row(s, model)).child(part),
        None => part,
    }
}

/// The prompt column's width: the web `.bubble-stack` takes 72 % of the thread's inner box with a
/// 560 px ceiling (`min(72%, 560px)`). The thread is the measured `turns` column (the transcript's
/// capped width without its 20 px side padding); before the first layout has measured it, the
/// chat column stands in.
fn stack_width(s: &State) -> f32 {
    let thread = rune::memo::layout_with("turns", |r| r[2]).unwrap_or_else(|| (chat_col(s) - 40.0).max(0.0));
    (thread * STACK_SHARE).min(STACK_CAP).max(0.0)
}

/// The bubble's four corners (web `.bubble`): r-xl all around but the bottom-right, which takes
/// the web's r-xs so the corner nearest the speaker's hand squares off.
pub(crate) fn prompt_bubble_corners() -> [f32; 4] {
    [14.0, 14.0, 4.0, 14.0]
}

/// The bubble's face pieces (web `.bubble`): the raised mix of the bubble tint into `--raised`,
/// the inset top highlight at `--hairline-mix + 6 %` of the text, and the shallow 1 px/2 px drop
/// shadow at half the scheme's shadow strength.
pub(crate) fn bubble_face(t: &Theme) -> (rune::Color, rune::el::Shadow, rune::el::Shadow) {
    let fill = theme::srgb_mix(t.bubble(), t.raised(), 0.55);
    let strength = if t.light { 0.2 } else { 0.4 };
    let highlight = rune::el::Shadow {
        x: 0.0,
        y: 1.0,
        blur: 0.0,
        spread: 0.0,
        color: t.text.alpha((t.hairline_mix + 0.06).clamp(0.0, 1.0)),
        inset: true,
    };
    let shadow = rune::el::Shadow {
        x: 0.0,
        y: 1.0,
        blur: 2.0,
        spread: 0.0,
        color: rune::Color::p3(0.0, 0.0, 0.0).alpha(strength * 0.5),
        inset: false,
    };
    (fill, highlight, shadow)
}

/// Where the model changes between turns: a hairline, the new model's configured name, a hairline
/// (`.model-switch`: 12px muted, ellipsised whole, 18px over and 2px under).
fn model_switch_row(s: &State, model: &str) -> El {
    let th = &s.theme;
    let choices: Vec<awui_view::turns::ModelChoice> = s.model_options.iter().map(|(id, label, _)| awui_view::turns::ModelChoice {
        key: id.clone(),
        id: id.clone(),
        name: if label.is_empty() { id.clone() } else { label.clone() },
        extra: Default::default(),
    }).collect();
    let name = awui_view::turns::model_name(model, &choices);
    row()
        .key("model-switch")
        .role("separator")
        .label(format!("Switched to {name}"))
        .w_full()
        .mt(18.0)
        .mb(2.0)
        .gap(10.0)
        .center_y()
        .child(el().key("model-switch-rule-before").h(1.0).grow(1.0).fill(th.hairline()))
        .child(text(format!("Switched to {name}")).font(theme::subline()).color(th.muted).truncate().min_w(0.0))
        .child(el().key("model-switch-rule-after").h(1.0).grow(1.0).fill(th.hairline()))
}

/// The prompt's bubble as the web draws it (`Conversation.tsx` PromptBubble): an emoji-only
/// prompt is a small round reaction chip; otherwise leading-`>` lines are quote blocks with a
/// left rule and the rest is plain text with its raw links underlined in the link colour.
pub(crate) fn prompt_bubble(s: &State, t: &Turn) -> El {
    let th = &s.theme;
    let font = appearance_ui::scale_text(theme::body(), s.appearance.text_scale);
    if awui_view::turns::is_emoji_only(&t.prompt) {
        return col()
            .key(format!("reaction-{}", t.id))
            .role("text")
            .label(t.prompt.trim().to_string())
            .max_w(BODY_CAP)
            .px(12.0)
            .py(6.0)
            .radius(999.0)
            .fill(th.bubble())
            .child(text(t.prompt.trim()).font(rune::TextStyle::new(20.0, 400.0).lh(24.0)).color(th.text));
    }
    let (face, highlight, shadow) = bubble_face(th);
    let mut body = col().key(format!("bubble-{}", t.id)).max_w(BODY_CAP).px(16.0).py(10.0).corners(prompt_bubble_corners()).fill(face).border(1.0, th.hairline_strong()).gap(6.0).box_shadow(highlight).box_shadow(shadow);
    for (i, part) in awui_view::prompt_parts::quote_parts(&awui_view::prompt_parts::without_image_notes(&t.prompt)).iter().enumerate() {
        if part.quote {
            body = body.child(
                col().key(format!("bubble-quote-{}-{i}", t.id)).border_sides([0.0, 0.0, 0.0, 2.0], th.muted).pl(10.0).py(2.0)
                    .child(text(part.text.as_str()).font(font).color(th.text_2).wrap()),
            );
        } else {
            body = body.child(linkified_text(s, t, part, i, font));
        }
    }
    body
}

/// Plain prompt text with its valid raw links in the link colour, underlined (`LinkifiedText`).
/// Rune's rich spans carry no press of their own, so the link colour is the affordance here.
fn linkified_text(s: &State, t: &Turn, part: &awui_view::prompt_parts::PromptPart, i: usize, font: rune::TextStyle) -> El {
    use awui_view::prompt_parts::PromptSegment;
    let th = &s.theme;
    let segments = awui_view::prompt_parts::linkified(&part.text);
    if segments.iter().all(|segment| matches!(segment, PromptSegment::Text(_))) {
        return text(part.text.as_str()).key(format!("bubble-text-{}-{i}", t.id)).font(font).color(th.text).wrap();
    }
    let mut spans = Vec::new();
    let mut at = 0usize;
    for segment in &segments {
        match segment {
            PromptSegment::Text(shown) => at += shown.len(),
            PromptSegment::Url { shown, .. } => {
                spans.push(rune::Span::new(at, at + shown.len()).color(th.link).underline(th.link));
                at += shown.len();
            }
        }
    }
    rune::rich(part.text.as_str(), spans).key(format!("bubble-text-{}-{i}", t.id)).font(font).color(th.text).wrap()
}

/// Provenance beside the time: a prompt another agent (`agent`) or a guest link (`guest`) sent,
/// not one typed here (`.prompt-source`: a 999 px pill, 1 px border, 11 px muted words).
fn source_badge(s: &State, t: &Turn, source: &str) -> El {
    let th = &s.theme;
    el()
        .key(format!("prompt-source-{}", t.id))
        .role("text")
        .label(source.to_string())
        .ml(4.0)
        .px(7.0)
        .py(1.0)
        .radius(999.0)
        .border(1.0, th.hairline())
        .center()
        .child(text(source.to_string()).font(rune::TextStyle::new(11.0, 400.0).lh(14.0)).color(th.muted))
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
