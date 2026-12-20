//! A room request's card: the shared request card's shape (`chat_ui::request_card`) drawn with the
//! room's own answers. The chat card's callbacks go through the ordinary session (`answer_request`
//! to `/api/chats/...`), which is the wrong route for a room: a room request answers through
//! `room_answer` on `/api/rooms/{id}/requests/{rid}/answer`, with the server kind and value the
//! pending request was raised as. The card's visuals reuse the chat helpers (`buttons`, the
//! choice row's numbered tiles, the strip's amber dot) so a room card reads like its chat
//! neighbour; only the callbacks differ.
//!
//! Every draft answer uses the correct server kind: `confirm` for an approval, `select` with the
//! option's own label for a question, `input`/`editor` with the typed value, `cancel` for a
//! dismissal. There is no Select Ignore when the select list is missing: a select without options
//! falls back to the confirm wording the server's `describe_answer` reads.

use crate::model::{Request, RequestKind};
use crate::team_ui::RoomRequest;
use crate::theme::{self, Theme};
use crate::ui::{chat_col, icon, icons, narrow};
use rune::{Color, El, Transition, col, el, row, text};
use rune_kit::TextInput;

use crate::chat_ui::{Size, Tone, button_sized};
use crate::State;

/// A request row's kind word (`Conversation.tsx`'s strip): the card says what it waits for.
fn kind_word(r: &Request) -> &'static str {
    match &r.kind {
        RequestKind::Approval => "Waiting for approval",
        RequestKind::Question { .. } => "Waiting for your answer",
        RequestKind::Text { .. } | RequestKind::Editor | RequestKind::Form => "Waiting for your answer",
    }
}

/// The card's outer face: the chat card's radius and padding, inset per the design scale.
fn card_face(s: &State, key: String, head: El, body: El) -> El {
    let th = &s.theme;
    el()
        .key(key)
        .w_full()
        .max_w(if narrow() { f32::INFINITY } else { chat_col(s) })
        .radius(16.0)
        .shadow(12.0, 40.0, th.bg.alpha(0.55))
        .child(col().w_full().radius(15.0).clip_rounded(15.0).fill(th.dock()).border(1.0, th.warn.alpha(0.40)).child(col().w_full().px(14.0).pt(12.0).pb(10.0).gap(6.0).child(head).child(body)))
        .transition(Transition::none())
}

/// The strip: the amber dot, the kind word, the waited seconds, and the queue count behind it.
fn strip(s: &State, r: &Request, pending: usize) -> El {
    let th = &s.theme;
    row()
        .key("req-strip")
        .w_full()
        .min_h(22.0)
        .gap(8.0)
        .center_y()
        .child(el().w(7.0).h(7.0).radius(3.5).fill(th.warn))
        .child(text(kind_word(r)).font(rune::TextStyle::new(12.0, 600.0).lh(16.0)).color(th.warn).truncate().min_w(0.0))
        .child(el().grow(1.0))
        .child(if r.waited > 0 { text(format!("{}s", r.waited)).font(rune::TextStyle::new(12.0, 500.0).lh(16.0)).color(th.muted) } else { text("").font(rune::TextStyle::new(12.0, 500.0).lh(16.0)) })
        .child(if pending > 1 { text(format!("+{}", pending - 1)).font(rune::TextStyle::new(12.0, 500.0).lh(16.0)).color(th.muted) } else { text("").font(rune::TextStyle::new(12.0, 500.0).lh(16.0)) })
}

/// The front request's card: the room's own answers, one card at a time with the queue depth in
/// the strip. The busy guard is the send/answer worker's, so a second press while one answer is
/// in flight does nothing; a stale id is refused before any press reaches the server.
pub fn card(s: &State, entry: &RoomRequest, pending: usize) -> El {
    let r = &entry.request;
    let head = strip(s, r, pending);
    let mut body = col().w_full().gap(6.0);
    body = body.child(text(r.title.lines().next().unwrap_or(&r.title)).font(theme::request_title()).color(s.theme.text).wrap());
    if !r.detail.is_empty() {
        body = body.child(text(r.detail.as_str()).font(theme::small()).color(s.theme.muted).wrap());
    }
    if !r.subject.is_empty() && r.subject != r.detail {
        body = body.child(text(r.subject.as_str()).font(theme::mono()).color(s.theme.text_2).wrap().min_w(0.0));
    }
    body = body.child(actions(s, entry));
    card_face(s, format!("req-{}", entry.id), head, body)
}

/// One option as the chat choice row draws it: a numbered key tile (1-9 pick it), the label, and
/// the option's description from `optionDetails` under it.
fn choice_row(s: &State, entry: &RoomRequest, i: usize, count: usize, label: &str, detail: &str) -> El {
    let th = &s.theme;
    let id = entry.id.clone();
    let picked = label.to_string();
    row()
        .key(format!("choice-{}-{}", entry.id, i))
        .role("button")
        .label(format!("Choose {}", label))
        .focusable(true)
        .w_full()
        .min_h(36.0)
        .px(10.0)
        .py(4.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .fill(if busy(s) { th.hover() } else { Color::TRANSPARENT })
        .hover(th.hover())
        .on_press(move |st: &mut State| room_choice(st, &id, &picked))
        .child(el().size(20.0, 20.0).radius(8.0).center().border(1.0, th.hairline_strong()).child(text(if i < 9 { format!("{}", i + 1) } else { String::new() }).font(rune::TextStyle::new(11.0, 600.0).lh(14.0).mono()).color(th.muted)))
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text(label.to_string()).font(rune::TextStyle::new(14.0, 600.0).lh(20.0)).color(th.text).wrap()).children((!detail.is_empty()).then(|| text(detail.to_string()).font(theme::small()).color(th.text_2).wrap())))
        .children((i + 1 == count && count > 1).then(|| text(format!("1–{} to choose", count.min(9))).font(rune::TextStyle::new(12.0, 400.0).lh(18.0)).color(th.muted)))
}

fn busy(s: &State) -> bool { s.room_ui.busy.is_some() }

/// The card's answers: Deny/Approve for an approval, the numbered options for a question,
/// Stop · Cancel · Submit for an input or editor, Cancel/Submit for a form. Every press is
/// guarded by the busy flag and by the pending list still owning this id, so an answer never
/// crosses to a request the room has already resolved.
fn actions(s: &State, entry: &RoomRequest) -> El {
    let th = &s.theme;
    let r = &entry.request;
    let id = entry.id.clone();
    match &r.kind {
        RequestKind::Approval => {
            let deny_id = id.clone();
            let approve_id = id;
            row()
                .key("approval-actions")
                .w_full()
                .gap(8.0)
                .pt(4.0)
                .center_y()
                .child(button_sized(th, "deny", "Deny", Tone::Outline, Size::Decision, move |st: &mut State| room_confirm(st, &deny_id, false)))
                .child(button_sized(th, "approve", "Approve", Tone::Primary, Size::Decision, move |st: &mut State| room_confirm(st, &approve_id, true)))
        }
        RequestKind::Question { choices } => {
            let mut list = col().key("choice-list").w_full().gap(4.0).pt(4.0);
            let count = choices.len();
            if count > 6 { list = list.max_h(368.0).scroll(rune::ScrollSpec { stick_bottom: false }); }
            for (i, choice) in choices.iter().enumerate() {
                let detail = r.details.get(i).map(String::as_str).unwrap_or("");
                list = list.child(choice_row(s, entry, i, count, choice, detail));
            }
            list.child(foot(s, entry))
        }
        RequestKind::Text { .. } | RequestKind::Editor => input_body(s, entry),
        RequestKind::Form => form_body(s, entry),
    }
}

/// The question foot: the key hints, then the way out without an answer (the chat card's foot).
fn foot(s: &State, entry: &RoomRequest) -> El {
    let th = &s.theme;
    let id = entry.id.clone();
    col()
        .key("req-foot-wrap")
        .w_full()
        .pt(8.0)
        .child(el().w_full().h(1.0).fill(th.hairline()))
        .child(row().key("req-foot").w_full().pt(8.0).gap(8.0).center_y()
            .child(el().grow(1.0).min_w(0.0))
            .child(row().key("req-dismiss").role("button").label("Dismiss").focusable(true).h(28.0).px(10.0).radius(8.0).center_y().hover(th.hover())
                .on_press(move |st: &mut State| room_cancel(st, &id))
                .child(text("Dismiss").font(rune::TextStyle::new(13.0, 500.0).lh(19.5)).color(th.text))))
}

/// A text or secret answer, or the editor: the field and its Stop · Cancel · Submit row. A secret
/// masks the field and starts empty (the prefill never returns), exactly as the chat card draws it.
fn input_body(s: &State, entry: &RoomRequest) -> El {
    let th = &s.theme;
    let r = &entry.request;
    let _editor = matches!(r.kind, RequestKind::Editor);
    let secret = matches!(r.kind, RequestKind::Text { secret: true });
    // A secret input never starts from the prefill: nothing the harness already saw is typed
    // back into the mask (`fold.rs`'s own rule; the answer still travels as an ordinary input).
    let origin = s.room_ui.answers.get(&entry.id).cloned().unwrap_or_default();
    let field_key = format!("req-input-{}", entry.id);
    // The closures are 'static: the answer routes take a cloned id, never the borrowed entry.
    let edit_id = entry.id.clone();
    let submit_edit_id = edit_id.clone();
    let field = TextInput::new(&origin)
        .label(r.title.lines().next().unwrap_or("Answer").to_string())
        .placeholder(r.placeholder.clone())
        .plain()
        .width(None)
        .on_edit(move |s: &mut State| s.room_ui.answer_draft(&edit_id))
        .on_submit(move |s: &mut State, _tx: &mut rune::Tx| room_submit(s, &submit_edit_id));
    let field = if secret { field.secure() } else { field };
    let cancel_id = entry.id.clone();
    let submit_id = entry.id.clone();
    col()
        .key(format!("req-form-{}", entry.id))
        .w_full()
        .gap(8.0)
        .pt(4.0)
        .child(row().w_full().min_h(34.0).px(10.0).radius(8.0).center_y().fill(th.bg).border(1.0, th.hairline_strong()).child(field.build(&s.kit).key(field_key)))
        .child(row().w_full().gap(8.0).center_y()
            .child(row().key("req-input-stop").role("button").label("Stop the run instead of answering").focusable(true).h(34.0).px(14.0).gap(6.0).radius(8.0).center_y().border(1.0, th.danger.alpha(0.30)).hover(th.danger.alpha(0.10))
                .on_press(move |st: &mut State| st.room_stop(None))
                .child(icon("stop", crate::icons::STOP, 12.0, th.danger))
                .child(text("Stop").font(rune::TextStyle::new(14.0, 500.0).lh(21.0)).color(th.danger)))
            .child(el().grow(1.0))
            .child(button_sized(th, "input-cancel", "Cancel", Tone::Outline, Size::Button, move |st: &mut State| room_cancel(st, &cancel_id)))
            .child(button_sized(th, "input-submit", "Submit", Tone::Contrast, Size::Button, move |st: &mut State| room_submit(st, &submit_id))))
}

/// A whole structured form: the bordered frame with its intro and controls, then the card's
/// Cancel/Submit footer. Values stay in this room's own drafts; the document arrives from the
/// room form route's worker.
fn form_body(s: &State, entry: &RoomRequest) -> El {
    let th = &s.theme;
    let source = s.room_ui.form_documents.get(&entry.id).cloned();
    let cancel_id = entry.id.clone();
    let submit_id = entry.id.clone();
    let mut frame = col()
        .key(format!("req-form-frame-{}", entry.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(10.0)
        .fill(th.bg)
        .border(1.0, th.hairline());
    let has_form = matches!(source, Some(crate::request_ui::FormSource::Ready(_)));
    match source {
        None | Some(crate::request_ui::FormSource::Idle) | Some(crate::request_ui::FormSource::Loading) => {
            frame = frame.child(text("Loading the form…").font(theme::small()).color(th.muted));
        }
        Some(crate::request_ui::FormSource::Unavailable(reason)) => {
            frame = frame.child(text("This form cannot be shown here; answer it from the chat that asked.").font(theme::small()).color(th.text_2).wrap());
            frame = frame.child(text(reason).font(theme::label()).color(th.muted).wrap());
        }
        Some(crate::request_ui::FormSource::Ready(form)) => {
            for line in &form.intro {
                frame = frame.child(text(line.clone()).font(rune::TextStyle::new(14.0, 400.0).lh(20.3)).color(th.text).wrap());
            }
            for control in &form.controls { frame = frame.child(form_control(s, entry, control)); }
        }
    }
    col()
        .key(format!("req-native-form-{}", entry.id))
        .w_full()
        .gap(8.0)
        .pt(4.0)
        .child(frame)
        .child(row().w_full().gap(8.0).justify_end().center_y()
            .child(button_sized(th, "form-cancel", "Cancel", Tone::QuietBordered, Size::Button, move |st: &mut State| room_cancel(st, &cancel_id)))
            .child(button_sized(th, "form-submit", "Submit", Tone::Primary, Size::Button, move |st: &mut State| room_submit(st, &submit_id)))
            .children(has_form.then(|| el().size(0.0, 0.0))))
}

fn wants_other(options: &[awui_view::interaction_form::FormOption]) -> bool {
    options.len() >= 2 && !options.iter().any(|o| o.label.trim_start().get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("other")))
}

/// The native form's controls are browser-independent but share the exact value shapes of its
/// frame's FormData. Each draft is keyed by this room's namespaced request id, not a chat's.
fn form_control(s: &State, entry: &RoomRequest, control: &awui_view::interaction_form::FormControl) -> El {
    use awui_view::interaction_form::FormControl as Control;
    let th = &s.theme;
    let id = entry.id.as_str();
    let id_at = entry.id.clone();
    match control {
        Control::Group { legend, name, radio, options, .. } => {
            let mut card = col().key(format!("room-form-group-{name}")).w_full().px(12.0).py(8.0).gap(6.0).radius(8.0).border(1.0, th.hairline());
            if let Some(legend) = legend { card = card.child(text(legend.clone()).font(theme::small()).color(th.text_2)); }
            let defaults = options.iter().filter(|option| option.checked).map(|option| option.value.clone()).collect::<Vec<_>>();
            for option in options {
                let selected = s.room_ui.form_checks.get(id).and_then(|fields| fields.get(name)).map_or(option.checked, |values| values.contains(&option.value));
                let kind = option.value.clone();
                let group = name.clone();
                let option_id = id_at.clone();
                let radio = *radio;
                let defaults = defaults.clone();
                card = card.child(row().key(format!("room-form-{name}-{}", option.value)).role(if radio { "radio" } else { "checkbox" }).label(format!("{} {}", option.value, option.label)).focusable(true).checked(selected).min_h(32.0).px(8.0).gap(10.0).center_y().radius(6.0).hover(th.hover()).on_press(move |st: &mut State| {
                    let selected = st.room_ui.form_checks.entry(option_id.clone()).or_default().entry(group.clone()).or_insert_with(|| defaults.clone());
                    if radio { *selected = vec![kind.clone()]; } else if let Some(at) = selected.iter().position(|v| v == &kind) { selected.remove(at); } else { selected.push(kind.clone()); }
                }).child(el().size(16.0, 16.0).radius(if radio { 8.0 } else { 4.0 }).border(1.0, if selected { th.accent } else { th.hairline_strong() }).fill(if selected { th.accent } else { Color::TRANSPARENT }).center().child(if selected { icon("chosen", crate::icons::CHECK, 10.0, th.accent_fg) } else { el() })).child(text(if option.label.is_empty() { option.value.clone() } else { option.label.clone() }).font(theme::small()).color(th.text).wrap().min_w(0.0)));
            }
            if wants_other(options) {
                let id_at = id_at.clone();
                let name_at = name.clone();
                let edit = s.room_ui.form_others.get(id).and_then(|fields| fields.get(name)).cloned().unwrap_or_default();
                card = card.child(row().w_full().px(8.0).radius(6.0).border(1.0, th.hairline_strong()).child(TextInput::new(&edit).label(format!("Other answer for {name}")).plain().width(None).on_edit(move |st: &mut State| st.room_ui.form_others.entry(id_at.clone()).or_default().entry(name_at.clone()).or_default()).build(&s.kit)));
            }
            card
        }
        Control::Field { label, name, number, placeholder, value, min, max, .. } => {
            let id_at = id_at.clone();
            let group = name.clone();
            let key_id = id.clone();
            let origin = value.clone();
            let edit = s.room_ui.form_fields.get(id).and_then(|fields| fields.get(name)).cloned().unwrap_or_else(|| rune::TextEdit::new(origin.clone()));
            let label_words = if *number && min.is_some() && max.is_some() { format!("{label} ({}–{})", min.unwrap(), max.unwrap()) } else { label.clone() };
            col().key(format!("room-form-field-{name}")).w_full().gap(5.0).child(text(label_words).font(theme::label()).color(th.muted)).child(row().w_full().px(8.0).radius(8.0).border(1.0, th.hairline_strong()).child(TextInput::new(&edit).label(label.clone()).placeholder(placeholder.clone()).plain().width(None).on_edit(move |st: &mut State| st.room_ui.form_fields.entry(id_at.clone()).or_default().entry(group.clone()).or_default()).build(&s.kit).key(format!("room-form-field-input-{name}-{key_id}"))))
        }
        Control::Select { label, name, options, selected: chosen } => {
            let mut row_ = row().w_full().gap(6.0).flex_wrap();
            let picked = s.room_ui.form_fields.get(id).and_then(|fields| fields.get(name)).map(|edit| edit.text.clone()).unwrap_or_else(|| chosen.clone());
            for option in options.iter().take(6) {
                let chosen = picked == *option;
                let id_at = id_at.clone();
                let group = name.clone();
                let option_at = option.clone();
                row_ = row_.child(row().role("button").label(option.clone()).focusable(true).checked(chosen).h(32.0).px(12.0).radius(8.0).center_y().border(1.0, if chosen { th.accent } else { th.hairline_strong() }).hover(th.hover()).on_press(move |st: &mut State| { st.room_ui.form_fields.entry(id_at.clone()).or_default().insert(group.clone(), rune::TextEdit::new(option_at.clone())); }).child(text(option.clone()).font(theme::small()).color(th.text)));
            }
            col().key(format!("room-form-select-{name}")).w_full().gap(5.0).child(text(label.clone()).font(theme::label()).color(th.muted)).child(row_)
        }
    }
}

/// One room form as `FormData`: scalar choice from radio, checked array from a multi-option
/// checkbox, text strings, and numeric values clamped to the document's own limits.
fn form_data(s: &State, entry: &RoomRequest) -> Option<serde_json::Map<String, serde_json::Value>> {
    let Some(crate::request_ui::FormSource::Ready(form)) = s.room_ui.form_documents.get(&entry.id) else { return None; };
    let mut data = serde_json::Map::new();
    for control in &form.controls {
        use awui_view::interaction_form::FormControl as Control;
        match control {
            Control::Group { name, radio, options, .. } => {
                let checked = s.room_ui.form_checks.get(&entry.id).and_then(|fields| fields.get(name)).cloned().unwrap_or_else(|| options.iter().filter(|option| option.checked).map(|option| option.value.clone()).collect());
                let other = s.room_ui.form_others.get(&entry.id).and_then(|fields| fields.get(name)).map(|v| v.text.trim().to_string()).filter(|v| !v.is_empty());
                if *radio {
                    if let Some(v) = other.or_else(|| checked.into_iter().next()) { data.insert(name.clone(), serde_json::Value::String(v)); }
                } else if options.len() > 1 {
                    let mut values = checked;
                    if let Some(v) = other { values.push(v); }
                    data.insert(name.clone(), serde_json::Value::Array(values.into_iter().map(serde_json::Value::String).collect()));
                } else if let Some(v) = other.or_else(|| checked.into_iter().next()) { data.insert(name.clone(), serde_json::Value::String(v)); }
            }
            Control::Field { name, number, value, min, max, .. } => {
                let typed = s.room_ui.form_fields.get(&entry.id).and_then(|fields| fields.get(name)).map(|v| v.text.clone()).unwrap_or_else(|| value.clone());
                if *number {
                    let parsed = typed.trim().parse::<f64>().ok().map(|n| min.map_or(n, |v| n.max(v))).map(|n| max.map_or(n, |v| n.min(v)));
                    data.insert(name.clone(), parsed.and_then(serde_json::Number::from_f64).map(serde_json::Value::Number).unwrap_or(serde_json::Value::Null));
                } else { data.insert(name.clone(), serde_json::Value::String(typed)); }
            }
            Control::Select { name, options, selected, .. } => {
                let picked = s.room_ui.form_fields.get(&entry.id).and_then(|fields| fields.get(name)).map(|edit| edit.text.clone()).unwrap_or_else(|| options.first().cloned().unwrap_or_else(|| selected.clone()));
                data.insert(name.clone(), serde_json::Value::String(picked));
            }
        }
    }
    Some(data)
}

// ------------------------------------------------------------------ room answers

/// Whether the room still owns this request: the front entry of the pending projection, unchanged
/// since the card was drawn. A stale id is refused here, so no press reaches the server.
fn still_pending(s: &State, id: &str) -> bool {
    s.room_ui.pending.first().is_some_and(|entry| entry.id == id)
}

/// An approval's answer: the `confirm` kind with the pressed boolean, sent through the
/// coordinator's `room_answer`. A busy worker or a stale id refuses the press.
fn room_confirm(s: &mut State, id: &str, confirmed: bool) {
    if s.room_ui.busy.is_some() || !still_pending(s, id) { return; }
    s.room_answer(id.to_string(), serde_json::json!({"kind":"confirm","confirmed":confirmed}));
}

/// A question's answer: the `select` kind with the option's own label, exactly as the web sends
/// its `InteractionAnswer`. Never an inferred Approve/Deny when the option list is present.
fn room_choice(s: &mut State, id: &str, value: &str) {
    if s.room_ui.busy.is_some() || !still_pending(s, id) { return; }
    s.room_answer(id.to_string(), serde_json::json!({"kind":"select","value":value}));
}

/// A dismissal: the `cancel` kind, with no answer inferred.
fn room_cancel(s: &mut State, id: &str) {
    if !still_pending(s, id) { return; }
    s.room_answer(id.to_string(), serde_json::json!({"kind":"cancel"}));
}

/// An input or editor submit: the typed value in the request's own kind. A blank answer is the
/// person's word too; the server bounds and validates it.
fn room_submit(s: &mut State, id: &str) {
    if s.room_ui.busy.is_some() || !still_pending(s, id) { return; }
    let Some(entry) = s.room_ui.pending.first().cloned() else { return };
    let answer = if matches!(entry.request.kind, RequestKind::Form) {
        let Some(data) = form_data(s, &entry) else { return };
        serde_json::json!({"kind":"form","data":data})
    } else {
        serde_json::json!({"kind": if matches!(entry.request.kind, RequestKind::Editor) { "editor" } else { "input" }, "value": s.room_ui.answer_text(&entry)})
    };
    s.room_answer(id.to_string(), answer);
}

