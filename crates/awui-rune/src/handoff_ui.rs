//! Handoff and terminal handover, with the same real source and writer plan as the web.
//! Worker replies update only the main chat's matched id, and an error never replaces its live stream.
use rune::{El, col, row, text};
use rune_kit::*;
use crate::{State, dialog};
use crate::theme::{self, Theme};
use crate::ui::icons;

#[derive(Default)]
pub struct Handoff {
    pub open: bool,
    pub choosing_target: bool,
    pub model_open: bool,
    pub source: awui_view::handoff::HandoffSource,
    pub writer_note: Option<String>,
    pub target: Option<awui_api::HarnessStatus>,
    pub models: Vec<awui_api::ModelInfo>,
    pub limits: serde_json::Value,
    pub how: String,
    pub model: Option<String>,
    pub written: bool,
    pub busy: bool,
    pub at: f64,
    pub late: bool,
    pub error: Option<String>,
}
impl Handoff {

    pub fn options(&self) -> serde_json::Value { crate::r2::options(&self.how, self.model.as_deref(), self.written) }
}

#[derive(Default)]
pub struct Handover {
    pub pick: Option<awui_view::session_groups::ProjectSession>,
    pub held: bool,

    pub command: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
}

pub fn model_dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.handoff.model_open { return None; }
    let mut body = col().w_full().px(16.0).py(12.0).gap(8.0);
    body = body.child(dialog::choice(s, "handoff-default-model".into(), "Default model", "Let the target harness decide", s.handoff.model.is_none(), false, |s: &mut State| s.handoff.model = None));
    for (i, model) in s.handoff.models.iter().enumerate() {
        let selected = model.key == s.handoff.model.as_deref().unwrap_or_default();
        body = body.child(dialog::choice(s, format!("handoff-model-{i}"), &model.name, &format!("{}", model.provider), selected, false, move |s: &mut State| {
            s.handoff.model = Some(s.handoff.models[i].key.clone());
            s.handoff.model_open = false;
        }));
    }
    Some(dialog::shell(s, "handoff-model", "Model for the new chat", 500.0, window, |s| s.handoff.model_open = false, body))
}

pub fn target_dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.handoff.choosing_target { return None; }
    let t = &s.theme;
    let own = s.session.as_ref().and_then(|session| session.value["harnessId"].as_str()).unwrap_or("");
    let mut body = col().w_full().px(20.0).py(16.0).gap(8.0)
        .child(text("Continue this conversation in another harness.").font(theme::small()).color(t.muted).wrap());
    for (i, harness) in s.harnesses.iter().filter(|harness| harness.id != own && !harness.capabilities.web_only).enumerate() {
        let target = harness.clone();
        body = body.child(dialog::choice(s, format!("handoff-target-{i}"), &harness.display_name, if harness.available { "Continue here" } else { harness.reason.as_deref().unwrap_or("Not available") }, false, !harness.available, move |s: &mut State| {
            s.handoff.choosing_target = false;
            s.open_handoff(target.id.clone());
        }));
    }
    if let Some(error) = &s.handoff.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    Some(dialog::shell(s, "handoff-target", "Hand off", 560.0, window, |s| s.handoff.choosing_target = false, body))
}

pub fn handoff_dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.handoff.open { return None; }
    let target = s.handoff.target.as_ref()?;
    let name = target.display_name.clone();
    let t = &s.theme;
    let mut form = col().key("handoff-form").w_full().px(20.0).py(16.0).gap(12.0)
        .child(text(format!("Continue this conversation in {name}. Only Hand off changes it.")).font(theme::small()).color(t.muted).wrap());
    if target.capabilities.supports_model_selection {
        let model = s.handoff.model.as_deref().unwrap_or("Default model");
        form = form.child(row().w_full().h(40.0).px(12.0).radius(8.0).center_y().hover(t.hover()).role("button").label(model.to_string()).focusable(true)
            .on_press(|s: &mut State| s.handoff.model_open = true)
            .child(text(model.to_string()).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0))
            .child(crate::ui::icon("handoff-model-arrow", icons::CHEVRON_RIGHT, 12.0, t.muted)));
    }
    let copied = s.handoff.how == "copy";
    let capable = awui_view::handoff::can_copy(&serde_json::to_value(target).unwrap_or_default());
    form = form.child(dialog::choice(s, "handoff-copy".into(), awui_view::handoff::HANDOFF_LABELS[0].1, awui_view::handoff::HANDOFF_HINTS[0].1, copied, !capable, |s: &mut State| s.handoff.how = "copy".into()));
    form = form.child(dialog::choice(s, "handoff-summary".into(), awui_view::handoff::HANDOFF_LABELS[1].1, awui_view::handoff::HANDOFF_HINTS[1].1, !copied, false, |s: &mut State| s.handoff.how = "summary".into()));
    let writer = writer_state(s);
    if !copied {
        form = form.child(dialog::choice(s, "handoff-written".into(), awui_view::handoff::HANDOFF_LABELS[2].1, &writer.1, s.handoff.written, writer.0.is_none(), |s: &mut State| { s.handoff.written = !s.handoff.written; s.prefs.set_flag("handoffWrite", s.handoff.written); }));
    }
    if !s.draft.text.trim().is_empty() { form = form.child(note(t, "Your draft goes with it as the first request.")); }
    if s.working { form = form.child(note(t, "This stops the current run. Open questions are cancelled.")); }
    if let Some(error) = &s.handoff.error { form = form.child(text(error.clone()).font(theme::small()).color(t.danger).wrap()); }
    if s.handoff.late { form = form.child(note(t, awui_view::handoff::HANDOFF_TOO_LATE)); }
    let submit = if s.handoff.busy { awui_view::handoff::handoff_writing((s.now - s.handoff.at) * 1000.0) } else { "Hand off".into() };
    if s.handoff.busy && s.handoff.written {
        form = form.child(row().w_full().child(Button::new("Stop writing the summary").variant(ButtonVariant::Outline).on_press(|s: &mut State| {
            if let Some(session) = &s.session {
                let base = session.base.clone(); let id = session.chat_id.clone();
                let out = s.ops.tx.clone();
                std::thread::spawn(move || {
                    let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.handoff_stop(&id).map_err(|e| e.to_string()));
                    let _ = out.send(crate::r2::Reply::Stop(result));
                });
            }
            s.handoff.busy = false;
        }).build(&s.kit).key("handoff-stop")));
    }
    form = form.child(dialog::foot(s, close_handoff, submit, !s.handoff.busy && s.base.is_some() && awui_view::handoff::handoff_blocked(s.handoff.source.has_session, s.handoff.source.turns, !s.draft.text.trim().is_empty()).is_none() && (!s.handoff.written || writer.0.is_some()), |s: &mut State| s.start_handoff()));
    Some(dialog::shell(s, "handoff", &format!("Hand off to {name}"), 560.0, window, close_handoff, form))
}

pub fn handover_dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let pick = s.handover.pick.as_ref()?;
    let t = &s.theme;
    let description = "To continue in a terminal, run its exact resume line. Close this live chat first: only one process may write the session.";
    let mut form = col().w_full().px(20.0).py(16.0).gap(14.0)
        .child(text(format!("{description} A terminal's copy is the same native session, not a replacement.")).font(theme::small()).color(t.text_2).wrap());
    if let Some(command) = &s.handover.command {
        form = form.child(col().padding(12.0).radius(8.0).fill(t.code_bg()).child(text(command.clone()).font(theme::mono()).color(t.text_2).wrap()));
    } else {
        form = form.child(note(t, "Reading the saved resume line…"));
    }
    if let Some(error) = &s.handover.error { form = form.child(text(error.clone()).font(theme::small()).color(t.danger).wrap()); }
    if let Some(command) = s.handover.command.clone() {
        form = form.child(Button::new("Copy resume command").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press_tx(move |_s: &mut State, tx: &mut rune::Tx| tx.copy(command.clone())).build(&s.kit).key("handover-copy"));
    }
    if s.handover.held {
        let mut actions = row().w_full().gap(8.0);
        actions = actions.child(rune::el().grow(1.0));
        actions = actions.child(Button::new("Leave it to the terminal").variant(ButtonVariant::Outline).on_press(close_handover).build(&s.kit).key("handover-cancel"));
        actions = actions.child(Button::new(if s.handover.busy { "Reclaiming…" } else { "Reclaim here" }).variant(ButtonVariant::Contrast).control_size(ControlSize::Small).disabled(s.handover.busy).on_press(|s: &mut State| s.reclaim_session()).build(&s.kit).key("handover-reclaim"));
        form = form.child(actions);
    } else {
        form = form.child(dialog::foot(s, close_handover, "Leave this copy here".into(), true, close_handover));
    }
    Some(dialog::shell(s, "handover", "Continue in a terminal", 580.0, window, close_handover, form))
}

fn writer_state(s: &State) -> (Option<awui_view::handoff::WriterChoice>, String) {
    let Some(target) = s.handoff.target.as_ref() else { return (None, "Pick a target harness.".into()) };
    let harnesses = serde_json::to_value(&s.harnesses).unwrap_or_default().as_array().cloned().unwrap_or_default();
    let limited = awui_view::handoff::limited_harness_names(&s.handoff.limits).iter().any(|name| name == &target.display_name);
    match awui_view::handoff::plan_writer(&s.handoff.source, &s.handoff.limits, &target.id, &target.display_name, s.handoff.model.as_deref(), limited, &harnesses, true) {
        awui_view::handoff::WriterPlan::Writer { writer, writer_name, note } => (Some(writer), note.map_or_else(|| format!("Model: {writer_name}. Draft default, unless you choose otherwise."), |note| note)),
        awui_view::handoff::WriterPlan::Refusal { reason } => (None, reason),
    }
}
fn note(t: &Theme, note: &str) -> El { text(note.to_string()).font(theme::small()).color(t.muted).wrap() }
fn close_handoff(s: &mut State) { s.handoff.open = false; }
fn close_handover(s: &mut State) { s.handover.pick = None; }


#[cfg(test)]
mod tests {
    #[test]
    fn written_summary_is_not_a_copy() {
        let state = super::Handoff { how: "summary".into(), written: true, ..Default::default() };
        assert_eq!(state.options(), serde_json::json!({"how":"summary","writer":{}}));
    }
}
