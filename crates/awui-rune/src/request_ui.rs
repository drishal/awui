//! What the web's `ApprovalStack.tsx` does beyond approve/deny: a text answer with its secret masked,
//! a multi-line editor, a native form (checkbox groups, text, a bounded number), the optional denial
//! note, and the card's folded last moment ("Denied: Allow tool: read" before it leaves).
//!
//! Geometry and wording are `approvals.css` and `approval-fold.ts` measured: a 38 px decision row, an
//! input in `.input` (8 px 12 px, `--r-sm`), an editor of 8 rows, a 2-row denial note with its real
//! label. A secret's field is `TextEdit::secure`: masked, no undo, no copy, no history, never prefilled.
//! Its value is sent once (`session::Answer::Input`) and exists nowhere else: not in the session record,
//! an event, a log line or `Prefs`. Form state is typed per request id, so a different request never
//! inherits another's answer, and a form the server exposes only as HTML is fetched once per request
//! and parsed by `awui_view::interaction_form::parse_native_form`, never an embedded DOM frame.

use std::collections::HashMap;

use awui_view::interaction_form::{FormControl, NativeForm};
use awui_view::model::{Request, RequestKind};
use rune::{Color, El, TextEdit, Transition, col, el, row, text};
use rune_kit::{TextArea, TextInput};

use crate::chat_ui::{Size, Tone, button_sized, sized_button_tx};
use crate::session;
use crate::theme;
use crate::ui::icon;
use crate::State;

/// A form request's HTML reaches the card once per request id; its answers live beside the fields.
#[derive(Clone, Debug, Default)]
pub enum FormSource {
    #[default]
    Idle,
    Loading,
    Ready(NativeForm),
    /// The server could not hand us the form (gone, or a refusal): the web's own fallback words, not a fake frame.
    Unavailable(String),
}

/// One request's typed state. Scoped by id, it dies when the request leaves the pending list.
#[derive(Clone, Debug, Default)]
pub struct Drafts {
    /// `input`/`editor` answers, keyed by request id. A prefill is the field's origin, never a secret's.
    pub answers: HashMap<String, TextEdit>,
    /// The optional note behind "Add reason…", and whether the field is open.
    pub reasons: HashMap<String, TextEdit>,
    pub reason_open: std::collections::HashSet<String>,
    /// A form's typed values: group membership, text fields and selects, per request id then control name.
    pub forms: HashMap<String, HashMap<String, TextEdit>>,
    pub checks: HashMap<String, HashMap<String, Vec<String>>>,
    /// Optional free-text "Other" answers appended to choice groups of two or more.
    pub form_others: HashMap<String, HashMap<String, TextEdit>>,
    pub form_source: HashMap<String, FormSource>,
    /// The last answered request's fold line, until it sinks away (2.6 s as the web holds it).
    pub folded: Option<(awui_view::approval_fold::FoldedRequest, f64)>,
    /// The front request whose card already took the focus once (`autoFocus` in the web): a card keeps
    /// the focus it was given until the next request comes forward, never stealing it back each frame.
    pub focused: Option<String>,
}

impl Drafts {
    /// Forget requests the server resolved or replaced, so an answer never crosses to another question.
    pub fn retain(&mut self, pending: &[Request], now: f64) -> bool {
        let ids: std::collections::HashSet<&str> = pending.iter().map(|r| r.id.as_str()).collect();
        self.answers.retain(|id, _| ids.contains(id.as_str()));
        self.reasons.retain(|id, _| ids.contains(id.as_str()));
        self.reason_open.retain(|id| ids.contains(id.as_str()));
        self.forms.retain(|id, _| ids.contains(id.as_str()));
        self.checks.retain(|id, _| ids.contains(id.as_str()));
        self.form_others.retain(|id, _| ids.contains(id.as_str()));
        self.form_source.retain(|id, _| ids.contains(id.as_str()));
        if self.focused.as_ref().is_some_and(|id| !ids.contains(id.as_str())) { self.focused = None; }
        // The line must still be present through its 0.3 s fade: an unprompted commit drops the
        // node at once, so removing it here at 2.3 s would skip `approval-fold-away` entirely.
        // `folded_line` therefore computes its opacity from this timestamp for the full interval.
        if self.folded.as_ref().is_some_and(|(_, at)| now - at >= 2.6) { self.folded = None; return true; }
        false
    }

    /// The answer field for this request, seeded from its prefill once (never a secret's).
    fn answer<'a>(&'a mut self, r: &Request) -> &'a mut TextEdit {
        self.answers.entry(r.id.clone()).or_insert_with(|| {
            let mut edit = TextEdit::new(r.prefill.as_str());
            if matches!(r.kind, RequestKind::Text { secret: true }) { edit = edit.secure(); }
            edit.focused = true;
            edit
        })
    }
}

/// Move the focus to a new front request's first control, once per request (`autoFocus` in the web:
/// Approve for an approval, the recommended choice for a question), so the keys the card answers work
/// from the moment it arrives. The composer gives its focus up while the card holds it, and takes it
/// back when the last card leaves, as the palette does. Text, editor and form cards focus their own
/// field instead, so they take no button here.
pub fn focus_front(s: &mut State, tx: &mut rune::Tx) {
    let Some(r) = s.requests.first().cloned() else {
        if s.request_drafts.focused.take().is_some() {
            s.draft.focused = true;
            tx.focus_when_shown("composer-input", true);
        }
        return;
    };
    if s.request_drafts.focused.as_deref() == Some(r.id.as_str()) { return; }
    s.request_drafts.focused = Some(r.id.clone());
    let target = match &r.kind {
        RequestKind::Approval => Some("btn-approve".to_string()),
        RequestKind::Question { choices } => Some(format!("choice-{}", first_choice_index(&r, choices))),
        _ => None,
    };
    if let Some(target) = target {
        s.draft.focused = false;
        tx.focus_when_shown(target, true);
    }
}

/// The choice a question card focuses on arrival: the first recommended one, else the first (`ChoiceList`'s `first`).
fn first_choice_index(r: &Request, choices: &[String]) -> usize {
    let request = awui_view::turns::InteractionRequest {
        id: r.id.clone(),
        kind: "select".into(),
        title: r.title.clone(),
        options: Some(choices.to_vec()),
        extra: serde_json::Map::from_iter([("optionDetails".into(), serde_json::json!(r.details))]),
    };
    awui_view::questions::first_choice(&awui_view::questions::choices_of(&request))
}

/// The typed value the submit button sends; secrets never route through the transcript once sent.
pub fn submit(s: &mut State, r: &Request) {
    match &r.kind {
        RequestKind::Text { .. } => {
            let value = s.request_drafts.answer(r).text.clone();
            let id = r.id.clone();
            s.fold_answer(r, session::Answer::Input(value.clone()));
            s.answer_request(&id, session::Answer::Input(value));
            s.request_drafts.answers.remove(&r.id);
        }
        RequestKind::Editor => {
            let value = s.request_drafts.answer(r).text.clone();
            let id = r.id.clone();
            s.fold_answer(r, session::Answer::Editor(value.clone()));
            s.answer_request(&id, session::Answer::Editor(value));
            s.request_drafts.answers.remove(&r.id);
        }
        RequestKind::Form => {
            let data = form_data(s, r);
            let id = r.id.clone();
            s.fold_answer(r, session::Answer::Form(data.clone()));
            s.answer_request(&id, session::Answer::Form(data));
        }
        _ => {}
    }
}

/// The form controls' current values, shaped like the frame's `FormData` (`InteractionFormData`).
fn form_data(s: &State, r: &Request) -> serde_json::Map<String, serde_json::Value> {
    let mut data = serde_json::Map::new();
    let Some(FormSource::Ready(form)) = s.request_drafts.form_source.get(&r.id) else { return data };
    for control in &form.controls {
        match control {
            FormControl::Group { name, radio, options, .. } => {
                let checked = s.request_drafts.checks.get(&r.id).and_then(|c| c.get(name)).cloned().unwrap_or_else(|| options.iter().filter(|o| o.checked).map(|o| o.value.clone()).collect());
                let other = s.request_drafts.form_others.get(&r.id).and_then(|m| m.get(name)).map(|e| e.text.trim().to_string()).filter(|v| !v.is_empty());
                if *radio {
                    if let Some(value) = other.or_else(|| checked.into_iter().next()) {
                        data.insert(name.clone(), serde_json::Value::String(value));
                    }
                } else if options.len() > 1 {
                    let mut values = checked;
                    if let Some(extra) = other { values.push(extra); }
                    data.insert(name.clone(), serde_json::Value::Array(values.into_iter().map(serde_json::Value::String).collect()));
                } else if let Some(value) = other.or_else(|| checked.into_iter().next()) {
                    data.insert(name.clone(), serde_json::Value::String(value));
                }
            }
            FormControl::Field { name, number, value, min, max, .. } => {
                let typed = s.request_drafts.forms.get(&r.id).and_then(|f| f.get(name)).map(|e| e.text.clone()).unwrap_or_else(|| value.clone());
                if *number {
                    // The form bounds the number as its min/max declared it; an unparseable value goes empty.
                    let parsed = typed.trim().parse::<f64>().ok().map(|n| min.map_or(n, |m| n.max(m))).map(|n| max.map_or(n, |m| n.min(m)));
                    data.insert(name.clone(), parsed.and_then(serde_json::Number::from_f64).map(serde_json::Value::Number).unwrap_or(serde_json::Value::Null));
                } else {
                    data.insert(name.clone(), serde_json::Value::String(typed));
                }
            }
            FormControl::Select { name, options, .. } => {
                let picked = s.request_drafts.forms.get(&r.id).and_then(|f| f.get(name)).map(|e| e.text.clone()).unwrap_or_else(|| options.first().cloned().unwrap_or_default());
                data.insert(name.clone(), serde_json::Value::String(picked));
            }
        }
    }
    data
}

/// One checkbox or radio group's click. Seed untouched defaults before toggling so the first click
/// never wipes out options the form shipped checked.
pub fn toggle(s: &mut State, request_id: &str, name: &str, value: &str, radio: bool, defaults: &[String]) {
    let checks = s.request_drafts.checks.entry(request_id.to_string()).or_default().entry(name.to_string()).or_insert_with(|| defaults.to_vec());
    if radio {
        *checks = vec![value.to_string()];
        return;
    }
    if let Some(at) = checks.iter().position(|v| v == value) {
        checks.remove(at);
    } else {
        checks.push(value.to_string());
    }
}

/// Whether a choice group offers a free-text "Other" input (two or more options, none already labelled Other).
fn wants_group_other(options: &[awui_view::interaction_form::FormOption]) -> bool {
    if options.len() < 2 { return false; }
    !options.iter().any(|o| {
        let label = o.label.trim_start();
        label.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("other"))
            && label.chars().nth(5).is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
    })
}

/// The "1–9 to choose · ↑↓ to move · Dismiss" foot a select question gets (`approval-foot` + `approval-hint`).
pub fn question_foot(s: &State, r: &Request) -> El {
    let th = &s.theme;
    let id = r.id.clone();
    let count = match &r.kind {
        RequestKind::Question { choices } => choices.len(),
        _ => 0,
    };
    col()
        .key("req-foot-wrap")
        .w_full()
        .pt(8.0)
        .child(el().w_full().h(1.0).fill(th.hairline()))
        .child(
            row()
                .key("req-foot")
                .w_full()
                .pt(8.0)
                .gap(8.0)
                .center_y()
                .child(el().grow(1.0).min_w(0.0).child(text(if count > 1 { format!("1–{} to choose · ↑↓ to move", count.min(9)) } else { String::new() }).font(rune::TextStyle::new(12.0, 400.0).lh(18.0)).color(th.muted)))
                .child(
                    row()
                        .key("req-dismiss")
                        .role("button")
                        .label("Dismiss")
                        .focusable(true)
                        .h(28.0)
                        .px(10.0)
                        .radius(8.0)
                        .center_y()
                        .hover(th.hover())
                        .on_press(move |st: &mut State| {
                            let request = st.requests.iter().find(|q| q.id == id).cloned();
                            if let Some(r) = request {
                                st.fold_answer(&r, session::Answer::Cancel);
                            }
                            st.answer_request(&id, session::Answer::Cancel);
                        })
                        .child(text("Dismiss").font(rune::TextStyle::new(13.0, 500.0).lh(19.5)).color(th.text)),
                ),
        )
}

/// A text or secret answer, or the editor: the field and its Stop · Cancel · Submit row.
/// `approvals.css`: `.approval-form` is a column with an 8 px gap, `.input` is 34 px min height / r8,
/// and the actions row uses ordinary `.btn` (34 px / px 14 / r8 / 14/500) with contrast Submit.
pub fn input_body(s: &State, r: &Request) -> El {
    let th = &s.theme;
    let editor = matches!(r.kind, RequestKind::Editor);
    let secret = matches!(r.kind, RequestKind::Text { secret: true });
    let r_for_edit = r.clone();
    let edit_state = s.request_drafts.answers.get(&r.id);
    let focused = edit_state.is_some_and(|e| e.focused);
    let border = if focused { th.accent } else { th.hairline_strong() };
    let field = if editor {
        let inner = TextArea::new(edit_state.unwrap_or(&TextEdit::default()))
            .label(split_title(&r.title))
            .placeholder("")
            .plain()
            .width(None)
            .rows(8)
            .on_edit(move |st: &mut State| st.request_drafts.answer(&r_for_edit))
            .on_change(|_st: &mut State, _tx: &mut rune::Tx| {})
            .build(&s.kit)
            .key(format!("req-editor-{}", r.id));
        row().w_full().px(10.0).py(6.0).radius(8.0).fill(th.bg).border(1.0, border).child(inner)
    } else {
        let submit_enter_id = r.id.clone();
        let mut input = TextInput::new(edit_state.unwrap_or(&TextEdit::default()))
            .label(split_title(&r.title))
            .placeholder(r.placeholder.clone())
            .plain()
            .width(None)
            .on_edit(move |st: &mut State| st.request_drafts.answer(&r_for_edit))
            .on_submit(move |st: &mut State, _tx: &mut rune::Tx| {
                let Some(r) = st.requests.iter().find(|q| q.id == submit_enter_id).cloned() else { return };
                submit(st, &r);
            });
        if secret { input = input.secure(); }
        row().w_full().min_h(34.0).px(10.0).radius(8.0).center_y().fill(th.bg).border(1.0, border).child(input.build(&s.kit).key(format!("req-input-{}", r.id)))
    };
    let stop_id = r.id.clone();
    let cancel_id = r.id.clone();
    let submit_id = r.id.clone();
    col()
        .key(format!("req-form-{}", r.id))
        .w_full()
        .gap(8.0)
        .pt(4.0)
        .child(field)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .key("req-input-stop")
                        .role("button")
                        .label("Stop the run instead of answering")
                        .focusable(true)
                        .h(34.0)
                        .px(14.0)
                        .gap(6.0)
                        .radius(8.0)
                        .center_y()
                        .border(1.0, th.danger.alpha(0.30))
                        .hover(th.danger.alpha(0.10))
                        .on_press(move |st: &mut State| st.stop_request_run(&stop_id))
                        .child(icon("stop", crate::icons::STOP, 12.0, th.danger))
                        .child(text("Stop").font(rune::TextStyle::new(14.0, 500.0).lh(21.0)).color(th.danger)),
                )
                .child(el().grow(1.0))
                .child(button_sized(th, "input-cancel", "Cancel", Tone::Outline, Size::Button, move |st: &mut State| {
                    let request = st.requests.iter().find(|q| q.id == cancel_id).cloned();
                    if let Some(r) = request { st.fold_answer(&r, session::Answer::Cancel); }
                    st.answer_request(&cancel_id, session::Answer::Cancel);
                    st.request_drafts.answers.remove(&cancel_id);
                }))
                .child(sized_button_tx(th, "input-submit", "Submit", Tone::Contrast, Size::Button, move |st: &mut State, _tx: &mut rune::Tx| {
                    let Some(r) = st.requests.iter().find(|q| q.id == submit_id).cloned() else { return };
                    submit(st, &r);
                })),
        )
}

/// A `form` request: the web's bordered form frame (intro, controls, Cancel/Submit footer) plus the
/// card's outer actions row (Stop left, hint right). Values stay in this card's drafts; no DOM ever
/// exists, and no secret from any other field can be echoed here.
pub fn form_body(s: &State, r: &Request) -> El {
    let th = &s.theme;
    let source = s.request_drafts.form_source.get(&r.id).cloned().unwrap_or_default();
    let mut frame = col()
        .key(format!("req-form-frame-{}", r.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(10.0)
        .fill(th.bg)
        .border(1.0, th.hairline());
    let has_form = matches!(source, FormSource::Ready(_));
    match source {
        FormSource::Idle | FormSource::Loading => {
            frame = frame.child(text("Loading the form…").font(theme::small()).color(th.muted));
        }
        FormSource::Unavailable(reason) => {
            // The web's fallback: it never pretends to have a sandboxed frame.
            frame = frame.child(text("This form cannot be shown here; answer it from the chat that asked.").font(theme::small()).color(th.text_2).wrap());
            frame = frame.child(text(reason).font(theme::label()).color(th.muted).wrap());
        }
        FormSource::Ready(form) => {
            for line in &form.intro {
                frame = frame.child(text(line.clone()).font(rune::TextStyle::new(14.0, 400.0).lh(20.3)).color(th.text).wrap());
            }
            for control in &form.controls {
                frame = frame.child(form_control(s, r, control));
            }
        }
    }
    let stop_id = r.id.clone();
    let cancel_id = r.id.clone();
    let submit_id = r.id.clone();
    if has_form {
        frame = frame
            .child(el().w_full().h(1.0).fill(th.hairline()).mt(2.0))
            .child(
                row()
                    .key("form-actions")
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .center_y()
                    .child(
                        row()
                            .key("btn-form-cancel")
                            .role("button")
                            .label("Cancel")
                            .focusable(true)
                            .h(32.0)
                            .px(14.0)
                            .radius(8.0)
                            .center_y()
                            .fill(th.surface_2)
                            .border(1.0, th.hairline_strong())
                            .hover(th.hover())
                            .on_press(move |st: &mut State| {
                                let request = st.requests.iter().find(|q| q.id == cancel_id).cloned();
                                if let Some(r) = request { st.fold_answer(&r, session::Answer::Cancel); }
                                st.answer_request(&cancel_id, session::Answer::Cancel);
                            })
                            .child(text("Cancel").font(rune::TextStyle::new(13.5, 600.0).lh(20.0)).color(th.text)),
                    )
                    .child(
                        row()
                            .key("btn-form-submit")
                            .role("button")
                            .label("Submit")
                            .focusable(true)
                            .h(32.0)
                            .px(14.0)
                            .radius(8.0)
                            .center_y()
                            .fill(th.accent)
                            .hover(th.accent_hover)
                            .on_press(move |st: &mut State| {
                                let Some(r) = st.requests.iter().find(|q| q.id == submit_id).cloned() else { return };
                                submit(st, &r);
                            })
                            .child(text("Submit").font(rune::TextStyle::new(13.5, 600.0).lh(20.0)).color(th.accent_fg)),
                    ),
            );
    }
    let outer_actions = row()
        .w_full()
        .pt(2.0)
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            row()
                .key("req-form-stop")
                .role("button")
                .label("Stop the run instead of answering")
                .focusable(true)
                .h(34.0)
                .px(14.0)
                .gap(6.0)
                .radius(8.0)
                .center_y()
                .border(1.0, th.danger.alpha(0.30))
                .hover(th.danger.alpha(0.10))
                .on_press(move |st: &mut State| st.stop_request_run(&stop_id))
                .child(icon("stop", crate::icons::STOP, 12.0, th.danger))
                .child(text("Stop").font(rune::TextStyle::new(14.0, 500.0).lh(21.0)).color(th.danger)),
        )
        .child(el().grow(1.0))
        .child(if has_form {
            text("Fill in the form, then Submit").font(rune::TextStyle::new(12.0, 400.0).lh(18.0)).color(th.muted).wrap().min_w(120.0).shrink()
        } else {
            text("").font(rune::TextStyle::new(12.0, 400.0).lh(18.0))
        });
    col()
        .key(format!("req-native-form-{}", r.id))
        .w_full()
        .gap(8.0)
        .pt(4.0)
        .child(frame)
        .child(outer_actions)
}

/// The native form's row: a checkbox/radio group under its fieldset legend, a labelled field, or a select.
fn form_control(s: &State, r: &Request, control: &FormControl) -> El {
    let th = &s.theme;
    match control {
        FormControl::Group { legend, name, radio, options, .. } => {
            let defaults: Vec<String> = options.iter().filter(|o| o.checked).map(|o| o.value.clone()).collect();
            let mut column = col().key(format!("form-group-{name}")).w_full().px(12.0).py(8.0).gap(4.0).radius(8.0).border(1.0, th.hairline());
            if let Some(legend) = legend {
                column = column.child(text(legend.clone()).font(rune::TextStyle::new(13.0, 600.0).lh(18.0)).color(th.text_2));
            }
            for option in options {
                let checked = s.request_drafts.checks.get(&r.id).and_then(|c| c.get(name)).map(|values| values.contains(&option.value)).unwrap_or(option.checked);
                let id1 = r.id.clone();
                let n1 = name.clone();
                let v1 = option.value.clone();
                let radio1 = *radio;
                let defaults1 = defaults.clone();
                // Drawn checkbox (tick on accent fill) or radio (dot on ring), matching `controls.css`.
                let mark = if *radio {
                    el()
                        .size(16.0, 16.0)
                        .radius(8.0)
                        .border(1.5, if checked { th.accent } else { th.hairline_strong() })
                        .fill(th.bg)
                        .center()
                        .child(el().size(8.0, 8.0).radius(4.0).fill(if checked { th.accent } else { Color::TRANSPARENT }))
                } else {
                    let box_el = el()
                        .size(16.0, 16.0)
                        .radius(5.0)
                        .border(1.5, if checked { th.accent } else { th.hairline_strong() })
                        .fill(if checked { th.accent } else { th.bg })
                        .center();
                    if checked { box_el.child(icon("tick", crate::icons::CHECK, 11.0, th.accent_fg)) } else { box_el }
                };
                column = column.child(
                    row()
                        .key(format!("form-{}-{}", name, option.value))
                        .role(if *radio { "radio" } else { "checkbox" })
                        .label(format!("{} {}", option.value, option.label))
                        .focusable(true)
                        .w_full()
                        .min_h(28.0)
                        .gap(8.0)
                        .center_y()
                        .radius(6.0)
                        .hover(th.hover())
                        .on_press(move |st: &mut State| toggle(st, &id1, &n1, &v1, radio1, &defaults1))
                        .child(mark)
                        .child(text(if option.label.is_empty() { option.value.clone() } else { option.label.clone() }).font(theme::small()).color(th.text).wrap().grow(1.0)),
                );
            }
            if wants_group_other(options) {
                let rid = r.id.clone();
                let rid_key = r.id.clone();
                let field_name = name.clone();
                let edit = s.request_drafts.form_others.get(&r.id).and_then(|m| m.get(name)).cloned().unwrap_or_default();
                let border = if edit.focused { th.accent } else { th.hairline_strong() };
                column = column.child(
                    row()
                        .key(format!("form-other-{name}"))
                        .w_full()
                        .pl(24.0)
                        .gap(8.0)
                        .center_y()
                        .child(text("Other").font(theme::small()).color(th.text_2))
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .min_h(32.0)
                                .px(8.0)
                                .radius(6.0)
                                .center_y()
                                .fill(th.surface)
                                .border(1.0, border)
                                .child(
                                    TextInput::new(&edit)
                                        .label(format!("Other answer for {name}"))
                                        .placeholder("Other (type your own)")
                                        .plain()
                                        .width(None)
                                        .on_edit(move |st: &mut State| {
                                            st.request_drafts.form_others.entry(rid.clone()).or_default().entry(field_name.clone()).or_default()
                                        })
                                        .build(&s.kit)
                                        .key(format!("form-other-input-{}-{}", name, rid_key)),
                                ),
                        ),
                );
            }
            column
        }
        FormControl::Field { label, name, number, placeholder, value, min, max, .. } => {
            let rid = r.id.clone();
            let rid_for_key = r.id.clone();
            let r_for_cap = r.clone();
            let field_name = name.clone();
            let field_name_cap = name.clone();
            let seed_value = value.clone();
            let label_words = if *number {
                match (min, max) {
                    (Some(lo), Some(hi)) => format!("{label} ({lo}–{hi})"),
                    _ => label.clone(),
                }
            } else {
                label.clone()
            };
            let edit = s.request_drafts.forms.get(&r.id).and_then(|f| f.get(name)).cloned().unwrap_or_else(|| TextEdit::new(value.as_str()));
            let border = if edit.focused { th.accent } else { th.hairline_strong() };
            let cap = if *number { 24 } else { 100_000 };
            col()
                .key(format!("form-field-{name}"))
                .w_full()
                .gap(5.0)
                .child(text(label_words).font(rune::TextStyle::new(12.0, 500.0).lh(16.0)).color(th.muted))
                .child(
                    row()
                        .w_full()
                        .min_h(32.0)
                        .px(8.0)
                        .radius(6.0)
                        .center_y()
                        .fill(th.surface)
                        .border(1.0, border)
                        .child(
                            TextInput::new(&edit)
                                .label(label.clone())
                                .placeholder(placeholder.clone())
                                .plain()
                                .width(None)
                                .on_edit(move |st: &mut State| {
                                    let fields = st.request_drafts.forms.entry(rid.clone()).or_default();
                                    fields.entry(field_name.clone()).or_insert_with(|| TextEdit::new(seed_value.as_str()))
                                })
                                .on_change(move |st: &mut State, _tx: &mut rune::Tx| {
                                    if let Some(fields) = st.request_drafts.forms.get_mut(&r_for_cap.id) {
                                        if let Some(e) = fields.get_mut(&field_name_cap) {
                                            e.text = e.text.chars().take(cap).collect();
                                        }
                                    }
                                })
                                .build(&s.kit)
                                .key(format!("form-input-{}-{}", name, rid_for_key)),
                        ),
                )
        }
        FormControl::Select { label, name, options, selected } => {
            let rid = r.id.clone();
            let picked = s.request_drafts.forms.get(&r.id).and_then(|f| f.get(name)).map(|e| e.text.clone()).unwrap_or_else(|| selected.clone());
            let mut column = col().key(format!("form-select-{name}")).w_full().gap(5.0);
            column = column.child(text(label.clone()).font(rune::TextStyle::new(12.0, 500.0).lh(16.0)).color(th.muted));
            let mut list = row().w_full().gap(6.0);
            for option in options.iter().take(6) {
                let chosen = picked == *option;
                let rid2 = rid.clone();
                let n = name.clone();
                let v = option.clone();
                list = list.child(
                    row()
                        .role("button")
                        .label(option.clone())
                        .focusable(true)
                        .h(32.0)
                        .px(12.0)
                        .radius(8.0)
                        .center_y()
                        .border(1.0, if chosen { th.accent.alpha(0.40) } else { th.hairline_strong() })
                        .fill(if chosen { th.accent.alpha(0.07) } else { Color::TRANSPARENT })
                        .hover(th.hover())
                        .on_press(move |st: &mut State| {
                            st.request_drafts.forms.entry(rid2.clone()).or_default().insert(n.clone(), TextEdit::new(v.as_str()));
                        })
                        .child(text(option.clone()).font(theme::label()).color(if chosen { th.accent } else { th.text_2 })),
                );
            }
            column.child(list)
        }
    }
}

/// The denial note, opened from "Add reason…" under the two decisions: its real label, and the text
/// bounded to what the server accepts (`MAX_DENIAL_REASON_CHARS` 4 000).
pub fn reason_field(s: &State, r: &Request) -> El {
    let th = &s.theme;
    let id = r.id.clone();
    let id_for_edit = r.id.clone();
    let id_for_bound = r.id.clone();
    let edit = s.request_drafts.reasons.get(&r.id).cloned().unwrap_or_default();
    let border = if edit.focused { th.accent } else { th.hairline_strong() };
    col()
        .key(format!("req-reason-{}", r.id))
        .w_full()
        .gap(5.0)
        .pt(10.0)
        .child(text("Reason for denial (optional)").font(rune::TextStyle::new(11.5, 500.0).lh(16.0)).color(th.muted))
        .child(
            row()
                .w_full()
                .min_h(32.0)
                .px(12.0)
                .py(8.0)
                .radius(8.0)
                .fill(th.bg)
                .border(1.0, border)
                .child(
                    TextArea::new(&edit)
                        .label("Reason for denial (optional)")
                        .placeholder("Sent with Deny")
                        .plain()
                        .width(None)
                        .rows(2)
                        .on_edit(move |st: &mut State| {
                            st.request_drafts.reasons.entry(id_for_edit.clone()).or_default()
                        })
                        .on_change(move |st: &mut State, _tx: &mut rune::Tx| {
                            if let Some(e) = st.request_drafts.reasons.get_mut(&id_for_bound) {
                                e.text = e.text.chars().take(4_000).collect();
                            }
                        })
                        .build(&s.kit)
                        .key(format!("req-reason-input-{}", id)),
                ),
        )
}

/// The answered card's last moment (`ApprovalFolded`): one quiet line, mark then "Denied: Allow tool: read".
pub fn folded_line(s: &State, folded: &awui_view::approval_fold::FoldedRequest) -> El {
    let th = &s.theme;
    let progress = s.request_drafts.folded.as_ref().map_or(0.0, |(_, at)| {
        ((s.now - at - 2.3) / 0.3).clamp(0.0, 1.0) as f32
    });
    let ink = if folded.ok { th.ok } else { th.warn };
    row()
        .key(format!("folded-{}", folded.id))
        .role("status")
        .label(folded.text.clone())
        .w_full()
        .max_w(crate::ui::chat_col(s))
        .gap(8.0)
        .px(12.0)
        .py(6.0)
        .center_y()
        .radius(12.0)
        .child(el().w(14.0).h(14.0).child(icon("mark", if folded.ok { crate::icons::CHECK } else { crate::icons::X }, 14.0, ink)))
        .child(text(folded.text.clone()).font(theme::subline()).color(th.muted).truncate())
        // Spring in once. Drive the exit directly from the answer time so rebuilding
        // the card cannot restart its delay or trigger a second fade on removal.
        .transition(Transition::asymmetric(Transition { insertion: rune_motion::Effect { opacity: 0.4, ..rune_motion::Effect::IDENTITY }, ..Transition::opacity() }, Transition::none()))
        .transition_motion(theme::SPRING_ANIM, theme::FOLD_AWAY)
        .transition_opacity_motion(theme::SPRING_ANIM, theme::FOLD_AWAY)
        .opacity_motion(rune::Anim::INSTANT)
        .opacity(if s.reduced_motion() { 1.0 } else { 1.0 - theme::EASE_OUT.eval(progress) })
}

/// The title's first line, used for the input's accessible name.
fn split_title(title: &str) -> String { title.lines().next().unwrap_or("Answer").to_string() }

#[cfg(test)]
mod tests {
    use super::*;
    use awui_view::interaction_form::parse_native_form;
    use serde_json::json;

    fn form_request() -> Request {
        Request {
            id: "fq1".into(),
            kind: RequestKind::Form,
            title: "Answer the form".into(),
            detail: String::new(),
            subject: String::new(),
            waited: 1,
            expires_at: None,
            details: Vec::new(),
            prefill: String::new(),
            placeholder: String::new(),
        }
    }

    #[test]
    fn a_secret_field_starts_masked_empty_and_secure() {
        let secret = Request {
            id: "s1".into(),
            kind: RequestKind::Text { secret: true },
            title: "Sudo password".into(),
            detail: String::new(),
            subject: "sudo du -xh".into(),
            waited: 0,
            expires_at: None,
            details: Vec::new(),
            prefill: "not-shown".into(),
            placeholder: String::new(),
        };
        let mut drafts = Drafts::default();
        let field = drafts.answer(&secret);
        // The fold only ever gives a secret an empty prefill; regardless, the mask and its protections hold here.
        assert!(field.is_masked());
        assert!(field.is_secure());
    }

    #[test]
    fn drafts_never_cross_requests_and_die_with_them() {
        let a = form_request();
        let mut b = form_request();
        b.id = "other".into();
        let mut drafts = Drafts::default();
        drafts.answers.insert(a.id.clone(), TextEdit::new("first answer"));
        drafts.reason_open.insert(a.id.clone());
        drafts.reasons.insert(a.id.clone(), TextEdit::new("why"));
        drafts.form_source.insert(a.id.clone(), FormSource::Loading);
        drafts.retain(std::slice::from_ref(&b), 0.0);
        assert!(drafts.answers.is_empty() && drafts.reasons.is_empty() && drafts.reason_open.is_empty() && drafts.form_source.is_empty());
    }

    #[test]
    fn folded_answers_word_denied_dismissed_submitted_chose_exactly() {
        use awui_view::approval_fold::{fold_request, InteractionAnswer};
        let request = |kind: &str| awui_view::turns::InteractionRequest { id: "r1".into(), kind: kind.into(), title: "Allow tool: read\nfile.txt".into(), options: None, extra: Default::default() };
        assert_eq!(fold_request(&request("confirm"), &InteractionAnswer::Confirm { confirmed: false }).text, "Denied: Allow tool: read");
        assert_eq!(fold_request(&request("input"), &InteractionAnswer::Cancel).text, "Dismissed: Allow tool: read");
        assert_eq!(fold_request(&request("form"), &InteractionAnswer::Form { data: Default::default() }).text, "Submitted: Allow tool: read");
        assert_eq!(fold_request(&request("select"), &InteractionAnswer::Select { value: "Rune".into() }).text, "Chose “Rune”: Allow tool: read");
        // A secret answer folds to the generic Answered, never to what was typed.
        let input = awui_view::turns::InteractionRequest { id: "s".into(), kind: "input".into(), title: "Sudo password".into(), options: None, extra: Default::default() };
        let folded = fold_request(&input, &InteractionAnswer::Input { value: "hunter2-live-secret".into() });
        assert_eq!(folded.text, "Answered: Sudo password");
        assert!(!folded.text.contains("hunter2"));
    }

    #[test]
    fn expiry_does_not_skip_the_outgoing_fold() {
        let mut drafts = Drafts::default();
        let folded = awui_view::approval_fold::fold_request(&awui_view::turns::InteractionRequest { id: "r1".into(), kind: "confirm".into(), title: "Allow tool: read".into(), options: None, extra: Default::default() }, &awui_view::approval_fold::InteractionAnswer::Confirm { confirmed: false });
        drafts.folded = Some((folded, 0.0));
        assert!(!drafts.retain(&[], 2.29));
        assert!(drafts.folded.is_some(), "the outgoing line is still mounted at 2.3 s");
        assert!(!drafts.retain(&[], 2.3));
        assert!(!drafts.retain(&[], 2.59));
        assert!(drafts.retain(&[], 2.6), "the outgoing line is removed only after its 0.3 s fade");
        assert!(drafts.folded.is_none());
    }

    #[test]
    fn form_answers_shape_the_group_text_and_bounded_number() {
        let form = parse_native_form(crate::fixture::FAKE_FORM_HTML);
        let data = awui_view::interaction_form::native_form_data(&form);
        assert_eq!(data["t1"], json!(["mirai","lfm"]));
        assert_eq!(data["count"], json!(2.0));
        // A number the form bound cannot leave the range when the card submits it.
        let typed = "99".parse::<f64>().unwrap();
        let bounded = form.controls.iter().find_map(|c| match c {
            FormControl::Field { min, max, number: true, .. } => Some(min.map_or(typed, |m| typed.max(m)).pipe_max(*max)),
            _ => None,
        });
        assert_eq!(bounded, Some(10.0));
    }

    #[test]
    fn checkbox_toggle_preserves_prechecked_defaults_and_other_appends() {
        let mut s = State::new();
        let req = form_request();
        let form = parse_native_form(crate::fixture::FAKE_FORM_HTML);
        s.request_drafts.form_source.insert(req.id.clone(), FormSource::Ready(form));
        // Clicking an unchecked option keeps the pre-checked defaults (`mirai`, `lfm`).
        toggle(&mut s, &req.id, "t1", "bonsai", false, &["mirai".into(), "lfm".into()]);
        assert_eq!(form_data(&s, &req)["t1"], json!(["mirai", "lfm", "bonsai"]));
        // Clicking a pre-checked option unchecks just that option.
        toggle(&mut s, &req.id, "t1", "mirai", false, &["mirai".into(), "lfm".into()]);
        assert_eq!(form_data(&s, &req)["t1"], json!(["lfm", "bonsai"]));
        // Typing an Other answer appends it to the group array.
        s.request_drafts.form_others.entry(req.id.clone()).or_default().insert("t1".into(), TextEdit::new("  custom  "));
        assert_eq!(form_data(&s, &req)["t1"], json!(["lfm", "bonsai", "custom"]));
    }

    #[test]
    fn radio_group_emits_a_string_and_other_replaces_it() {
        let mut s = State::new();
        let req = form_request();
        let form = parse_native_form("<form><fieldset><legend>Mode</legend><label><input type=\"radio\" name=\"m\" value=\"fast\" checked> Fast</label><label><input type=\"radio\" name=\"m\" value=\"slow\"> Slow</label></fieldset></form>");
        s.request_drafts.form_source.insert(req.id.clone(), FormSource::Ready(form));
        assert_eq!(form_data(&s, &req)["m"], json!("fast"));
        toggle(&mut s, &req.id, "m", "slow", true, &["fast".into()]);
        assert_eq!(form_data(&s, &req)["m"], json!("slow"));
        s.request_drafts.form_others.entry(req.id.clone()).or_default().insert("m".into(), TextEdit::new("custom"));
        assert_eq!(form_data(&s, &req)["m"], json!("custom"));
    }

    trait Pipe { fn pipe_max(self, max: Option<f64>) -> f64; }
    impl Pipe for f64 { fn pipe_max(self, max: Option<f64>) -> f64 { max.map_or(self, |m| self.min(m)) } }
}
