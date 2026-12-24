//! Handoff and terminal handover, with the same real source and writer plan as the web.
//! Worker replies update only the main chat's matched id, and an error never replaces its live stream.
use rune::{El, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};
use crate::{State, dialog};
use crate::theme::{self, Theme};

/// The destination choice's hint: where the chat goes, and what a linked one needs.
const CONTINUE_HERE_HINT: &str = ", in this chat's project.";
const CONTINUE_REMOTE_HINT: &str = "A linked computer picks the repository.";

/// `Handoff` derives `Default` by hand: its `TextEdit` fields need real editors, not `Default::default()`.
impl Default for Handoff {
    fn default() -> Self {
        Self {
            open: false,
            choosing_target: false,
            model_open: false,
            source: Default::default(),
            writer_note: None,
            target: None,
            models: Vec::new(),
            limits: Default::default(),
            how: String::new(),
            model: None,
            written: false,
            busy: false,
            at: 0.0,
            late: false,
            error: None,
            linked: false,
            computer: None,
            computers: Vec::new(),
            computers_read: false,
            remote_folders: Vec::new(),
            remote_harnesses: None,
            target_repo: TextEdit::default(),
        }
    }
}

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
    /// Whether "Continue on…" is chosen; the computer rides separately, so the choice survives an unread list.
    pub linked: bool,
    /// The linked computer by id (its folders and harnesses are read once).
    pub computer: Option<String>,
    pub computers: Vec<awui_api::Computer>,
    pub computers_read: bool,
    pub remote_folders: Vec<awui_api::RemoteProject>,
    /// The harnesses that computer can start, or None until its catalogue is read.
    pub remote_harnesses: Option<Vec<String>>,
    pub target_repo: TextEdit,
}
impl Handoff {
    /// The continue-on body: a copy goes whole, a summary rides with the writer pick, and the harness that
    /// was picked runs it there.
    pub fn continue_body(&self, prompt: Option<&str>) -> serde_json::Value {
        awui_view::handoff::continue_request_body_for(&self.options(), self.target_repo.text.as_str(), prompt, self.target.as_ref().map(|target| target.id.as_str()))
    }

    /// The chat's own harness was picked: this computer already runs it, so only a linked one is offered.
    pub fn own(&self) -> bool { self.target.as_ref().is_some_and(|target| target.id == self.source.harness_id) }

    /// The picked harness is not on the chosen computer: said, never swapped for another one.
    pub fn missing(&self) -> Option<String> {
        let (target, there, known) = (self.target.as_ref()?, self.destination()?, self.remote_harnesses.as_ref()?);
        (self.linked && !known.contains(&target.id)).then(|| awui_view::handoff::continue_harness_missing(&target.display_name, awui_view::computers::shown_name(there)))
    }

    /// The linked computer the dialog would transfer to, by the chosen id.
    pub fn destination(&self) -> Option<&awui_api::Computer> {
        self.computer.as_deref().and_then(|id| self.computers.iter().find(|row| row.id == id))
    }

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
        .child(text("Continue this conversation in another harness, or on another computer.").font(theme::small()).color(t.muted).wrap());
    // The chat's own harness can only take it to another computer.
    if let Some(harness) = s.harnesses.iter().find(|harness| harness.id == own) {
        let id = harness.id.clone();
        body = body.child(dialog::choice(s, "handoff-target-own".into(), &harness.display_name, awui_view::handoff::CONTINUE_ELSEWHERE, false, false, move |s: &mut State| {
            s.handoff.choosing_target = false;
            s.open_handoff(id.clone());
        }));
    }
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
    let remote = s.handoff.linked;
    let own = s.handoff.own();
    let mut form = col().key("handoff-form").w_full().px(20.0).py(16.0).gap(12.0)
        .child(text(if own { format!("Continue this conversation in {name} on a linked computer. Only {} changes it.", awui_view::handoff::CONTINUE_DESTINATION) } else { format!("Continue this conversation in {name}. Only Hand off changes it.") }).font(theme::small()).color(t.muted).wrap());
    form = form.child(label(t, "Destination").key("handoff-destination-label"));
    // Where it continues: on this computer, or a linked one (its repository is named below).
    let here_hint = format!("{name}{CONTINUE_HERE_HINT}");
    if !own { form = form.child(dialog::choice(s, "handoff-here".into(), awui_view::handoff::CONTINUE_THIS_HARNESS, &here_hint, !remote, false, |s: &mut State| s.handoff.linked = false)); }
    let remote_hint = if !s.handoff.computers_read { "Reading the linked computers…".to_string() }
        else if s.handoff.computers.is_empty() { "No linked computer yet. Link one in Settings → Computers.".to_string() }
        else { CONTINUE_REMOTE_HINT.to_string() };
    form = form.child(dialog::choice(s, "handoff-remote".into(), awui_view::handoff::CONTINUE_DESTINATION, &remote_hint, remote, !s.handoff.computers_read || continue_destination(&s.handoff.computers).is_none(), |s: &mut State| s.open_continue_destinations()));
    if remote {
        let mut revealed = col().w_full().gap(8.0).key("handoff-repository");
        // One linked computer by name; a refused one is listed with its reason and cannot be picked.
        for (i, choice) in awui_view::handoff::continue_destinations(&s.handoff.computers).iter().enumerate() {
            let id = choice.id.clone();
            let selected = s.handoff.computer.as_deref() == Some(choice.id.as_str());
            revealed = revealed.child(dialog::choice(s, format!("handoff-computer-{i}"), &choice.name, choice.blocked.as_deref().unwrap_or("Picks the repository."), selected, choice.blocked.is_some(), move |s: &mut State| {
                s.handoff.computer = Some(id.clone());
                s.read_continue_catalog();
            }));
        }
        revealed = revealed.child(label(t, "Repository"));
        let repo = TextInput::new(&s.handoff.target_repo).plain().label("Repository on the linked computer").width(None).height(36.0).placeholder("/home/you/project").on_edit(|s: &mut State| &mut s.handoff.target_repo).build(&s.kit).key("handoff-repo-input");
        revealed = revealed.child(row().key("handoff-repo-row").w_full().h(36.0).px(10.0).radius(8.0).center_y().fill(t.hover()).border(1.0, t.hairline()).child(repo));
        form = form.child(revealed);
    }
    if target.capabilities.supports_model_selection && !remote {
        let model = s.handoff.model.as_deref().unwrap_or("Default model");
        form = form.child(row().w_full().h(40.0).px(12.0).radius(8.0).center_y().hover(t.hover()).role("button").label(model.to_string()).focusable(true)
            .on_press(|s: &mut State| s.handoff.model_open = true)
            .child(text(model.to_string()).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0))
            .child(crate::ui::icon("handoff-model-arrow", crate::ui::icons::CHEVRON_RIGHT, 12.0, t.muted)));
    }
    form = form.child(label(t, "How"));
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
    if let Some(missing) = s.handoff.missing() { form = form.child(note(t, &missing)); }
    let writing = s.handoff.busy && !copied && s.handoff.written && !remote;
    let submit = if s.handoff.busy {
        if remote { awui_view::handoff::CONTINUE_BUSY.into() }
        else if writing { awui_view::handoff::handoff_writing((s.now - s.handoff.at) * 1000.0) }
        else { awui_view::handoff::handoff_busy_for(&name) }
    } else if remote { awui_view::handoff::CONTINUE_DESTINATION.into() } else { "Hand off".into() };
    if writing {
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
    // A remote transfer needs a repository to land in; a local handoff needs a writer when one is asked for.
    let remote_ready = !remote || s.handoff.missing().is_none() && s.handoff.destination().is_some_and(|d| awui_view::handoff::continue_destinations(std::slice::from_ref(d))[0].blocked.is_none()) && !s.handoff.target_repo.text.trim().is_empty();
    let enabled = !s.handoff.busy && s.base.is_some() && remote_ready && awui_view::handoff::handoff_blocked(s.handoff.source.has_session, s.handoff.source.turns, !s.draft.text.trim().is_empty()).is_none() && (copied || !s.handoff.written || writer.0.is_some());
    form = form.child(dialog::foot(s, close_handoff, submit, enabled, |s: &mut State| s.start_handoff()));
    Some(dialog::shell(s, "handoff", &if own { awui_view::handoff::CONTINUE_ELSEWHERE.to_string() } else { format!("Hand off to {name}") }, 560.0, window, close_handoff, form))
}

pub fn handover_dialog(s: &State, window: (f32, f32)) -> Option<El> {
    s.handover.pick.as_ref()?;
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
        form = form.child(Button::new("Copy resume command").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(move |_s: &mut State, tx: &mut rune::Tx| tx.copy(command.clone())).build(&s.kit).key("handover-copy"));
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
/// The first linked computer whose outbound grant allows a continue-on, as the web picks one by default.
fn continue_destination(computers: &[awui_api::Computer]) -> Option<String> {
    awui_view::handoff::continue_destinations(computers).into_iter().find(|choice| choice.blocked.is_none()).map(|choice| choice.id)
}

fn label(t: &Theme, words: &str) -> El { text(words.to_uppercase()).font(theme::label()).color(t.muted) }
fn note(t: &Theme, note: &str) -> El { text(note.to_string()).font(theme::small()).color(t.muted).wrap() }
fn close_handoff(s: &mut State) { s.handoff.open = false; }
fn close_handover(s: &mut State) { s.handover.pick = None; }


#[cfg(test)]
mod tests {
    #[test]
    fn written_summary_is_not_a_copy() {
        let state = super::Handoff { how: "summary".into(), written: true, ..Default::default() };
        assert_eq!(state.options(), serde_json::json!({"how":"summary","writer":{}}));
        // The remembered writer box is hidden under a copy, so it must not turn that copy into a summary.
        let copy = super::Handoff { how: "copy".into(), written: true, ..Default::default() };
        assert_eq!(copy.options(), serde_json::json!({"how":"copy"}));
    }

    #[test]
    fn a_continue_runs_the_picked_harness_and_says_when_it_is_missing_there() {
        let mut state = crate::State::new();
        crate::scene_handoff_continue(&mut state);
        assert_eq!(state.handoff.continue_body(None)["harness"], "fake-b", "never the source's harness instead");
        assert!(!state.handoff.own());
        assert_eq!(state.handoff.missing(), None);
        state.handoff.remote_harnesses = Some(vec!["fake".into()]);
        assert!(state.handoff.missing().is_some_and(|words| words.starts_with("Fake B is not available on ")));
        // The chat's own harness goes to another computer.
        state.handoff.target = Some(state.harnesses[0].clone());
        assert!(state.handoff.own());
        assert_eq!(state.handoff.missing(), None);
        assert_eq!(state.handoff.continue_body(None)["harness"], "fake");
    }
}
