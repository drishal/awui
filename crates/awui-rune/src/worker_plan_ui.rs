//! The lead/worker proposal editor (`WorkerPlanEditor.tsx`). Edits never launch workers:
//! Saving validates on the server; only Confirm starts them. Bounded fields mirror the web's form.
use std::collections::BTreeMap;

use rune::{El, TextEdit, col, row, text};
use rune_kit::{TextArea, TextInput};
use serde_json::{Value, json};

use crate::theme;
use crate::ui::{icon, icons};
use crate::{State, dialog};

#[derive(Default)]
pub struct PlanEditor {
    pub open: bool,
    pub title: TextEdit,
    pub max_parallel: usize,
    pub tasks: Vec<PlanTask>,
    pub plan: Option<Value>,
    pub busy: bool,
    pub error: Option<String>,
    pub models: BTreeMap<String, Vec<awui_api::ModelInfo>>,
    /// (source chat, harness, catalog). An obsolete response never overwrites the present proposal.
    pub models_rx: Option<std::sync::mpsc::Receiver<(String, String, Result<Value, String>)>>,
}

#[derive(Clone)]
pub struct PlanTask {
    pub id: String,
    pub title: TextEdit,
    pub prompt: TextEdit,
    pub harness: String,
    pub model: Option<String>,
    pub depends_on: TextEdit,
    pub write_scope: TextEdit,
    pub isolation: String,
}

impl PlanTask {
    fn from_value(value: &Value) -> Self {
        let text = |field: &str| TextEdit::new(value[field].as_str().unwrap_or(""));
        let list = |field: &str| value[field].as_array().map(|rows| rows.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(",")).unwrap_or_default();
        Self {
            id: value["id"].as_str().unwrap_or("").into(),
            title: text("title"),
            prompt: text("prompt"),
            harness: value["harness"].as_str().unwrap_or("").into(),
            model: value["model"].as_str().map(Into::into),
            depends_on: TextEdit::new(&list("dependsOn")),
            write_scope: TextEdit::new(&list("writeScope")),
            isolation: value["isolation"].as_str().unwrap_or("worktree").into(),
        }
    }

    fn proposal(&self) -> Value {
        let list = |text: &TextEdit| text.text.split(',').map(|word| word.trim().to_string()).filter(|word| !word.is_empty()).collect::<Vec<String>>();
        // Empty optional values are absent, as the web's proposal omits them.
        let mut task = json!({"id":self.id,"title":self.title.text,"prompt":self.prompt.text,"dependsOn":list(&self.depends_on),"writeScope":list(&self.write_scope),"isolation":self.isolation});
        if self.isolation != "worktree" { task.as_object_mut().map(|task| task.remove("isolation")); }
        if !self.harness.is_empty() { task["harness"] = json!(self.harness); }
        if let Some(model) = self.model.as_deref().filter(|model| !model.is_empty()) { task["model"] = json!(model); }
        task
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlanAction { Save, Confirm, Cancel }
pub(crate) struct PlanReply {
    pub chat_id: String,
    pub action: PlanAction,
    pub result: Result<Value, String>,
}

/// Open the proposal the current snapshot actually carries; no draft is invented on open.
pub fn open(s: &mut State) {
    if s.session.is_none() { return; }
    s.worker_plan = PlanEditor { open: true, max_parallel: 2, ..Default::default() };
    s.worker_plan_menu = None;
    if let Some(plan) = s.session.as_ref().and_then(|session| session.value.get("plan")).cloned() { seed(s, &plan); }
    let selected = s.worker_plan.tasks.iter().map(|task| task.harness.clone()).filter(|id| !id.is_empty()).collect::<std::collections::BTreeSet<_>>();
    for harness in selected { load_model_catalog(s, &harness); }
}

fn seed(s: &mut State, plan: &Value) {
    s.worker_plan.title = TextEdit::new(plan["title"].as_str().unwrap_or(""));
    s.worker_plan.max_parallel = plan["maxParallel"].as_u64().unwrap_or(2).clamp(1, 4) as usize;
    s.worker_plan.tasks = plan["tasks"].as_array().into_iter().flatten().map(PlanTask::from_value).collect();
    s.worker_plan.plan = Some(plan.clone());
    s.worker_plan.error = None;
}

fn proposal(s: &State) -> Value {
    json!({"title":s.worker_plan.title.text,"maxParallel":s.worker_plan.max_parallel,"tasks":s.worker_plan.tasks.iter().map(PlanTask::proposal).collect::<Vec<_>>(),"planId":s.worker_plan.plan.as_ref().and_then(|plan| plan["id"].as_str())})
}

pub fn submit(s: &mut State, action: PlanAction) {
    if s.worker_plan.busy { return; }
    if !matches!(action, PlanAction::Save) && s.worker_plan.plan.as_ref().and_then(|plan| plan["id"].as_str()).filter(|id| !id.is_empty()).is_none() { return; }
    let Some(session) = s.session.as_ref() else { return };
    let base = session.base.clone();
    let chat_id = session.chat_id.clone();
    let (route, body) = match action {
        PlanAction::Save => (None, proposal(s)),
        _ => (Some(match action { PlanAction::Confirm => "confirm", PlanAction::Cancel => "cancel", PlanAction::Save => unreachable!() }), json!({"planId":s.worker_plan.plan.as_ref().and_then(|plan| plan["id"].as_str()).filter(|id| !id.is_empty())})),
    };
    s.worker_plan.busy = true;
    s.worker_plan.error = None;
    s.worker_plan_menu = None;
    s.ops.spawn(move |out| {
        let result = awui_client::Client::new(&base).map_err(|error| error.to_string()).and_then(|client| client.edit_chat_plan(&chat_id, route, &body).map_err(|error| error.to_string()));
        let _ = out.send(crate::r2::Reply::WorkerPlan(PlanReply { chat_id, action, result }));
    });
}

pub(crate) fn apply(s: &mut State, reply: PlanReply) {
    if !s.worker_plan.open || s.session.as_ref().map(|session| session.chat_id.as_str()) != Some(reply.chat_id.as_str()) { return; }
    s.worker_plan.busy = false;
    match reply.result {
        Ok(answer) => {
            let plan = answer.pointer("/data/plan").or_else(|| answer.get("plan")).unwrap_or(&answer).clone();
            if let Some(session) = s.session.as_mut().filter(|session| session.chat_id == reply.chat_id) { session.value["plan"] = plan.clone(); }
            if matches!(reply.action, PlanAction::Cancel) { close(s); }
            else { seed(s, &plan); }
        }
        Err(error) => s.worker_plan.error = Some(error),
    }
}

fn blank_proposal(s: &mut State) {
    s.worker_plan.tasks = vec![PlanTask {
        id: "inspect".into(), title: TextEdit::new("Inspect and propose"),
        prompt: TextEdit::new("Inspect this project and propose useful next work. Make no edits until the person reviews this proposal."),
        depends_on: TextEdit::new(""), write_scope: TextEdit::new(""), harness: String::new(), model: None, isolation: "worktree".into(),
    }];
    s.worker_plan.title = TextEdit::new("Review and delegate");
    s.worker_plan.max_parallel = 1;
}

fn field(s: &State, label: &'static str, edit: &TextEdit, key: String, area: bool, on_edit: impl Fn(&mut State) -> &mut TextEdit + 'static) -> El {
    col().w_full().gap(5.0).child(text(label).font(theme::label()).color(s.theme.text_2))
        .child(if area { TextArea::new(edit).label(label).width(None).rows(3).auto_grow(3, 10).on_edit(on_edit).build(&s.kit).key(key) }
            else { TextInput::new(edit).label(label).width(None).on_edit(on_edit).build(&s.kit).key(key) })
}

/// A form's dropdown across its column: the same tinted face as `settings_ui::select_button`, with an anchored menu below it.
fn select(s: &State, id: String, label: &str, current: &str, disabled: bool) -> El {
    let t = &s.theme;
    let open = s.worker_plan_menu.as_deref() == Some(id.as_str());
    row().key(format!("worker-select-{id}")).w_full().h(32.0).pl(12.0).pr(10.0).gap(6.0).radius(10.0).fill(if open { t.active() } else { t.hover() }).center_y()
        .role("button").label(format!("{label}: {current}")).focusable(!disabled).disabled(disabled).hover(t.active())
        .on_press(move |s: &mut State| if !disabled { s.worker_plan_menu = Some(id.clone()); })
        .child(text(current.to_string()).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0))
        .child(icon("worker-select-chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN))
}

fn harness_name(s: &State, id: &str) -> String {
    if id.is_empty() { return "This chat's harness".into(); }
    s.harnesses.iter().find(|harness| harness.id == id).map_or_else(|| id.to_string(), |harness| harness.display_name.clone())
}

fn model_words(s: &State, task: &PlanTask) -> String {
    let models = if task.harness.is_empty() { s.session.as_ref().and_then(|session| session.value["config"]["models"].as_array()).cloned().unwrap_or_default() } else { s.worker_plan.models.get(&task.harness).map(|models| serde_json::to_value(models).ok().and_then(|value| Value::as_array(&value).cloned()).unwrap_or_default()).unwrap_or_default() };
    task.model.as_deref().and_then(|key| models.iter().find(|model| model["key"].as_str() == Some(key)).and_then(|model| model["name"].as_str())).unwrap_or("This harness's default").to_string()
}

fn task_form(s: &State, i: usize) -> El {
    let t = &s.theme;
    let task = &s.worker_plan.tasks[i];
    let id = &task.id;
    let disabled = s.worker_plan.busy;
    let mut form = col().key(format!("worker-task-{i}")).w_full().px(12.0).py(12.0).gap(8.0).radius(8.0).border(1.0, t.hairline()).fill(t.surface)
        .child(text(if task.title.text.is_empty() { id.clone() } else { task.title.text.clone() }).font(theme::body_medium_13()).color(t.text));
    form = form.child(col().gap(4.0).child(text("Task id").font(theme::label()).color(t.muted)).child(text(id.clone()).key(format!("worker-task-id-{i}")).font(theme::mono_target()).color(t.text_2)));
    form = form.child(field(s, "Summary", &task.title, format!("worker-task-title-{i}"), false, move |s| &mut s.worker_plan.tasks[i].title));
    form = form.child(field(s, "Complete assignment", &task.prompt, format!("worker-task-prompt-{i}"), true, move |s| &mut s.worker_plan.tasks[i].prompt));
    form = form.child(col().w_full().gap(5.0).child(text("Harness").font(theme::label()).color(t.text_2)).child(select(s, format!("harness:{i}"), "Harness", &harness_name(s, &task.harness), disabled)));
    let checkout = if task.isolation == "worktree" { "A separate managed worktree" } else { "The current project checkout" };
    form = form.child(col().w_full().gap(5.0).child(text("Checkout").font(theme::label()).color(t.text_2)).child(select(s, format!("checkout:{i}"), "Checkout", checkout, disabled)));
    form = form.child(col().w_full().gap(5.0).child(text("Model").font(theme::label()).color(t.text_2)).child(select(s, format!("model:{i}"), "Model", &model_words(s, task), disabled)));
    form = form.child(field(s, "Depends on (comma-separated task ids)", &task.depends_on, format!("worker-task-depends-{i}"), false, move |s| &mut s.worker_plan.tasks[i].depends_on));
    form = form.child(field(s, "Write scope (comma-separated globs)", &task.write_scope, format!("worker-task-scope-{i}"), false, move |s| &mut s.worker_plan.tasks[i].write_scope));
    form
}

/// Fetch only a chosen non-lead harness's own catalog, never its saved credentials. Each attempt
/// supersedes the previous one; its reply is accepted only while the relevant plan is still selected.
fn choose_harness(s: &mut State, index: usize, harness: String) {
    let Some(task) = s.worker_plan.tasks.get_mut(index) else { return };
    task.harness = harness.clone();
    task.model = None;
    s.worker_plan.models_rx = None;
    load_model_catalog(s, &harness);
}

fn load_model_catalog(s: &mut State, harness: &str) {
    if s.worker_plan.models_rx.is_some() || harness.is_empty() || s.worker_plan.models.contains_key(harness) { return; }
    let Some(session) = s.session.as_ref() else { return };
    let base = session.base.clone();
    let chat = session.chat_id.clone();
    let workspace = session.workspace_id();
    let (tx, rx) = std::sync::mpsc::channel();
    s.worker_plan.models_rx = Some(rx);
    let next = harness.to_string();
    std::thread::spawn(move || {
        let result = awui_client::Client::new(&base).map_err(|error| error.to_string()).and_then(|client| client.harness_models_raw(&next, &workspace).map_err(|error| error.to_string()));
        let _ = tx.send((chat, next, result));
    });
}

pub(crate) fn models_landed(s: &mut State, chat_id:String, harness:String, result:Result<Value,String>) {
    s.worker_plan.models_rx = None;
    if !s.worker_plan.open || !s.session.as_ref().is_some_and(|session|session.chat_id==chat_id) || !s.worker_plan.tasks.iter().any(|task|task.harness==harness) { return; }
    match result {
        Ok(value) => {
            let models = serde_json::from_value::<Vec<awui_api::ModelInfo>>(value["models"].clone()).unwrap_or_default();
            s.worker_plan.models.insert(harness, models);
        },
        Err(error) => { s.worker_plan.error = Some(error); },
    }
}

pub fn select_menu(s: &State) -> Option<El> {
    let id = s.worker_plan_menu.as_deref()?;
    let mut list = col().key(format!("worker-menu-{}", id.replace(':', "-"))).w_full().gap(2.0);
    if id == "parallel" {
        for n in 1..=4 {
            list = list.child(crate::menus_ui::item(&s.theme, format!("worker-parallel-{n}"), &format!("{n} parallel workers"), "", s.worker_plan.max_parallel == n, move |s| { s.worker_plan.max_parallel = n; s.worker_plan_menu = None; }));
        }
    } else if let Some((kind, index)) = id.split_once(':').and_then(|(kind, index)| Some((kind, index.parse::<usize>().ok()?))) {
        match kind {
            "harness" => {
                let mut choices = vec![("This chat's harness".to_string(), String::new())];
                choices.extend(s.harnesses.iter().filter(|harness| harness.available && !harness.capabilities.read_only_harness).map(|harness| (harness.display_name.clone(), harness.id.clone())));
                for (name, harness) in choices {
                    let selected = s.worker_plan.tasks.get(index).is_some_and(|task| task.harness == harness);
                    list = list.child(crate::menus_ui::item(&s.theme, format!("worker-harness-{harness}"), &name, "", selected, move |s| { choose_harness(s, index, harness.clone()); s.worker_plan_menu = None; }));
                }
            }
            "checkout" => {
                for (label, isolation) in [("A separate managed worktree", "worktree"), ("The current project checkout", "")] {
                    let selected = s.worker_plan.tasks.get(index).is_some_and(|task| task.isolation == isolation);
                    list = list.child(crate::menus_ui::item(&s.theme, format!("worker-checkout-{isolation}"), label, "", selected, move |s| { s.worker_plan.tasks[index].isolation = isolation.into(); s.worker_plan_menu = None; }));
                }
            }
            "model" => {
                let task = s.worker_plan.tasks.get(index)?;
                let models = if task.harness.is_empty() { s.session.as_ref().and_then(|session| serde_json::from_value::<Vec<awui_api::ModelInfo>>(session.value["config"]["models"].clone()).ok()).unwrap_or_default() } else { s.worker_plan.models.get(&task.harness).cloned().unwrap_or_default() };
                list = list.child(crate::menus_ui::item(&s.theme, "worker-model-default".into(), "This harness's default", "", task.model.is_none(), move |s| { s.worker_plan.tasks[index].model = None; s.worker_plan_menu = None; }));
                for model in models {
                    let selected = task.model.as_deref() == Some(model.key.as_str());
                    list = list.child(crate::menus_ui::item(&s.theme, format!("worker-model-option-{}", model.key), &model.name, &model.provider, selected, {
                        let key = model.key.clone();
                        move |s| { s.worker_plan.tasks[index].model = Some(key.clone()); s.worker_plan_menu = None; }
                    }));
                }
            }
            _ => return None,
        }
    } else { return None; }
    Some(crate::menus_ui::anchored(col().key("worker-plan-select-menu").padding(6.0).radius(12.0).fill(s.theme.raised()).border(1.0, s.theme.hairline()).child(list), &format!("worker-select-{id}"), rune::Side::Bottom, rune::Align::Start, 4.0, false))
}

pub fn dialog_ui(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.worker_plan.open { return None; }
    let t = &s.theme;
    let valid = s.worker_plan.tasks.iter().all(|task| !task.id.trim().is_empty() && !task.prompt.text.trim().is_empty())
        && s.worker_plan.tasks.iter().map(|task| task.id.clone()).collect::<std::collections::HashSet<_>>().len() == s.worker_plan.tasks.len();
    let mut body = col().key("worker-plan-editor").w_full().px(18.0).pb(18.0).gap(10.0)
        .child(text("Edit the assignments before starting anything. Dependencies must finish successfully first; independent tasks have disjoint write scopes. Saving is free; Confirm starts workers.").font(theme::small()).color(t.muted).wrap());
    if let Some(error) = &s.worker_plan.error { body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap()); }
    body = body.child(field(s, "Proposal title", &s.worker_plan.title, "worker-plan-title".into(), false, |s| &mut s.worker_plan.title));
    body = body.child(col().w_full().gap(5.0).child(text("At most").font(theme::label()).color(t.text_2)).child(select(s, "parallel".into(), "At most", &format!("{} parallel workers", s.worker_plan.max_parallel), s.worker_plan.busy)));
    for i in 0..s.worker_plan.tasks.len() { body = body.child(task_form(s, i)); }
    if !valid { body = body.child(text("Every worker needs a unique id and an assignment.").font(theme::small()).color(t.warn).wrap()); }
    body = body.child(crate::ui::small_action(t, "worker-plan-save", "Save edits", crate::ui::SmallTone::Primary, !(s.worker_plan.busy || !valid || s.worker_plan.tasks.is_empty() || s.worker_plan.title.text.trim().is_empty()), None).on_press(|s: &mut State| submit(s, PlanAction::Save)));
    if s.worker_plan.tasks.is_empty() {
        body = body.child(text("No plan exists for this chat yet. Create one explicitly, or ask an agent for a structured proposal. Saving an edit never starts a worker.").font(theme::small()).color(t.muted).wrap())
            .child(crate::ui::small_action(t, "worker-plan-new", "New proposal", crate::ui::SmallTone::Primary, !s.worker_plan.busy, None).on_press(blank_proposal));
    }
    if let Some(note) = s.worker_plan.plan.as_ref().and_then(|plan| plan["note"].as_str()) { body = body.child(text(note.to_string()).font(theme::small()).color(t.muted).wrap()); }
    let mut actions = row().w_full().gap(8.0).justify_end();
    if let Some(plan) = &s.worker_plan.plan {
        let draft = plan["status"].as_str() == Some("draft");
        let disabled = s.worker_plan.busy || !draft;
        actions = actions.child(crate::ui::small_action(t, "worker-plan-cancel", "Discard proposal", crate::ui::SmallTone::Neutral, !disabled, None).on_press(|s: &mut State| submit(s, PlanAction::Cancel)));
        actions = actions.child(crate::ui::small_action(t, "worker-plan-confirm", "Confirm and start workers", crate::ui::SmallTone::Primary, !disabled, None).on_press(|s: &mut State| submit(s, PlanAction::Confirm)));
    }
    body = body.child(actions);
    Some(dialog::web_shell(s, "worker-plan", "Worker plan", 640.0, window, close, body))
}

fn close(s: &mut State) {
    s.worker_plan = Default::default();
    s.worker_plan_menu = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_proposal_never_confirms_implicitly() {
        let mut s = State::new();
        s.worker_plan.title = TextEdit::new("Review");
        s.worker_plan.max_parallel = 2;
        s.worker_plan.tasks = vec![PlanTask { id: "read".into(), title: TextEdit::new("Read"), prompt: TextEdit::new("Read only"), harness: String::new(), model: None, depends_on: TextEdit::new(""), write_scope: TextEdit::new("src/**"), isolation: "worktree".into() }];
        assert_eq!(proposal(&s)["title"], json!("Review"));
        assert!(proposal(&s)["planId"].is_null());
        assert_eq!(proposal(&s)["tasks"][0]["writeScope"], json!(["src/**"]));
    }
}
