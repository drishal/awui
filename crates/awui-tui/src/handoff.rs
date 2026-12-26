//! Handing the open chat to another harness. The target notes, the two ways it
//! continues, the default and the failure words come from `awui_view::handoff`, the
//! same rules the browser and Rune read. The request runs on a worker so the frame
//! keeps drawing and Esc can call `handoff_stop` while it waits.
use std::sync::mpsc::{self, Receiver, TryRecvError};

use awui_client::{ApiError, Client, HandoffResult, HarnessStatus};
use awui_view::handoff::{self as shared, HANDOFF_HINTS, HANDOFF_LABELS};
use ratatui::Frame;
use serde_json::{Value, json};

use crate::app::App;
use crate::sheet::{Item, Row, Sheet};
use crate::text::span;
use crate::theme::Role;

/// One other harness this server offers as a handoff target, with awui-view's
/// note on how it would continue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetRow {
    pub id: String,
    pub display_name: String,
    pub note: String,
    pub harness: HarnessStatus,
}

/// One way of continuing in the chosen target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HowRow {
    pub how: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub disabled: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Target,
    How,
}

/// The request in flight: the worker's answer, the source chat Stop names, and
/// whether its run was live when the person confirmed.
pub struct Busy {
    pub receiver: Receiver<Result<HandoffResult, Value>>,
    pub chat_id: String,
    pub display_name: String,
    pub was_running: bool,
}

/// The two-step overlay over the chat: pick a target, then how it continues.
pub struct State {
    pub step: Step,
    pub targets: Vec<TargetRow>,
    pub selected: usize,
    pub target_selected: usize,
    pub target: Option<HarnessStatus>,
    pub hows: Vec<HowRow>,
    pub how_selected: usize,
    pub busy: Option<Busy>,
    pub error: Option<String>,
    pub late: bool,
}

/// The available targets other than the chat's own harness. Web-only harnesses
/// cannot hold a terminal chat, so they are left out as Rune leaves them out.
pub fn offered(harnesses: &[HarnessStatus], own: &str) -> Vec<TargetRow> {
    harnesses.iter()
        .filter(|harness| harness.available && harness.id != own && !harness.capabilities.web_only)
        .map(|harness| {
            let choice = shared::handoff_choice(&serde_json::to_value(harness).unwrap_or_default());
            TargetRow { id: harness.id.clone(), display_name: harness.display_name.clone(), note: choice.note.unwrap_or_default(), harness: harness.clone() }
        })
        .collect()
}

/// The two ways, with awui-view's labels, hints, and the reason copy is off.
pub fn how_rows(target: &HarnessStatus) -> Vec<HowRow> {
    let value = serde_json::to_value(target).unwrap_or_default();
    let copy_disabled = (!shared::can_copy(&value)).then(|| shared::cannot_copy_reason(&target.display_name));
    vec![
        HowRow { how: HANDOFF_LABELS[0].0, label: HANDOFF_LABELS[0].1, hint: HANDOFF_HINTS[0].1, disabled: copy_disabled },
        HowRow { how: HANDOFF_LABELS[1].0, label: HANDOFF_LABELS[1].1, hint: HANDOFF_HINTS[1].1, disabled: None },
    ]
}

/// The row the how picker starts on: awui-view's default for this target.
pub fn default_how_index(target: &HarnessStatus, rows: &[HowRow]) -> usize {
    let default = shared::how_for(&serde_json::to_value(target).unwrap_or_default());
    rows.iter().position(|row| row.how == default).unwrap_or(0)
}

/// The options value `Client::handoff` turns into the request body.
pub fn request_options(how: &str) -> Value {
    json!({ "how": how })
}

/// Why the handoff command cannot run now, using awui-view's own words for an
/// absent session or an empty chat, and awui-view's target list for "no other".
pub fn availability(chat: Option<&Value>, draft: &str, harnesses: &[HarnessStatus]) -> Option<String> {
    let source = chat.map(|chat| shared::handoff_source(chat, &harnesses.iter().map(|harness| serde_json::to_value(harness).unwrap_or_default()).collect::<Vec<_>>())).unwrap_or_default();
    let has_draft = !draft.trim().is_empty();
    if let Some(reason) = shared::handoff_blocked(source.has_session, source.turns, has_draft) {
        return Some(reason);
    }
    let supported = chat.and_then(|chat| chat.pointer("/capabilities/supportsHandoff")).and_then(Value::as_bool).unwrap_or(false);
    if !supported {
        let name = if source.display_name.is_empty() { "This harness" } else { &source.display_name };
        return Some(format!("{name} cannot start a session from a transcript: compact instead"));
    }
    if offered(harnesses, &source.harness_id).is_empty() {
        return Some("No other harness is available here.".into());
    }
    None
}

/// All harnesses the server listed, read once when the client connected. A
/// missing bootstrap is asked for once so an early command still finds them.
pub fn harnesses(app: &mut App) -> Vec<HarnessStatus> {
    if app.boot.is_none() {
        if let Ok(boot) = app.client.bootstrap() {
            app.boot = Some(boot);
        }
    }
    app.boot.as_ref().map(|boot| boot.harnesses.clone()).unwrap_or_default()
}

/// Open the target picker for the open chat, or say why it cannot open.
pub fn open(app: &mut App) {
    let harnesses = harnesses(app);
    let Some(chat) = app.session.as_ref().map(|session| session.value.clone()) else {
        app.notice = availability(None, &app.composer.draft.text, &harnesses).unwrap_or_default();
        return;
    };
    if let Some(reason) = availability(Some(&chat), &app.composer.draft.text, &harnesses) {
        app.notice = reason;
        return;
    }
    let own = chat.get("harnessId").and_then(Value::as_str).unwrap_or("");
    let targets = offered(&harnesses, own);
    app.palette = None;
    app.picker = None;
    app.show_help = false;
    app.find = None;
    app.leader = false;
    app.notice.clear();
    app.handoff = Some(State {
        step: Step::Target,
        targets,
        selected: 0,
        target_selected: 0,
        target: None,
        hows: Vec::new(),
        how_selected: 0,
        busy: None,
        error: None,
        late: false,
    });
}

/// Keys the overlay owns: arrows/jk move, Enter picks, Esc steps back, closes,
/// or stops the writer while the request is in flight.
pub fn action(app: &mut App, action: crate::input::Action) {
    use crate::input::Action;
    match action {
        Action::CloseOverlay => escape(app),
        Action::PickerPrevious => move_selection(app, -1),
        Action::PickerNext => move_selection(app, 1),
        Action::PickerAccept => accept(app),
        Action::PickRow(at) => {
            let Some(state) = app.handoff.as_mut().filter(|state| state.busy.is_none()) else { return };
            match state.step { Step::Target => { state.selected = at; state.target_selected = at; } Step::How => state.how_selected = at }
            accept(app);
        }
        _ => {}
    }
}

fn escape(app: &mut App) {
    if app.handoff.as_ref().is_some_and(|state| state.busy.is_some()) {
        stop(app);
        return;
    }
    let Some(state) = &mut app.handoff else { return };
    match state.step {
        Step::Target => app.handoff = None,
        Step::How => {
            state.step = Step::Target;
            state.target = None;
            state.hows.clear();
            state.error = None;
            state.late = false;
            state.selected = state.target_selected;
        }
    }
}

fn stop(app: &mut App) {
    let Some(chat_id) = app.handoff.as_ref().and_then(|state| state.busy.as_ref()).map(|busy| busy.chat_id.clone()) else { return };
    match app.client.handoff_stop(&chat_id) {
        Ok(()) => {
            app.notice = "Stopping the summary writer. If a chat was not made, this source chat remains unchanged.".into();
        }
        Err(error) => {
            let text = error.to_string();
            if text.contains("no_handoff_writer") {
                if let Some(state) = &mut app.handoff { state.late = true; }
                app.notice = shared::HANDOFF_TOO_LATE.into();
            } else if let Some(state) = &mut app.handoff {
                state.error = Some(format!("Could not stop the handoff: {error}"));
            }
        }
    }
}

fn move_selection(app: &mut App, delta: i32) {
    let Some(state) = &mut app.handoff else { return };
    if state.busy.is_some() { return; }
    let count = match state.step { Step::Target => state.targets.len(), Step::How => state.hows.len() };
    let last = count.saturating_sub(1) as i32;
    match state.step {
        Step::Target => {
            state.selected = (state.selected as i32 + delta).clamp(0, last) as usize;
            state.target_selected = state.selected;
        }
        Step::How => state.how_selected = (state.how_selected as i32 + delta).clamp(0, last) as usize,
    }
}

fn accept(app: &mut App) {
    let Some(state) = &mut app.handoff else { return };
    if state.busy.is_some() { return; }
    match state.step {
        Step::Target => {
            let Some(row) = state.targets.get(state.selected).cloned() else { return };
            let hows = how_rows(&row.harness);
            let how_selected = default_how_index(&row.harness, &hows);
            state.target_selected = state.selected;
            state.target = Some(row.harness);
            state.hows = hows;
            state.how_selected = how_selected;
            state.step = Step::How;
            state.error = None;
            state.late = false;
        }
        Step::How => {
            let Some(row) = state.hows.get(state.how_selected).cloned() else { return };
            if let Some(reason) = row.disabled {
                state.error = Some(reason);
                return;
            }
            let Some(target) = state.target.clone() else { return };
            start(app, &target, row.how);
        }
    }
}

/// Send the handoff on a worker, carrying the composer's draft as the new chat's first request.
fn start(app: &mut App, target: &HarnessStatus, how: &str) {
    let Some(session) = &app.session else { return };
    let chat_id = session.chat_id.clone();
    let draft = app.composer.draft.text.clone();
    let was_running = app.status().working;
    let options = request_options(how);
    let client: Client = app.client.clone();
    let target_id = target.id.clone();
    let display_name = target.display_name.clone();
    let (sender, receiver) = mpsc::channel();
    let source = chat_id.clone();
    std::thread::spawn(move || {
        let result = client.handoff(&source, &target_id, &options, &draft).map_err(failure_value);
        let _ = sender.send(result);
    });
    let Some(state) = &mut app.handoff else { return };
    state.error = None;
    state.late = false;
    state.busy = Some(Busy { receiver, chat_id, display_name, was_running });
}

fn failure_value(error: ApiError) -> Value {
    match error {
        ApiError::Http { status, code, message } => json!({ "status": status, "code": code, "message": message }),
        error => json!({ "status": 0, "code": "network", "message": error.to_string() }),
    }
}

/// Called every frame: pick up the worker's answer and open the new chat, or show why it failed.
/// True when it changed anything on screen.
pub fn tick(app: &mut App) -> bool {
    let Some(state) = &app.handoff else { return false };
    let Some(busy) = &state.busy else { return false };
    let (display_name, was_running, outcome) = match busy.receiver.try_recv() {
        Ok(result) => (busy.display_name.clone(), busy.was_running, result),
        Err(TryRecvError::Empty) => { let words = busy_words(busy); if app.notice != words { app.notice = words; return true; } return false; }
        Err(TryRecvError::Disconnected) => (busy.display_name.clone(), busy.was_running, Err(json!({ "status": 0, "code": "network", "message": "The handoff worker stopped without an answer" }))),
    };
    if let Some(state) = &mut app.handoff { state.busy = None; }
    match outcome {
        Ok(done) => {
            app.handoff = None;
            app.notice.clear();
            finish(app, done);
        }
        Err(failure) => {
            let text = shared::handoff_failure_text(&display_name, &failure, was_running);
            if let Some(state) = &mut app.handoff { state.error = Some(text.clone()); }
            if app.notice != text { app.notice = text; return true; }
        }
    }
    true
}

fn finish(app: &mut App, done: HandoffResult) {
    let opened = serde_json::to_value(&done.snapshot).ok().and_then(|snapshot| awui_view::session::Session::from_snapshot(&app.base, snapshot).ok())
        .or_else(|| awui_view::session::Session::open(&app.base, &done.chat_id).ok());
    match opened {
        Some(session) => {
            app.composer.clear();
            app.selected_session = None;
            app.set_session_in_tab(session, false);
            app.recompute(true);
        }
        None => app.notice = format!("The handoff went through, but the new chat could not be opened; its id is {}.", done.chat_id),
    }
}

/// The current progress words for the overlay footer and the status line.
pub fn busy_words(busy: &Busy) -> String { shared::handoff_busy_for(&busy.display_name) }

/// Two short lists in the shared dialog: where the chat goes, then how it continues there.
pub fn draw(frame: &mut Frame, app: &App) {
    let Some(state) = &app.handoff else { return };
    let mut notes: Vec<(String, Role)> = Vec::new();
    let item = |index: usize, label: &str, right: String, off: bool| Row::Item(Item { index, label: label.into(), right, applied: false, off });
    let mut sheet = match state.step {
        Step::Target => {
            let from = app.session.as_ref().map(|session| &session.value);
            let harness = from.and_then(|value| value.get("harnessId")).and_then(Value::as_str).map(|id| app.harness_name(id)).unwrap_or_default();
            let project = from.and_then(|value| value.pointer("/workspace/name")).and_then(Value::as_str).unwrap_or("");
            let mut rows = vec![Row::Cells(vec![span(&format!("From {}", [harness.as_str(), project].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")), Role::Muted)]), Row::Blank];
            rows.extend(state.targets.iter().enumerate().map(|(index, target)| item(index, &target.display_name, String::new(), false)));
            match state.targets.get(state.selected) { Some(target) if !target.note.is_empty() => notes.push((target.note.clone(), Role::Muted)), None => notes.push(("No other harness is available here.".into(), Role::Muted)), _ => {} }
            Sheet { title: "Hand off · 1/2".into(), right: "Esc close".into(), rows, selected: Some(state.selected), keys: "Enter choose harness".into(), ..Default::default() }
        }
        Step::How => {
            let Some(target) = &state.target else { return };
            let default = default_how_index(target, &state.hows);
            let rows = state.hows.iter().enumerate().map(|(index, how)| item(index, how.label, if index == default { "default".into() } else { String::new() }, how.disabled.is_some())).collect();
            if let Some(how) = state.hows.get(state.how_selected) { notes.push((how.disabled.clone().unwrap_or_else(|| how.hint.into()), Role::Muted)); }
            if !app.composer.draft.text.trim().is_empty() { notes.push(("Your draft goes with it as the first request.".into(), Role::Muted)); }
            if app.status().working { notes.push(("This stops the current run. Open questions are cancelled.".into(), Role::Warn)); }
            Sheet { title: format!("Hand off to {} · 2/2", target.display_name), right: "Esc back".into(), rows, selected: Some(state.how_selected), keys: "Enter start handoff".into(), ..Default::default() }
        }
    };
    if let Some(busy) = &state.busy {
        sheet.rows = vec![Row::Cells(vec![span(&format!("{} ", app.activity()), Role::Accent), span(&busy_words(busy), Role::Text)])];
        sheet.selected = None;
        sheet.right = String::new();
        sheet.keys = "Esc stop".into();
        notes.clear();
    }
    if let Some(error) = &state.error { notes.push((error.clone(), Role::Danger)); }
    if state.late { notes.push((shared::HANDOFF_TOO_LATE.into(), Role::Muted)); }
    sheet.notes = notes;
    crate::sheet::draw(frame, app, &sheet, crate::sheet::Place::Centre);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn harness(id: &str, available: bool, copies: bool) -> HarnessStatus {
        serde_json::from_value(json!({
            "id": id, "displayName": id, "available": available, "accent": "accent",
            "capabilities": { "supportsHandoff": copies, "webOnly": false }
        })).expect("harness")
    }

    fn chat(capabilities: Value) -> Value {
        json!({
            "chatId": "c1", "harnessId": "fake", "sessionId": "fake:1", "status": "idle",
            "capabilities": capabilities,
            "items": [
                { "kind": "user", "id": "u1", "text": "first prompt" },
                { "kind": "assistant", "id": "a1", "text": "answer" }
            ]
        })
    }

    #[test]
    fn only_available_other_harnesses_are_offered_with_awui_views_notes() {
        let targets = offered(&[
            harness("fake", true, true),
            harness("fake-b", true, true),
            harness("pi", true, false),
            harness("off", false, true),
            serde_json::from_value(json!({ "id": "awui", "displayName": "Awui", "available": true, "accent": "accent", "capabilities": { "webOnly": true } })).expect("web only"),
        ], "fake");
        assert_eq!(targets.iter().map(|target| target.id.as_str()).collect::<Vec<_>>(), ["fake-b", "pi"]);
        assert_eq!(targets[0].note, "Sends it as it is");
        assert_eq!(targets[1].note, "Sends it compacted");
    }

    #[test]
    fn the_default_how_is_copy_for_a_native_target_and_summary_otherwise() {
        let native = harness("fake-b", true, true);
        let record = harness("pi", true, false);
        let copy_rows = how_rows(&native);
        let summary_rows = how_rows(&record);
        assert_eq!(copy_rows.iter().map(|row| row.label).collect::<Vec<_>>(), ["Send it as it is", "Send it compacted"]);
        assert_eq!(copy_rows[0].hint, HANDOFF_HINTS[0].1);
        assert_eq!(copy_rows[1].hint, HANDOFF_HINTS[1].1);
        assert_eq!(default_how_index(&native, &copy_rows), 0);
        assert_eq!(default_how_index(&record, &summary_rows), 1);
        assert!(copy_rows.iter().all(|row| row.disabled.is_none()));
        assert_eq!(request_options("copy"), json!({"how": "copy"}));
        assert_eq!(request_options("summary"), json!({"how": "summary"}));
        let body = shared::handoff_request_body(&native.id, &request_options("copy"), Some("do next"));
        assert_eq!(body, json!({"harness":"fake-b","how":"copy","whole":true,"prompt":"do next"}));
    }

    #[test]
    fn availability_uses_the_shared_reasons() {
        let list = vec![harness("fake", true, true), harness("fake-b", true, true)];
        assert_eq!(availability(None, "", &list).as_deref(), Some("This chat has no session to hand off yet."));
        let empty = json!({ "chatId":"c1","harnessId":"fake","sessionId":"fake:1","capabilities":{"supportsHandoff":true},"items":[] });
        assert_eq!(availability(Some(&empty), "  ", &list).as_deref(), Some("There is nothing to hand off yet."));
        assert!(availability(Some(&empty), "draft", &list).is_none());
        assert_eq!(availability(Some(&chat(json!({"supportsHandoff": true}))), "", &[harness("fake", true, true)]).as_deref(), Some("No other harness is available here."));
        assert_eq!(availability(Some(&chat(json!({"supportsHandoff": true}))), "", &list), None);
        let reason = availability(Some(&chat(json!({"supportsHandoff": false}))), "", &list).expect("needs handoff capability");
        assert!(reason.contains("cannot start a session from a transcript"), "{reason}");
    }
}
